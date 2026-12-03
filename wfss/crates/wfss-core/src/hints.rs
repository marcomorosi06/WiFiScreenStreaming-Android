// The index of the Hello hints of T (section 13.3 of the
// specification): for each chain that T answers, the hints of the 256
// counters after its maximum m (forward) and of the last 64 burned (m - 63 to
// m, backward), in one open-addressing table with linear probing and
// backward-shift deletion, keyed by the first 8 bytes of the hint; the full 16
// bytes are compared in constant time. Each chain keeps its 320 hints in a
// ring as well, so a hint leaves the table without being computed again. A
// lookup costs a few probes, whatever the number of pairs; the table is
// sized at construction and never grows.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The hint index of T.

use alloc::vec::Vec;

use crate::Error;
use crate::consts::{COUNTER_LIMIT, HINTS_BACK, HINTS_FORWARD};
use crate::ct::ct_eq;
use zeroize::Zeroize;

/// Hints kept per chain: 64 backward and 256 forward.
const WINDOW: u64 = HINTS_FORWARD + HINTS_BACK;
const WINDOW_USIZE: usize = 320;
const _: () = assert!(WINDOW == 320);

#[derive(Clone, Copy)]
struct Slot {
    hint: [u8; 16],
    n: u64,
    chain: u8,
    used: bool,
}

const EMPTY: Slot = Slot {
    hint: [0; 16],
    n: 0,
    chain: 0,
    used: false,
};

struct Ring {
    /// The counters with a hint in the table: low..=high, or none.
    range: Option<(u64, u64)>,
    hints: [[u8; 16]; WINDOW_USIZE],
}

/// The hint index of T.
pub struct HintIndex {
    slots: Vec<Slot>,
    mask: u64,
    len: usize,
    rings: Vec<Ring>,
}

/// Where a hint was found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Found {
    /// The chain (the pair slot of the chain that T answers).
    pub chain: usize,
    /// The counter of the hint.
    pub n: u64,
}

fn ring_pos(n: u64) -> usize {
    usize::try_from(n % WINDOW).unwrap_or(0)
}

/// k lies in (i, j], going round the table.
fn between(i: usize, k: usize, j: usize) -> bool {
    if i <= j {
        i < k && k <= j
    } else {
        i < k || k <= j
    }
}

/// The hints of the counters still to come are known only to the pair: they
/// are erased with the index.
impl Drop for HintIndex {
    fn drop(&mut self) {
        for s in &mut self.slots {
            s.hint.zeroize();
        }
        for r in &mut self.rings {
            for h in &mut r.hints {
                h.zeroize();
            }
        }
    }
}

impl HintIndex {
    /// An index for `chains` chains (at most 256), with every chain empty.
    pub fn new(chains: usize) -> Result<Self, Error> {
        if chains == 0 || chains > 256 {
            return Err(Error::State);
        }
        // At most half full: 2 x 320 slots per chain, a power of two.
        let want = chains
            .checked_mul(WINDOW_USIZE * 2)
            .ok_or(Error::State)?
            .next_power_of_two();
        let mut slots = Vec::new();
        slots
            .try_reserve_exact(want)
            .map_err(|_| Error::Exhausted)?;
        slots.resize(want, EMPTY);
        let mut rings = Vec::new();
        rings
            .try_reserve_exact(chains)
            .map_err(|_| Error::Exhausted)?;
        for _ in 0..chains {
            rings.push(Ring {
                range: None,
                hints: [[0; 16]; WINDOW_USIZE],
            });
        }
        let mask = u64::try_from(want)
            .map_err(|_| Error::State)?
            .checked_sub(1)
            .ok_or(Error::State)?;
        Ok(Self {
            slots,
            mask,
            len: 0,
            rings,
        })
    }

    fn home(&self, hint: &[u8; 16]) -> usize {
        let key = hint
            .first_chunk::<8>()
            .map_or(0, |b| u64::from_be_bytes(*b));
        usize::try_from(key & self.mask).unwrap_or(0)
    }

    fn next(&self, i: usize) -> usize {
        let n = i.wrapping_add(1);
        if n >= self.slots.len() { 0 } else { n }
    }

    /// The chain and counter of a hint, if it is in the table.
    #[must_use]
    pub fn lookup(&self, hint: &[u8; 16]) -> Option<Found> {
        let mut i = self.home(hint);
        for _ in 0..self.slots.len() {
            let s = self.slots.get(i)?;
            if !s.used {
                return None;
            }
            if ct_eq(&s.hint, hint) {
                return Some(Found {
                    chain: usize::from(s.chain),
                    n: s.n,
                });
            }
            i = self.next(i);
        }
        None
    }

