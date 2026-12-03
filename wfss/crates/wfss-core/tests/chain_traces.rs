// Sequences of handshakes on the chain rules of wfss-core (crate::chain)
// and the chain record of wfss-wire, against the properties of section 11:
// no alarm and no Refuse between honest sides, the two sides in step after
// every write of R, and the alarm for a copy or a rollback. The handshake
// kinds: ok (both write, both first records arrive), drop (T writes, its
// answer is lost: R sees nothing), halfok (both write, no first record arrives), ronly
// (only the first record of R reaches T), tonly (only that of T reaches R).
// steal makes a copy of the record of R; cloneok is a session of that copy
// confirmed by T; snapshot, restoreR and restoreT put an archive back.
//
// The handshake step below follows the rules of section 11, with the
// functions of the core for every rule; the cryptography is replaced by the
// values of the chain (tests/handshake.rs runs it for real).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    clippy::many_single_char_names,
    clippy::struct_excessive_bools,
    clippy::panic,
    clippy::doc_markdown,
    clippy::semicolon_if_nothing_returned,
    missing_docs,
    reason = "test code"
)]

mod common;

use common::TestRng;
use wfss_core::chain::{
    RRam, TRam, accepts, advanced, block, cand, confirmed, psk_choice, psk_of, r_outcome_six,
    r_refuse, r_success, r_unseen, t_read_only_six, t_refuse,
};
use wfss_core::ct::ct_eq;
use wfss_core::handshake::PskUsed;
use wfss_core::rng::below;
use wfss_wire::chain::ChainRecord;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Ok,
    Drop,
    HalfOk,
    ROnly,
    TOnly,
}

struct RSide {
    rec: ChainRecord,
    ram: RRam,
}

struct TSide {
    rec: ChainRecord,
    ram: TRam,
}

/// Fresh values for psks and fingerprints.
struct Ids(u32);

impl Ids {
    fn psk(&mut self) -> [u8; 32] {
        self.0 += 1;
        let mut v = [0xA0u8; 32];
        v[..4].copy_from_slice(&self.0.to_be_bytes());
        v
    }
    fn fp(&mut self) -> [u8; 16] {
        self.0 += 1;
        let mut v = [0xB0u8; 16];
        v[..4].copy_from_slice(&self.0.to_be_bytes());
        v
    }
}

#[derive(Default, Debug)]
struct Res {
    alarm: bool,
    refuse: bool,
    wrote_r: bool,
    wrote_t: bool,
}

fn matches(psk: &[u8; 32], t: &ChainRecord) -> bool {
    ct_eq(psk, &t.cur) || cand(t).is_some_and(|c| ct_eq(psk, c))
}

/// One handshake of the rules of section 11. `hostile`: the side
/// that opens is a copy, which never checks and never blocks.
fn hs(r: &mut RSide, t: &mut TSide, kind: Kind, ids: &mut Ids, hostile: bool, now: u64) -> Res {
    let seen = kind != Kind::Drop;
    let choice = psk_choice(&r.rec, &r.ram);
    let psk = *psk_of(&r.rec, choice);
    let mut res = Res::default();
    if t.rec.blocked {
        // Step 4: outcome 5 if the psk matches, otherwise silence.
        if matches(&psk, &t.rec) && seen && !hostile {
            block(&mut r.rec);
            res.alarm = true;
        } else {
            r_unseen(&mut r.ram);
        }
        return res;
    }
    if !matches(&psk, &t.rec) {
        // Step 5: Refuse.
        res.refuse = true;
        res.alarm |= t_refuse(&mut t.rec, &mut t.ram, now);
        if seen && !hostile {
            res.alarm |= r_refuse(&mut r.rec, &mut r.ram, choice);
        } else {
            r_unseen(&mut r.ram);
        }
        return res;
    }
    let ann_r = r.rec.confirmation;
    if !accepts(&t.rec, &ann_r) {
        // Step 7: T refuses the announcement of R.
        block(&mut t.rec);
        res.alarm = true;
        if seen && !hostile {
            block(&mut r.rec);
        } else {
            r_unseen(&mut r.ram);
        }
        return res;
    }
    let sid = ids.fp();
    let next = ids.psk();
    let ann_t = t.rec.confirmation;
    t.rec = advanced(&t.rec, &psk, &next, &sid, &ann_r).unwrap();
    res.wrote_t = true;
    if !seen {
        r_unseen(&mut r.ram);
        return res;
    }
    if !hostile && !accepts(&r.rec, &ann_t) {
        // R refuses the announcement of T: blocked, BYE 6 in its first record.
        block(&mut r.rec);
        res.alarm = true;
        if matches!(kind, Kind::Ok | Kind::ROnly) {
            block(&mut t.rec);
        }
        return res;
    }
    r.rec = advanced(&r.rec, &psk, &next, &sid, &ann_t).unwrap();
    r_success(&mut r.ram);
    res.wrote_r = true;
    if matches!(kind, Kind::Ok | Kind::ROnly)
        && let Some(x) = confirmed(&t.rec, &sid).unwrap()
    {
        t.rec = x;
    }
    if matches!(kind, Kind::Ok | Kind::TOnly)
        && let Some(x) = confirmed(&r.rec, &sid).unwrap()
    {
        r.rec = x;
    }
    res
}

