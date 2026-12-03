// The rules of the psk chains (section 11 of the specification) and
// the alarm windows of T (section 16.3), as operations on the chain record of
// wfss-wire and on the state of the chain kept in RAM. The names: rc
// (retry with cur, rule 4), six (counted outcomes
// 6 on R), unseen (the last attempt of R with an Init saw no answer), rw and
// ro (the 60 s windows of Refuse and of counted read-only handshakes on T).
//
// Writes (section 6.6): an advancing modification (rule 2, the anchor, a
// confirmation) is returned as a new record, which enters the state only
// after its write succeeded; a restricting one (errors, blocked) changes the
// record in place at once, and the caller writes it.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Psk chain rules and alarms.

use wfss_wire::chain::ChainRecord;

use crate::Error;
use crate::consts::{ALARM_READ_ONLY, ALARM_REFUSES, ALARM_WINDOW_MS, ERRORS_ALARM, R_SIX_ALARM};
use crate::ct::{ct_eq, ct_in, ct_is_zero};
use crate::handshake::PskUsed;

/// The RAM state of a chain on R (the side that opens).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RRam {
    /// Rule 4: the next attempt uses cur (`rc`).
    pub retry_cur: bool,
    /// Counted outcomes 6 without a Resp with outcome 0 to 4 in between.
    pub sixes: u8,
    /// The last attempt in which R sent the Init saw neither Resp nor
    /// Refuse.
    pub unseen: bool,
}

/// The instants of the events of the last 60 s (boot clock, ms).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Window<const N: usize> {
    at: [Option<u64>; N],
}

impl<const N: usize> Window<N> {
    const fn new() -> Self {
        Self { at: [None; N] }
    }

    /// Record an event at `now`; the number of events within the window,
    /// this one included. Older events fall out.
    fn push(&mut self, now: u64) -> usize {
        for slot in &mut self.at {
            if slot.is_some_and(|t| now.saturating_sub(t) >= ALARM_WINDOW_MS) {
                *slot = None;
            }
        }
        // Keep the N most recent: drop the oldest when full.
        if self.at.iter().all(Option::is_some)
            && let Some(oldest) = self.at.iter_mut().min_by_key(|s| s.unwrap_or(u64::MAX))
        {
            *oldest = None;
        }
        if let Some(free) = self.at.iter_mut().find(|s| s.is_none()) {
            *free = Some(now);
        }
        self.at.iter().filter(|s| s.is_some()).count()
    }
}

/// The RAM state of a chain on T (the side that answers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TRam {
    refuses: Window<ALARM_REFUSES>,
    read_only: Window<ALARM_READ_ONLY>,
}

impl Default for TRam {
    fn default() -> Self {
        Self {
            refuses: Window::new(),
            read_only: Window::new(),
        }
    }
}

/// Rule 1 with rule 4: the psk R puts in its Init.
#[must_use]
pub fn psk_choice(rec: &ChainRecord, ram: &RRam) -> PskUsed {
    if ram.retry_cur || ct_is_zero(&rec.cand) {
        PskUsed::Cur
    } else {
        PskUsed::Cand
    }
}

/// The bytes of a psk of the record.
#[must_use]
pub fn psk_of(rec: &ChainRecord, which: PskUsed) -> &[u8; 32] {
    match which {
        PskUsed::Cur => &rec.cur,
        PskUsed::Cand => &rec.cand,
    }
}

/// cand, if it is not zero (T tries it after cur).
#[must_use]
pub fn cand(rec: &ChainRecord) -> Option<&[u8; 32]> {
    (!ct_is_zero(&rec.cand)).then_some(&rec.cand)
}

/// Rule 5: an announcement is accepted if it is zero, a fingerprint of the
/// history, or the anchor. Every slot is compared.
#[must_use]
pub fn accepts(rec: &ChainRecord, ann: &[u8; 16]) -> bool {
    let zero = ct_is_zero(ann);
    let hist = ct_in(ann, &rec.history);
    let anchor = ct_eq(ann, &rec.anchor);
    zero | hist | anchor
}

/// Rule 2 and rule 5 after a successful handshake with the psk `psk`:
/// cur := psk, cand := next, the fingerprint appended to the history, the
/// anchor := the accepted announcement if it is not zero, errors := 0. A new
/// record: an advancing modification.
pub fn advanced(
    rec: &ChainRecord,
    psk: &[u8; 32],
    next: &[u8; 32],
    fingerprint: &[u8; 16],
    announcement: &[u8; 16],
) -> Result<ChainRecord, Error> {
    if ct_is_zero(psk) || ct_is_zero(next) {
        return Err(Error::Zero);
    }
    let mut out = rec.duplicate();
    out.cur = *psk;
    out.cand = *next;
    out.push_history(fingerprint)?;
    if !ct_is_zero(announcement) {
        out.anchor = *announcement;
    }
    out.errors = 0;
    Ok(out)
}

/// The position of a fingerprint in the history (0 the oldest), if it is
/// there. Every slot is compared.
fn position(rec: &ChainRecord, fp: &[u8; 16]) -> Option<usize> {
    if ct_is_zero(fp) {
        return None;
    }
    let mut at = None;
    for (i, h) in rec.history.iter().enumerate() {
        if ct_eq(h, fp) {
            at = Some(i);
        }
    }
    at
}