    fn insert(&mut self, hint: &[u8; 16], chain: u8, n: u64) -> Result<(), Error> {
        // Never past three quarters (the sizing keeps it under one half).
        if self.len.saturating_mul(4) >= self.slots.len().saturating_mul(3) {
            return Err(Error::Exhausted);
        }
        let mut i = self.home(hint);
        loop {
            let next = self.next(i);
            let s = self.slots.get_mut(i).ok_or(Error::State)?;
            if !s.used {
                *s = Slot {
                    hint: *hint,
                    n,
                    chain,
                    used: true,
                };
                self.len = self.len.saturating_add(1);
                return Ok(());
            }
            i = next;
        }
    }

    fn remove(&mut self, hint: &[u8; 16], chain: u8, counter: u64) {
        let mut at = self.home(hint);
        let mut found = None;
        for _ in 0..self.slots.len() {
            match self.slots.get(at) {
                Some(slot) if slot.used => {
                    if slot.chain == chain && slot.n == counter && ct_eq(&slot.hint, hint) {
                        found = Some(at);
                        break;
                    }
                }
                _ => break,
            }
            at = self.next(at);
        }
        let Some(mut hole) = found else { return };
        if let Some(slot) = self.slots.get_mut(hole) {
            *slot = EMPTY;
        }
        self.len = self.len.saturating_sub(1);
        // Backward-shift deletion: move back every entry of the cluster that
        // the hole would cut off from its home.
        let mut probe = self.next(hole);
        loop {
            let Some(moved) = self.slots.get(probe).copied() else {
                return;
            };
            if !moved.used {
                return;
            }
            let origin = self.home(&moved.hint);
            if !between(hole, origin, probe) {
                if let Some(dst) = self.slots.get_mut(hole) {
                    *dst = moved;
                }
                if let Some(src) = self.slots.get_mut(probe) {
                    *src = EMPTY;
                }
                hole = probe;
            }
            probe = self.next(probe);
        }
    }

    /// The counters of `chain` with a hint in the table.
    #[must_use]
    pub fn window(&self, chain: usize) -> Option<(u64, u64)> {
        self.rings.get(chain).and_then(|r| r.range)
    }

    /// Move the window of `chain` to the maximum `m`: the hints of
    /// max(1, m - 63) to m + 256. `hint_of` computes one hint (one HMAC); it
    /// is called only for the counters that enter the window. Returns how
    /// many it computed (they count in the cap of the tags with a hint,
    /// section 15.1). The maximum never goes back.
    pub fn set_max<F>(&mut self, chain: usize, m: u64, mut hint_of: F) -> Result<u32, Error>
    where
        F: FnMut(u64) -> Result<[u8; 16], Error>,
    {
        let tag = u8::try_from(chain).map_err(|_| Error::State)?;
        let low = m.saturating_sub(HINTS_BACK - 1).max(1);
        let high = m.saturating_add(HINTS_FORWARD).min(COUNTER_LIMIT - 1);
        let old = self.rings.get(chain).ok_or(Error::State)?.range;
        let (drop_to, add_from) = match old {
            Some((l0, h0)) if low < l0 || high < h0 => return Err(Error::State),
            Some((l0, h0)) if low <= h0 => {
                (Some((l0, low.saturating_sub(1))), h0.saturating_add(1))
            }
            Some((l0, h0)) => (Some((l0, h0)), low),
            None => (None, low),
        };
        if let Some((a, b)) = drop_to {
            let mut n = a;
            while n <= b {
                let hint = self
                    .rings
                    .get(chain)
                    .ok_or(Error::State)?
                    .hints
                    .get(ring_pos(n))
                    .copied()
                    .ok_or(Error::State)?;
                self.remove(&hint, tag, n);
                n = n.saturating_add(1);
            }
        }
        let mut computed = 0u32;
        let mut n = add_from.max(low);
        while n <= high {
            let hint = hint_of(n)?;
            self.insert(&hint, tag, n)?;
            let ring = self.rings.get_mut(chain).ok_or(Error::State)?;
            if let Some(slot) = ring.hints.get_mut(ring_pos(n)) {
                *slot = hint;
            }
            computed = computed.saturating_add(1);
            n = n.saturating_add(1);
        }
        self.rings.get_mut(chain).ok_or(Error::State)?.range = Some((low, high));
        Ok(computed)
    }

    /// Drop every hint of `chain` (its pair is suspect or erased).
    pub fn clear(&mut self, chain: usize) {
        let Ok(tag) = u8::try_from(chain) else { return };
        let Some((low, high)) = self.rings.get(chain).and_then(|r| r.range) else {
            return;
        };
        let mut n = low;
        while n <= high {
            if let Some(hint) = self
                .rings
                .get(chain)
                .and_then(|r| r.hints.get(ring_pos(n)).copied())
            {
                self.remove(&hint, tag, n);
            }
            n = n.saturating_add(1);
        }
        if let Some(r) = self.rings.get_mut(chain) {
            r.range = None;
            r.hints = [[0; 16]; WINDOW_USIZE];
        }
    }

    /// Number of hints in the table.
    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    /// No hint in the table.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}