fn fresh() -> (RSide, TSide) {
    let p0 = [0x01u8; 32];
    (
        RSide {
            rec: ChainRecord::new(&p0).unwrap(),
            ram: RRam::default(),
        },
        TSide {
            rec: ChainRecord::new(&p0).unwrap(),
            ram: TRam::default(),
        },
    )
}

fn in_step(r: &RSide, t: &TSide) -> bool {
    ct_eq(&r.rec.cur, &t.rec.cur) && ct_eq(&r.rec.cand, &t.rec.cand)
}

/// Events of the sequences.
#[derive(Default)]
struct World {
    alarm_at: Option<usize>,
    refuses: usize,
}

fn replay(trace: &[&str]) -> (World, RSide, TSide) {
    let (mut r, mut t) = fresh();
    let mut copy: Option<RSide> = None;
    let mut snap_r: Option<ChainRecord> = None;
    let mut snap_t: Option<ChainRecord> = None;
    let mut ids = Ids(100);
    let mut w = World::default();
    for (i, ev) in trace.iter().enumerate() {
        let now = u64::try_from(i).unwrap() * 100_000; // windows never overlap here
        let res = match *ev {
            "ok" | "drop" | "halfok" | "ronly" | "tonly" => {
                if r.rec.blocked {
                    // An honest R opens nothing on a blocked chain (17.1).
                    continue;
                }
                let k = match *ev {
                    "ok" => Kind::Ok,
                    "drop" => Kind::Drop,
                    "halfok" => Kind::HalfOk,
                    "ronly" => Kind::ROnly,
                    _ => Kind::TOnly,
                };
                hs(&mut r, &mut t, k, &mut ids, false, now)
            }
            "steal" => {
                copy = Some(RSide {
                    rec: r.rec.duplicate(),
                    ram: RRam::default(),
                });
                continue;
            }
            "cloneok" => {
                let c = copy.as_mut().unwrap();
                hs(c, &mut t, Kind::Ok, &mut ids, true, now)
            }
            "snapshot" => {
                snap_r = Some(r.rec.duplicate());
                snap_t = Some(t.rec.duplicate());
                continue;
            }
            "restoreR" => {
                r = RSide {
                    rec: snap_r.as_ref().unwrap().duplicate(),
                    ram: RRam::default(),
                };
                continue;
            }
            "restoreT" => {
                t = TSide {
                    rec: snap_t.as_ref().unwrap().duplicate(),
                    ram: TRam::default(),
                };
                continue;
            }
            other => panic!("unknown event {other}"),
        };
        w.refuses += usize::from(res.refuse);
        if res.alarm && w.alarm_at.is_none() {
            w.alarm_at = Some(i);
        }
    }
    (w, r, t)
}

#[test]
fn a_lost_answer_then_a_success_raise_no_alarm() {
    let (w, r, t) = replay(&["drop", "ok"]);
    assert_eq!(w.alarm_at, None);
    assert_eq!(w.refuses, 0);
    assert!(in_step(&r, &t));
}

#[test]
fn a_copy_confirmed_by_t_raises_the_alarm() {
    // A copy of R has a session confirmed by T: the first handshake of the
    // real R that gets a Resp raises the alarm before R writes.
    let (w, r, t) = replay(&["steal", "cloneok", "halfok", "ok"]);
    assert_eq!(w.alarm_at, Some(2));
    assert!(r.rec.blocked);
    assert!(r.rec.history.iter().all(|h| h == &[0; 16]), "R never wrote");
    assert!(
        !t.rec.blocked,
        "halfok: no first record, so no BYE 6 reached T"
    );
}

#[test]
fn a_rollback_of_r_beyond_a_confirmed_session() {
    let (w, r, _t) = replay(&["snapshot", "ok", "restoreR", "halfok", "ok"]);
    assert_eq!(w.alarm_at, Some(3));
    assert!(r.rec.blocked);
}

#[test]
fn a_rollback_of_r_beyond_a_session_never_confirmed() {
    // A rollback beyond a session registered on both sides and never
    // confirmed, with one lost answer: two Refuse, the alarm on both sides
    // (allowed: the cause is the rollback).
    let (w, r, t) = replay(&["snapshot", "halfok", "drop", "restoreR", "ok", "ok"]);
    assert_eq!(w.alarm_at, Some(5));
    assert_eq!(w.refuses, 2);
    assert!(r.rec.blocked && t.rec.blocked);
}

#[test]
fn a_rollback_of_t_beyond_a_session_never_confirmed() {
    let (w, _r, t) = replay(&["snapshot", "halfok", "restoreT", "drop", "ok"]);
    assert_eq!(w.alarm_at, Some(4));
    assert!(t.rec.blocked);
}

