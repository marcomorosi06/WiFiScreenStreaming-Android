// The datagrams of the media channel under their keys (part 4 of the
// specification): the anti-replay window (section 23.6),
// the unicast datagrams (23.3, the order of the checks of 23.5) and
// the datagrams of the group with the tags of the slots (27.5, 27.6).
//
// A unicast datagram is the header of 16 bytes (associated data), then the
// encrypted part and the tag of ChaCha20-Poly1305 under `wfss1 med t2r` or
// `wfss1 med r2t`, nonce `00 00 00 00` || the counter. A datagram of the
// group is the header of 20 bytes (associated data), the encrypted part and
// the tag under the key of the group, then 16 tags of 8 bytes: the tag of
// slot j is the first 8 bytes of HMAC-SHA256(key of the tags of j, every
// byte before the tags), and the free slots carry random bytes.
//
// The receiver checks, in order: the fixed bytes, the index (or the group
// and the epoch), the counter in the window and never seen, the tag of its
// slot (group), the AEAD tag; only then is the counter marked. Every
// failure before the tag is a silent drop (`Drop`); the size, which comes
// first, and what comes after the tag (the format in clear, the epochs of
// the audio) are the caller's. Keys are Secrets; plaintexts that fail are
// left zero.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The media datagrams under their keys, and the anti-replay window.

use wfas3_sys::tp;
use wfss_wire::media::{
    COUNTER_LIMIT, GROUP_HEADER_LEN, GroupFrame, GroupHeader, SLOT_TAG_LEN, SLOT_TAGS_LEN, SLOTS,
    TAG_LEN, UNICAST_HEADER_LEN, UnicastHeader,
};
use zeroize::Zeroizing;

use crate::Error;
use crate::consts::REPLAY_WINDOW;
use crate::crypto::{open, seal};
use crate::ct::ct_eq;
use crate::rng::Rng;
use crate::secret::Secret;

/// Words of the bitmap of the window.
const WORDS: usize = 64;

/// The anti-replay window: the highest counter accepted and the 4096
/// counters up to it (section 23.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Window {
    top: Option<u64>,
    bits: [u64; WORDS],
}

impl Default for Window {
    fn default() -> Self {
        Self::new()
    }
}

fn slot_of(c: u64) -> (usize, u64) {
    let i = c % REPLAY_WINDOW;
    let word = usize::try_from(i / 64).unwrap_or(0) % WORDS;
    (word, 1u64 << (i % 64))
}

impl Window {
    /// A window that has seen nothing.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            top: None,
            bits: [0; WORDS],
        }
    }

    /// May the counter `c` pass (step 4 of section 23.5)? Above the
    /// highest, or within the 4096 below it and not seen; never at or above
    /// 2^60.
    #[must_use]
    pub fn fresh(&self, c: u64) -> bool {
        if c >= COUNTER_LIMIT {
            return false;
        }
        let Some(top) = self.top else {
            return true;
        };
        if c > top {
            return true;
        }
        if top - c >= REPLAY_WINDOW {
            return false;
        }
        let (w, b) = slot_of(c);
        self.bits.get(w).is_some_and(|x| x & b == 0)
    }

    /// After the tag: mark `c`, moving the window to it if it is higher.
    pub fn mark(&mut self, c: u64) {
        match self.top {
            Some(top) if c <= top => {}
            Some(top) if c - top >= REPLAY_WINDOW => {
                self.bits = [0; WORDS];
                self.top = Some(c);
            }
            Some(top) => {
                // Clear the slots of the counters top + 1 to c (fewer than
                // 4096), which the counters leaving the window held: a word
                // at a time, at most 65 steps. The loop counts what is left,
                // so it ends even when c is u64::MAX.
                let mut k = top.wrapping_add(1);
                let mut left = c - top;
                while left > 0 {
                    let i = k % REPLAY_WINDOW;
                    let word = usize::try_from(i / 64).unwrap_or(0) % WORDS;
                    let from = i % 64;
                    let n = (64 - from).min(left);
                    let mask = if n >= 64 {
                        u64::MAX
                    } else {
                        ((1u64 << n) - 1) << from
                    };
                    if let Some(x) = self.bits.get_mut(word) {
                        *x &= !mask;
                    }
                    left -= n;
                    k = k.wrapping_add(n);
                }
                self.top = Some(c);
            }
            None => self.top = Some(c),
        }
        let (w, b) = slot_of(c);
        if let Some(x) = self.bits.get_mut(w) {
            *x |= b;
        }
    }

    /// The highest counter accepted.
    #[must_use]
    pub fn top(&self) -> Option<u64> {
        self.top
    }
}