/// Rule 6: confirmation := the fingerprint of the session, with section 11.3:
/// only for a session of the history more recent than the one already
/// confirmed. A session whose first record arrives late (its side wrote
/// slowly) never takes the place of a more recent session already
/// confirmed, which may be the session of a copy. A new record, or
/// `None` when nothing changes.
pub fn confirmed(rec: &ChainRecord, fingerprint: &[u8; 16]) -> Result<Option<ChainRecord>, Error> {
    if ct_is_zero(fingerprint) {
        return Err(Error::Zero);
    }
    let Some(new) = position(rec, fingerprint) else {
        return Ok(None);
    };
    if position(rec, &rec.confirmation).is_some_and(|cur| cur >= new) {
        return Ok(None);
    }
    let mut out = rec.duplicate();
    out.confirmation = *fingerprint;
    Ok(Some(out))
}

/// Mark the chain blocked (the alarm): restricting, in place.
pub fn block(rec: &mut ChainRecord) {
    rec.blocked = true;
}

/// T, step 5 on a chain not busy: neither psk matched. errors + 1 in place
/// (written before the Refuse leaves, rule 4), the Refuse in the 60 s
/// window. Returns true for the alarm (the record is then blocked). After a
/// success, errors := 0 is in the new record of [`advanced`], and the window
/// stays: a second Refuse within 60 s counts across a success.
pub fn t_refuse(rec: &mut ChainRecord, ram: &mut TRam, now: u64) -> bool {
    rec.errors = rec.errors.saturating_add(1);
    let in_window = ram.refuses.push(now);
    let alarm = rec.errors >= ERRORS_ALARM || in_window >= ALARM_REFUSES;
    if alarm {
        block(rec);
    }
    alarm
}

/// T, a read-only handshake whose psk did not match: only the window
/// (section 16.1). True for the alarm.
pub fn t_read_only_refuse(rec: &mut ChainRecord, ram: &mut TRam, now: u64) -> bool {
    let alarm = ram.refuses.push(now) >= ALARM_REFUSES;
    if alarm {
        block(rec);
    }
    alarm
}

/// T, a read-only handshake answered with outcome 6. `slow`: the holder was
/// slow (section 16.3), and this one does not count. True for the alarm.
pub fn t_read_only_six(rec: &mut ChainRecord, ram: &mut TRam, now: u64, slow: bool) -> bool {
    if slow {
        return false;
    }
    let alarm = ram.read_only.push(now) >= ALARM_READ_ONLY;
    if alarm {
        block(rec);
    }
    alarm
}

/// R, a Refuse whose MAC verified (rule 4): errors + 1 in place, written
/// before anything more on the chain; the next attempt uses cur if this one
/// used cand. True for the alarm (the record is then blocked).
pub fn r_refuse(rec: &mut ChainRecord, ram: &mut RRam, used: PskUsed) -> bool {
    rec.errors = rec.errors.saturating_add(1);
    ram.unseen = false;
    let alarm = rec.errors >= ERRORS_ALARM;
    if alarm {
        block(rec);
        ram.retry_cur = false;
    } else {
        ram.retry_cur = used == PskUsed::Cand;
    }
    alarm
}

/// R, an outcome 6 whose Resp passed every check: counted unless the last
/// attempt with an Init was unseen. True for the alarm (the record
/// is then blocked).
pub fn r_outcome_six(rec: &mut ChainRecord, ram: &mut RRam) -> bool {
    if !ram.unseen {
        ram.sixes = ram.sixes.saturating_add(1);
    }
    ram.unseen = false;
    ram.retry_cur = false;
    let alarm = ram.sixes >= R_SIX_ALARM;
    if alarm {
        block(rec);
    }
    alarm
}

/// R, a Resp with outcome 0 to 4 written: the RAM state starts again.
pub fn r_success(ram: &mut RRam) {
    *ram = RRam::default();
}

/// R, an attempt that sent the Init and saw neither Resp nor Refuse.
pub fn r_unseen(ram: &mut RRam) {
    ram.unseen = true;
    ram.retry_cur = false;
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test code")]
mod tests {
    use super::confirmed;
    use wfss_wire::chain::ChainRecord;

    #[test]
    fn confirmations_move_forward_in_the_history() {
        let mut rec = ChainRecord::new(&[1; 32]).unwrap();
        for i in 1..=3u8 {
            rec.push_history(&[i; 16]).unwrap();
        }
        // From zero: any session of the history.
        let two = confirmed(&rec, &[2; 16]).unwrap().unwrap();
        assert_eq!(two.confirmation, [2; 16]);
        // Forward: yes; the same or back: nothing.
        assert!(confirmed(&two, &[3; 16]).unwrap().is_some());
        assert!(confirmed(&two, &[2; 16]).unwrap().is_none());
        assert!(confirmed(&two, &[1; 16]).unwrap().is_none());
        // A fingerprint not in the history: nothing; zero: an error.
        assert!(confirmed(&two, &[9; 16]).unwrap().is_none());
        assert!(confirmed(&two, &[0; 16]).is_err());
        // A confirmation that left the history (older than 16 sessions):
        // every session of the history is more recent.
        let mut old = two.duplicate();
        old.confirmation = [7; 16];
        assert!(confirmed(&old, &[1; 16]).unwrap().is_some());
    }
}