/// Random benign behaviours (lost answers and lost first
/// records, no copy, no rollback): never an alarm or a Refuse, and after
/// every write of R the two sides hold the same cur and cand.
#[test]
fn benign_behaviours_never_alarm() {
    let mut rng = TestRng::new(b"benign");
    let kinds = [Kind::Ok, Kind::Drop, Kind::HalfOk, Kind::ROnly, Kind::TOnly];
    for _ in 0..20_000 {
        let (mut r, mut t) = fresh();
        let mut ids = Ids(10);
        let len = below(&mut rng, 14).unwrap() + 1;
        for step in 0..len {
            let k = kinds[usize::try_from(below(&mut rng, 5).unwrap()).unwrap()];
            let res = hs(&mut r, &mut t, k, &mut ids, false, step * 61_000);
            assert!(!res.alarm && !res.refuse, "{k:?} at {step}");
            if res.wrote_r {
                assert!(in_step(&r, &t));
            }
        }
    }
}

/// Random behaviours with a copy of R: once T has confirmed a session
/// of the copy, the real R never writes its chain again, and its next
/// handshake in which it gets a Resp of T with both writes raises the alarm.
#[test]
fn a_confirmed_copy_never_lets_the_real_r_write() {
    let mut rng = TestRng::new(b"copy");
    let kinds = [Kind::Ok, Kind::Drop, Kind::HalfOk, Kind::ROnly, Kind::TOnly];
    let mut detected = 0usize;
    for _ in 0..20_000 {
        let (mut r, mut t) = fresh();
        let mut ids = Ids(10);
        let mut copy: Option<RSide> = None;
        let mut need_r = false;
        let len = below(&mut rng, 14).unwrap() + 2;
        for step in 0..len {
            let now = step * 61_000;
            match below(&mut rng, 8).unwrap() {
                0 if copy.is_none() => {
                    copy = Some(RSide {
                        rec: r.rec.duplicate(),
                        ram: RRam::default(),
                    })
                }
                1 | 2 if copy.is_some() => {
                    let k = kinds[usize::try_from(below(&mut rng, 5).unwrap()).unwrap()];
                    let c = copy.as_mut().unwrap();
                    let res = hs(c, &mut t, k, &mut ids, true, now);
                    if res.wrote_t && matches!(k, Kind::Ok | Kind::ROnly) {
                        need_r = true;
                    }
                }
                _ => {
                    if r.rec.blocked {
                        continue;
                    }
                    let k = kinds[usize::try_from(below(&mut rng, 5).unwrap()).unwrap()];
                    let res = hs(&mut r, &mut t, k, &mut ids, false, now);
                    assert!(!(need_r && res.wrote_r), "R wrote after a confirmed copy");
                    if need_r && k == Kind::Ok && res.wrote_t {
                        assert!(res.alarm, "detection of the copy");
                        detected += 1;
                    }
                }
            }
        }
    }
    assert!(
        detected > 100,
        "the search reaches the detection ({detected})"
    );
}

/// The alarm windows of T and the counted outcomes 6 of R (sections 16.3
/// and 17.3).
#[test]
fn windows_and_outcomes_six() {
    let (mut r, mut t) = fresh();
    // Two Refuse within 60 s, with a success in between, raise the alarm.
    assert!(!t_refuse(&mut t.rec, &mut t.ram, 1_000));
    t.rec.errors = 0; // the success in between
    assert!(t_refuse(&mut t.rec, &mut t.ram, 59_999));
    assert!(t.rec.blocked);
    // Two Refuse 60 s apart do not.
    let (_, mut t2) = fresh();
    assert!(!t_refuse(&mut t2.rec, &mut t2.ram, 0));
    t2.rec.errors = 0;
    assert!(!t_refuse(&mut t2.rec, &mut t2.ram, 60_000));
    // Read-only handshakes: the fourth counted within 60 s; slow ones do
    // not count.
    let (_, mut t3) = fresh();
    for i in 0..3 {
        assert!(!t_read_only_six(&mut t3.rec, &mut t3.ram, i * 1000, false));
        assert!(!t_read_only_six(
            &mut t3.rec,
            &mut t3.ram,
            i * 1000 + 1,
            true
        ));
    }
    assert!(t_read_only_six(&mut t3.rec, &mut t3.ram, 4000, false));
    // R: an outcome 6 after an unseen attempt does not count; the
    // second that counts is the alarm.
    r_unseen(&mut r.ram);
    assert!(!r_outcome_six(&mut r.rec, &mut r.ram));
    assert!(!r_outcome_six(&mut r.rec, &mut r.ram));
    assert!(r_outcome_six(&mut r.rec, &mut r.ram));
    assert!(r.rec.blocked);
    // Rule 4: a Refuse of cand makes the next attempt use cur; the second
    // Refuse in a row is the alarm.
    let (mut r2, _) = fresh();
    r2.rec.cand = [7; 32];
    assert_eq!(psk_choice(&r2.rec, &r2.ram), PskUsed::Cand);
    assert!(!r_refuse(&mut r2.rec, &mut r2.ram, PskUsed::Cand));
    assert_eq!(psk_choice(&r2.rec, &r2.ram), PskUsed::Cur);
    assert!(r_refuse(&mut r2.rec, &mut r2.ram, PskUsed::Cur));
    assert!(r2.rec.blocked);
}