/// Why a datagram was dropped before its tag or at it: silently.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Drop {
    /// The fixed bytes, or a datagram shorter than a header and a tag.
    Header,
    /// Not the index of this receiver, or not its group and epoch.
    Unknown,
    /// The counter is out of the window or already seen.
    Replay,
    /// The tag of the slot (group).
    SlotTag,
    /// The AEAD tag.
    Tag,
}

/// Sending unicast datagrams of one direction: the key, the index of the
/// receiver, the counter.
pub struct UnicastTx {
    key: Secret<32>,
    index: u32,
    n: u64,
}

impl UnicastTx {
    /// The sender of a session, counter 0.
    #[must_use]
    pub fn new(key: &[u8; 32], index: u32) -> Self {
        Self {
            key: Secret::new(*key),
            index,
            n: 0,
        }
    }

    /// The sender of a session from the counter `n` on: only for the fuzz
    /// drivers and the tests, which play a second sender of the same key
    /// (a counter never goes back).
    #[cfg(any(test, feature = "fuzz-api"))]
    #[must_use]
    pub fn starting_at(key: &[u8; 32], index: u32, n: u64) -> Self {
        Self {
            key: Secret::new(*key),
            index,
            n,
        }
    }

    /// Seal the encrypted part in clear `pt` into `out`, of 16 + `pt` + 16
    /// bytes. Returns the counter used. At 2^60: [`Error::Exhausted`].
    pub fn seal(&mut self, pt: &[u8], out: &mut [u8]) -> Result<u64, Error> {
        if self.n >= COUNTER_LIMIT {
            return Err(Error::Exhausted);
        }
        let want = UNICAST_HEADER_LEN
            .checked_add(pt.len())
            .and_then(|x| x.checked_add(TAG_LEN))
            .ok_or(Error::State)?;
        if out.len() != want {
            return Err(Error::State);
        }
        let header = UnicastHeader {
            index: self.index,
            counter: self.n,
        }
        .encode();
        let (h, rest) = out.split_at_mut(UNICAST_HEADER_LEN);
        h.copy_from_slice(&header);
        seal(self.key.expose(), self.n, &header, pt, rest)?;
        let used = self.n;
        self.n = self.n.saturating_add(1);
        Ok(used)
    }

    /// Datagrams sealed so far.
    #[must_use]
    pub fn count(&self) -> u64 {
        self.n
    }
}

/// Receiving unicast datagrams of one direction: the key, the index of
/// this receiver, the window.
pub struct UnicastRx {
    key: Secret<32>,
    index: u32,
    window: Window,
}

impl UnicastRx {
    /// The receiver of a session.
    #[must_use]
    pub fn new(key: &[u8; 32], index: u32) -> Self {
        Self {
            key: Secret::new(*key),
            index,
            window: Window::new(),
        }
    }

    /// The index of this receiver.
    #[must_use]
    pub fn index(&self) -> u32 {
        self.index
    }

    /// Steps 2 to 5 of section 23.5 on a datagram whose size the caller has
    /// checked: the plaintext into `out` (the size less 32 bytes), and the
    /// counter, marked as seen.
    pub fn open(&mut self, dg: &[u8], out: &mut [u8]) -> Result<u64, Drop> {
        let h = UnicastHeader::parse(dg).map_err(|_| Drop::Header)?;
        if h.index != self.index {
            return Err(Drop::Unknown);
        }
        if !self.window.fresh(h.counter) {
            return Err(Drop::Replay);
        }
        let (header, ct) = dg
            .split_at_checked(UNICAST_HEADER_LEN)
            .ok_or(Drop::Header)?;
        if ct.len() < TAG_LEN || out.len() != ct.len() - TAG_LEN {
            return Err(Drop::Header);
        }
        open(self.key.expose(), h.counter, header, ct, out).map_err(|_| Drop::Tag)?;
        self.window.mark(h.counter);
        Ok(h.counter)
    }
}

/// Sending on the group: one epoch, its key, the counter of the group and
/// the keys of the tags of the slots taken.
pub struct GroupTx {
    group: u32,
    epoch: u32,
    key: Secret<32>,
    n: u64,
    slots: [Option<Secret<32>>; SLOTS],
}

impl GroupTx {
    /// An epoch of a group, its next counter.
    #[must_use]
    pub fn new(group: u32, epoch: u32, key: &[u8; 32], next: u64) -> Self {
        Self {
            group,
            epoch,
            key: Secret::new(*key),
            n: next,
            slots: core::array::from_fn(|_| None),
        }
    }

    /// Give `slot` the key of the tags of its viewer, or free it.
    pub fn set_slot(&mut self, slot: u8, tag_key: Option<&[u8; 32]>) -> Result<(), Error> {
        let s = self.slots.get_mut(usize::from(slot)).ok_or(Error::State)?;
        *s = tag_key.map(|k| Secret::new(*k));
        Ok(())
    }

    /// The next counter of the group (for GROUP).
    #[must_use]
    pub fn next(&self) -> u64 {
        self.n
    }

    /// Seal `pt` into `out`, of 20 + `pt` + 16 + 128 bytes: the header, the
    /// encrypted part, the tag of the group and the 16 tags of the slots
    /// (random bytes for the free ones). Returns the counter used.
    pub fn seal(&mut self, pt: &[u8], rng: &mut dyn Rng, out: &mut [u8]) -> Result<u64, Error> {
        if self.n >= COUNTER_LIMIT {
            return Err(Error::Exhausted);
        }
        let body = GROUP_HEADER_LEN
            .checked_add(pt.len())
            .and_then(|x| x.checked_add(TAG_LEN))
            .ok_or(Error::State)?;
        if out.len() != body.checked_add(SLOT_TAGS_LEN).ok_or(Error::State)? {
            return Err(Error::State);
        }
        let header = GroupHeader {
            group: self.group,
            epoch: self.epoch,
            counter: self.n,
        }
        .encode();
        let (signed, tags) = out.split_at_mut(body);
        {
            let (h, rest) = signed.split_at_mut(GROUP_HEADER_LEN);
            h.copy_from_slice(&header);
            seal(self.key.expose(), self.n, &header, pt, rest)?;
        }
        for (slot, tag) in self.slots.iter().zip(tags.chunks_exact_mut(SLOT_TAG_LEN)) {
            match slot {
                Some(k) => {
                    let mut full = Zeroizing::new([0u8; 32]);
                    tp::hmac_sha256(k.expose(), signed, &mut full)?;
                    tag.copy_from_slice(full.get(..SLOT_TAG_LEN).ok_or(Error::State)?);
                }
                None => rng.fill(tag)?,
            }
        }
        let used = self.n;
        self.n = self.n.saturating_add(1);
        Ok(used)
    }
}

/// Receiving from the group: one epoch of the group of the session, with
/// the key of the tags and the slot of this viewer.
pub struct GroupRx {
    group: u32,
    epoch: u32,
    key: Secret<32>,
    tag_key: Secret<32>,
    slot: u8,
    window: Window,
}

impl GroupRx {
    /// The receiver of the epoch that a GROUP gives.
    #[must_use]
    pub fn from_frame(g: &GroupFrame<'_>) -> Self {
        Self {
            group: g.group,
            epoch: g.epoch,
            key: Secret::new(*g.key),
            tag_key: Secret::new(*g.tag_key),
            slot: g.slot,
            window: Window::new(),
        }
    }

    /// The epoch of this receiver.
    #[must_use]
    pub fn epoch(&self) -> u32 {
        self.epoch
    }

    /// The checks of section 27.6 after the size: the fixed bytes, the group
    /// and the epoch, the window, the tag of the slot, the tag of the
    /// group. The plaintext into `out` (the size less 164 bytes) and the
    /// counter, marked as seen.
    pub fn open(&mut self, dg: &[u8], out: &mut [u8]) -> Result<u64, Drop> {
        let h = GroupHeader::parse(dg).map_err(|_| Drop::Header)?;
        if h.group != self.group || h.epoch != self.epoch {
            return Err(Drop::Unknown);
        }
        if !self.window.fresh(h.counter) {
            return Err(Drop::Replay);
        }
        let body = dg.len().checked_sub(SLOT_TAGS_LEN).ok_or(Drop::Header)?;
        let (signed, tags) = dg.split_at_checked(body).ok_or(Drop::Header)?;
        let ct_len = body.checked_sub(GROUP_HEADER_LEN).ok_or(Drop::Header)?;
        if ct_len < TAG_LEN || out.len() != ct_len - TAG_LEN {
            return Err(Drop::Header);
        }
        let at = usize::from(self.slot).saturating_mul(SLOT_TAG_LEN);
        let mine = tags
            .get(at..at.saturating_add(SLOT_TAG_LEN))
            .ok_or(Drop::Header)?;
        let mut full = Zeroizing::new([0u8; 32]);
        tp::hmac_sha256(self.tag_key.expose(), signed, &mut full).map_err(|_| Drop::SlotTag)?;
        if !ct_eq(full.get(..SLOT_TAG_LEN).ok_or(Drop::SlotTag)?, mine) {
            return Err(Drop::SlotTag);
        }
        let (header, ct) = signed
            .split_at_checked(GROUP_HEADER_LEN)
            .ok_or(Drop::Header)?;
        open(self.key.expose(), h.counter, header, ct, out).map_err(|_| Drop::Tag)?;
        self.window.mark(h.counter);
        Ok(h.counter)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "test code")]
mod tests {
    extern crate std;

    use super::{REPLAY_WINDOW, Window};
    use wfss_wire::media::COUNTER_LIMIT;

    /// A reference: the set of every counter accepted.
    #[test]
    fn the_window_against_a_reference() {
        let mut w = Window::new();
        let mut seen = std::collections::BTreeSet::new();
        let mut top: Option<u64> = None;
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        for _ in 0..200_000 {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            let base = top.unwrap_or(0);
            let c = match x % 5 {
                0 => base.saturating_add(x % 3),
                1 => base.saturating_sub(x % 5000),
                2 => base.saturating_add(x % 9000),
                3 => base.saturating_sub(x % 4100),
                _ => base.saturating_sub(4096).saturating_add(x % 3),
            };
            let want = match top {
                None => true,
                Some(t) => c > t || (t - c < REPLAY_WINDOW && !seen.contains(&c)),
            };
            assert_eq!(w.fresh(c), want, "{c} {top:?}");
            if want {
                w.mark(c);
                seen.insert(c);
                top = Some(top.map_or(c, |t| t.max(c)));
            }
        }
        assert!(!w.fresh(COUNTER_LIMIT));
        assert!(!w.fresh(u64::MAX));
    }

    #[test]
    fn the_edges_of_the_window() {
        let mut w = Window::new();
        w.mark(10_000);
        assert!(w.fresh(10_000 - 4095));
        assert!(!w.fresh(10_000 - 4096), "4096 below the highest: out");
        assert!(!w.fresh(10_000));
        w.mark(10_000 + 4096);
        assert!(w.fresh(10_001), "within the new window, never seen");
        assert!(!w.fresh(10_000), "left the window");
        w.mark(1 << 40);
        assert!(w.fresh((1 << 40) - 1));
        assert!(!w.fresh(10_001));
    }

    #[test]
    fn the_window_at_the_top_of_the_counters() {
        // fresh refuses such counters and the parsers never give them, but
        // mark must still end its loop there.
        let mut w = Window::new();
        w.mark(u64::MAX - 100);
        w.mark(u64::MAX - 1);
        w.mark(u64::MAX);
        assert_eq!(w.top(), Some(u64::MAX));
        assert!(!w.fresh(u64::MAX - 2));
        // Near the limit the window keeps its meaning.
        let mut w = Window::new();
        let l = COUNTER_LIMIT - 1;
        w.mark(l - 100);
        w.mark(l - 1);
        assert!(w.fresh(l - 2));
        assert!(!w.fresh(l - 100));
        w.mark(l);
        assert!(w.fresh(l - 3));
        assert!(!w.fresh(l - 1));
    }
}
