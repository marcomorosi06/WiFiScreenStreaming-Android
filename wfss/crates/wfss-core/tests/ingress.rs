// The connection machine of T (crate::ingress) with two real devices: R
// builds its messages with the functions of the core, T runs everything
// through the machine. The whole handshake; a Refuse after its write; the
// fixed instants (section 12.5: a wrong mac1, a wrong tag
// and a recent Hello close at the same instant, 100 ms after the Hello; the
// Challenge never before 10 ms); the extra byte; the deadlines; a
// read-only handshake behind a holder, outcome 6 and BYE 6; the slots of
// section 12.4 (a new Hello of an honest R is not evicted by a flood
// between its Challenge and its Init).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::too_many_lines,
    missing_docs,
    reason = "test code"
)]

mod common;

use common::{Pair, TestRng, paired};
use wfss_core::addr::Ip;
use wfss_core::handshake::{InitInput, Initiator};
use wfss_core::ingress::{Action, Admission, AnsweredChain, Ctx, Event, Ingress, Limits};
use wfss_core::keys::{Mac1Key, PairInfo, PairKeys, Statics, psk0};
use wfss_core::messages::{build_hello, refuse_ok};
use wfss_core::secret::Secret;
use wfss_wire::chain::ChainRecord;
use wfss_wire::hs::{
    Challenge, Flows, Init, InitPayload, Outcome, Refuse, Resp, RespPayload, Session, prologue,
};

const R_IP: Ip = Ip::V4([192, 168, 1, 10]);
const T_IP: Ip = Ip::V4([192, 168, 1, 2]);

struct Allow;

impl Admission for Allow {
    fn decide(&mut self, _chain: usize, _guest: bool, asked: &InitPayload) -> RespPayload {
        RespPayload {
            outcome: Outcome::Accepted,
            session: Some(Session {
                flows: Flows {
                    video: asked.flows.video,
                    audio: false,
                    control: false,
                },
                codec: 1,
                multicast: false,
                video_datagram: 1200,
                media_index: 77,
                audio: None,
                local_addr: [0; 16],
                local_port: 0,
            }),
            confirmation: [0; 16],
            t_max: 0,
        }
    }
}

fn payload() -> InitPayload {
    InitPayload {
        flows: Flows {
            video: true,
            audio: false,
            control: false,
        },
        h265: false,
        max_width: 1920,
        max_height: 1080,
        max_fps: 30,
        max_datagram: 1400,
        media_index: 9,
        media_port: 40_000,
        multicast: false,
        confirmation: [0; 16],
    }
}

struct World {
    p: Pair,
    r_keys: PairKeys,
    r_mac1: Mac1Key,
    r_st: Statics,
    psk0: Secret<32>,
    ingress: Ingress,
    rng: TestRng,
}

fn world() -> World {
    world_at(0)
}

/// The world with the maximum of T on the chain at `max`.
fn world_at(max: u64) -> World {
    let p = paired();
    let r_keys = PairKeys::derive(&p.a, 0).unwrap();
    let r_mac1 = Mac1Key::out(&p.a, 0).unwrap();
    let r_st = PairInfo::read(&p.a, 0).unwrap().opens();
    let t_st = PairInfo::read(&p.b, 0).unwrap().answers();
    let psk0 = psk0(&p.b, 0, &t_st).unwrap();
    let chain = AnsweredChain {
        pair: 0,
        statics: t_st,
        keys: PairKeys::derive(&p.b, 0).unwrap(),
        record: {
            let mut r = ChainRecord::new(psk0.expose()).unwrap();
            r.hello_counter = max;
            r
        },
        guest: false,
    };
    let mac1 = vec![Mac1Key::incoming(&p.b, 0).unwrap().unwrap()];
    let limits = Limits {
        mac1_rate: 20_000,
        tag_rate: 20_000,
        slow_rate: 20_000,
        handshake_rate: 100,
        queue: 4096,
        slots: 256,
    };
    let ingress = Ingress::new(limits, vec![chain], mac1, 0).unwrap();
    World {
        p,
        r_keys,
        r_mac1,
        r_st,
        psk0,
        ingress,
        rng: TestRng::new(b"ingress T"),
    }
}

/// What the machine emitted, with the raw instant of the call.
type Log = Vec<(u64, Action)>;

fn call(w: &mut World, now: u64, ev: Option<Event<'_>>, log: &mut Log) {
    let mut allow = Allow;
    let mut cx = Ctx {
        dev: &w.p.b,
        rng: &mut w.rng,
        admission: &mut allow,
        raw: now,
        boot: now,
    };
    let out = match ev {
        Some(e) => w.ingress.handle(&mut cx, &e),
        None => w.ingress.poll(&mut cx),
    };
    for a in out {
        log.push((now, a));
    }
}

/// Poll every millisecond from `from` to `to` included.
fn run(w: &mut World, from: u64, to: u64, log: &mut Log) {
    for t in from..=to {
        call(w, t, None, log);
    }
}

fn challenge_of(log: &Log, conn: u64) -> Option<(u64, [u8; 32])> {
    log.iter().find_map(|(t, a)| match a {
        Action::Challenge { conn: c, bytes } if *c == conn => {
            Some((*t, Challenge::parse(bytes).unwrap().challenge))
        }
        _ => None,
    })
}

fn closed_at(log: &Log, conn: u64) -> Option<(u64, bool)> {
    log.iter().find_map(|(t, a)| match a {
        Action::Close { conn: c, silent } if *c == conn => Some((*t, *silent)),
        _ => None,
    })
}

fn write_of(log: &Log) -> Option<(u64, bool)> {
    log.iter().rev().find_map(|(_, a)| match a {
        Action::Write {
            write, advancing, ..
        } => Some((*write, *advancing)),
        _ => None,
    })
}

fn arrive(w: &mut World, conn: u64, peer: Ip, at: u64, log: &mut Log) {
    let ev = Event::Arrive {
        conn,
        peer,
        local: T_IP,
        local_port: 14114,
        interface_ok: true,
        at,
    };
    call(w, at, Some(ev), log);
}

fn hello(w: &World, n: u64, random: u8) -> wfss_wire::hs::Hello {
    build_hello(&w.r_keys, &w.r_mac1, &w.r_st, n, &[random; 8]).unwrap()
}

fn send_hello(w: &mut World, conn: u64, h: &wfss_wire::hs::Hello, at: u64, log: &mut Log) {
    let b = h.to_bytes();
    call(
        w,
        at,
        Some(Event::Hello {
            conn,
            bytes: &b,
            at,
        }),
        log,
    );
}

/// R's Init for a Hello and a Challenge, with `psk`.
fn init_for(
    w: &World,
    h: &wfss_wire::hs::Hello,
    ch: &[u8; 32],
    psk: &[u8; 32],
    label: &[u8],
) -> (Init, Initiator) {
    let prol = prologue(&h.nonce_r(), ch);
    let pl = payload();
    let input = InitInput {
        pair: 0,
        statics: w.r_st,
        prologue: &prol,
        psk,
        payload: &pl,
        keys: &w.r_keys,
        mac1: &w.r_mac1,
    };
    Initiator::start(&w.p.a, &input, &mut TestRng::new(label)).unwrap()
}

#[test]
fn a_whole_handshake_through_the_machine() {
    let mut w = world();
    let mut log = Log::new();
    arrive(&mut w, 1, R_IP, 1000, &mut log);
    let h = hello(&w, 1, 1);
    send_hello(&mut w, 1, &h, 1000, &mut log);
    run(&mut w, 1001, 1009, &mut log);
    assert!(challenge_of(&log, 1).is_none(), "no Challenge before 10 ms");
    run(&mut w, 1010, 1010, &mut log);
    let (at, ch) = challenge_of(&log, 1).unwrap();
    assert_eq!(at, 1010);
    let psk = *w.psk0.expose();
    let (init, state) = init_for(&w, &h, &ch, &psk, b"R init 1");
    let ib = init.to_bytes();
    call(
        &mut w,
        1050,
        Some(Event::Init {
            conn: 1,
            bytes: &ib,
            at: 1050,
        }),
        &mut log,
    );
    let (write, advancing) = write_of(&log).unwrap();
    assert!(advancing);
    assert!(
        !log.iter().any(|(_, a)| matches!(a, Action::Resp { .. })),
        "no Resp before the write"
    );
    call(
        &mut w,
        1060,
        Some(Event::WriteDone {
            write,
            ok: true,
            started: 1051,
            ended: 1060,
        }),
        &mut log,
    );
    let resp = log.iter().find_map(|(_, a)| match a {
        Action::Resp { bytes, outcome, .. } => Some((Resp::parse(bytes).unwrap(), *outcome)),
        _ => None,
    });
    let (resp, outcome) = resp.unwrap();
    assert_eq!(outcome, Outcome::Accepted);
    let keys_t = log.iter().find_map(|(_, a)| match a {
        Action::Session { keys, .. } => Some(keys.fingerprint().to_owned()),
        _ => None,
    });
    let done = state.finish(&w.p.a, 0, &w.r_keys, &resp).unwrap();
    assert_eq!(Some(done.keys.fingerprint().to_owned()), keys_t);
    // T wrote the address and port of the connection.
    let s = done.payload.session.unwrap();
    assert_eq!(s.local_addr, T_IP.to_resp());
    assert_eq!(s.local_port, 14114);
    assert_eq!(done.payload.t_max, 1);
    // The chain of T advanced: cur = psk0, cand = psk next, the fingerprint.
    let rec = w.ingress.record(0).unwrap();
    assert_eq!(&rec.cur, w.psk0.expose());
    assert_eq!(&rec.cand, done.keys.psk_next());
    assert_eq!(&rec.history[15], done.keys.fingerprint());
    assert_eq!(rec.hello_counter, 1);
}

#[test]
fn a_wrong_psk_gets_a_refuse_after_its_write() {
    let mut w = world();
    let mut log = Log::new();
    arrive(&mut w, 1, R_IP, 0, &mut log);
    let h = hello(&w, 1, 2);
    send_hello(&mut w, 1, &h, 0, &mut log);
    run(&mut w, 1, 10, &mut log);
    let (_, ch) = challenge_of(&log, 1).unwrap();
    let (init, state) = init_for(&w, &h, &ch, &[0x99; 32], b"R wrong");
    let ib = init.to_bytes();
    call(
        &mut w,
        40,
        Some(Event::Init {
            conn: 1,
            bytes: &ib,
            at: 40,
        }),
        &mut log,
    );
    let (write, advancing) = write_of(&log).unwrap();
    assert!(!advancing);
    assert_eq!(
        w.ingress.record(0).unwrap().errors,
        1,
        "errors + 1 holds at once"
    );
    assert!(
        !log.iter().any(|(_, a)| matches!(a, Action::Refuse { .. })),
        "the Refuse waits for its write"
    );
    call(
        &mut w,
        45,
        Some(Event::WriteDone {
            write,
            ok: true,
            started: 41,
            ended: 45,
        }),
        &mut log,
    );
    let refuse = log.iter().find_map(|(_, a)| match a {
        Action::Refuse { bytes, .. } => Some(Refuse::parse(bytes).unwrap()),
        _ => None,
    });
    let prol = prologue(&h.nonce_r(), &ch);
    assert!(
        refuse_ok(
            &w.r_keys,
            &w.r_st,
            &prol,
            state.init_bytes(),
            &refuse.unwrap()
        )
        .unwrap()
    );
    // A failed write: no Refuse, a silent close.
    let mut w = world();
    let mut log = Log::new();
    arrive(&mut w, 2, R_IP, 0, &mut log);
    let h = hello(&w, 1, 3);
    send_hello(&mut w, 2, &h, 0, &mut log);
    run(&mut w, 1, 10, &mut log);
    let (_, ch) = challenge_of(&log, 2).unwrap();
    let (init, _s) = init_for(&w, &h, &ch, &[0x98; 32], b"R wrong 2");
    let ib = init.to_bytes();
    call(
        &mut w,
        40,
        Some(Event::Init {
            conn: 2,
            bytes: &ib,
            at: 40,
        }),
        &mut log,
    );
    let (write, _) = write_of(&log).unwrap();
    call(
        &mut w,
        45,
        Some(Event::WriteDone {
            write,
            ok: false,
            started: 41,
            ended: 45,
        }),
        &mut log,
    );
    assert!(!log.iter().any(|(_, a)| matches!(a, Action::Refuse { .. })));
    assert_eq!(closed_at(&log, 2), Some((45, true)));
}

#[test]
fn every_failure_of_the_hello_closes_at_the_same_instant() {
    // A wrong mac1, a wrong tag (the right entry key, the statics of
    // another pair), and a recent Hello all close 100 ms after the Hello.
    let mut w = world();
    let mut log = Log::new();
    let good = hello(&w, 1, 4);
    let mut bad_mac1 = good.to_bytes();
    bad_mac1[60] ^= 1;
    let other = Statics {
        s_i: w.r_st.s_r,
        s_r: w.r_st.s_i,
    };
    let bad_tag = build_hello(&w.r_keys, &w.r_mac1, &other, 1, &[4; 8]).unwrap();
    arrive(&mut w, 1, Ip::V4([192, 168, 1, 21]), 0, &mut log);
    call(
        &mut w,
        0,
        Some(Event::Hello {
            conn: 1,
            bytes: &bad_mac1,
            at: 0,
        }),
        &mut log,
    );
    arrive(&mut w, 2, Ip::V4([192, 168, 1, 22]), 0, &mut log);
    send_hello(&mut w, 2, &bad_tag, 0, &mut log);
    // A Hello that passes, then the same Hello again from elsewhere 3 s
    // later: recent.
    arrive(&mut w, 3, R_IP, 0, &mut log);
    send_hello(&mut w, 3, &good, 0, &mut log);
    run(&mut w, 1, 200, &mut log);
    assert_eq!(closed_at(&log, 1), Some((100, true)));
    assert_eq!(closed_at(&log, 2), Some((100, true)));
    assert_eq!(challenge_of(&log, 3).map(|c| c.0), Some(10));
    arrive(&mut w, 4, Ip::V4([192, 168, 1, 23]), 3000, &mut log);
    send_hello(&mut w, 4, &good, 3000, &mut log);
    run(&mut w, 3001, 3200, &mut log);
    assert_eq!(closed_at(&log, 4), Some((3100, true)));
    assert!(challenge_of(&log, 4).is_none());
}

#[test]
fn extra_byte_and_deadlines() {
    let mut w = world();
    let mut log = Log::new();
    // An extra byte after the Hello, before the Challenge: closed at the
    // instant of a failure of the Hello, without a Challenge.
    arrive(&mut w, 1, R_IP, 0, &mut log);
    let h = hello(&w, 1, 5);
    send_hello(&mut w, 1, &h, 0, &mut log);
    call(&mut w, 3, Some(Event::Extra { conn: 1, at: 3 }), &mut log);
    run(&mut w, 4, 200, &mut log);
    assert!(challenge_of(&log, 1).is_none());
    assert_eq!(closed_at(&log, 1), Some((100, true)));
    // No Hello within 2 s: closed at the deadline.
    arrive(&mut w, 2, Ip::V4([192, 168, 1, 30]), 1000, &mut log);
    run(&mut w, 1001, 3100, &mut log);
    assert_eq!(closed_at(&log, 2), Some((3000, true)));
    // No Init within 2 s of the Challenge.
    arrive(&mut w, 3, R_IP, 5000, &mut log);
    let h = hello(&w, 2, 6);
    send_hello(&mut w, 3, &h, 5000, &mut log);
    run(&mut w, 5001, 7100, &mut log);
    assert_eq!(challenge_of(&log, 3).map(|c| c.0), Some(5010));
    assert_eq!(closed_at(&log, 3), Some((7010, true)));
    // A peer outside the local ranges never gets anything.
    arrive(&mut w, 4, Ip::V4([8, 8, 8, 8]), 8000, &mut log);
    run(&mut w, 8001, 8200, &mut log);
    assert_eq!(closed_at(&log, 4), Some((8100, true)));
}

#[test]
fn read_only_behind_a_holder_then_bye_6() {
    let mut w = world();
    let mut log = Log::new();
    let psk = *w.psk0.expose();
    // Connection 1 takes the chain; its write is slow to end.
    arrive(&mut w, 1, R_IP, 0, &mut log);
    let h1 = hello(&w, 1, 7);
    send_hello(&mut w, 1, &h1, 0, &mut log);
    run(&mut w, 1, 10, &mut log);
    let (_, ch1) = challenge_of(&log, 1).unwrap();
    let (i1, _s1) = init_for(&w, &h1, &ch1, &psk, b"holder");
    let b1 = i1.to_bytes();
    call(
        &mut w,
        30,
        Some(Event::Init {
            conn: 1,
            bytes: &b1,
            at: 30,
        }),
        &mut log,
    );
    let (write1, _) = write_of(&log).unwrap();
    // Connection 2 (a copy of the keys of R, from another address) passes
    // the tag of its Init while the holder writes: it waits.
    let src = Ip::V4([192, 168, 1, 77]);
    arrive(&mut w, 2, src, 40, &mut log);
    let h2 = hello(&w, 2, 8);
    send_hello(&mut w, 2, &h2, 40, &mut log);
    run(&mut w, 41, 50, &mut log);
    let (_, ch2) = challenge_of(&log, 2).unwrap();
    let (i2, s2) = init_for(&w, &h2, &ch2, &psk, b"copy");
    let b2 = i2.to_bytes();
    call(
        &mut w,
        60,
        Some(Event::Init {
            conn: 2,
            bytes: &b2,
            at: 60,
        }),
        &mut log,
    );
    assert!(
        !log.iter()
            .any(|(_, a)| matches!(a, Action::Resp { conn: 2, .. }))
    );
    // The holder finishes: connection 2 goes on read-only, outcome 6.
    call(
        &mut w,
        100,
        Some(Event::WriteDone {
            write: write1,
            ok: true,
            started: 31,
            ended: 100,
        }),
        &mut log,
    );
    run(&mut w, 101, 105, &mut log);
    let six = log.iter().find_map(|(_, a)| match a {
        Action::Resp {
            conn: 2,
            bytes,
            outcome,
        } => Some((Resp::parse(bytes).unwrap(), *outcome)),
        _ => None,
    });
    let (resp, outcome) = six.unwrap();
    assert_eq!(outcome, Outcome::ChainBusy);
    let done = s2.finish(&w.p.a, 0, &w.r_keys, &resp).unwrap();
    assert_eq!(done.payload.outcome, Outcome::ChainBusy);
    assert_eq!(done.payload.t_max, 2);
    // Nothing of the read-only handshake was written: the record is that of
    // the holder's write.
    let before = w.ingress.record(0).unwrap().cand;
    // BYE 6 in the first record of R: the alarm, the chain blocked.
    call(
        &mut w,
        150,
        Some(Event::FirstRecord {
            conn: 2,
            bye6: true,
        }),
        &mut log,
    );
    assert!(
        log.iter()
            .any(|(_, a)| matches!(a, Action::Alarm { chain: 0 }))
    );
    assert!(w.ingress.record(0).unwrap().blocked);
    assert_eq!(w.ingress.record(0).unwrap().cand, before);
}

#[test]
fn an_honest_new_hello_is_not_evicted_by_a_flood() {
    // After its Challenge the connection of a new Hello on a free
    // chain cannot be evicted for 500 ms; a flood of connections that send
    // nothing, from 40 addresses, fills the openings meanwhile.
    let mut w = world();
    let mut log = Log::new();
    arrive(&mut w, 1, R_IP, 0, &mut log);
    let h = hello(&w, 1, 9);
    send_hello(&mut w, 1, &h, 0, &mut log);
    run(&mut w, 1, 10, &mut log);
    let (_, ch) = challenge_of(&log, 1).unwrap();
    for i in 0..40u8 {
        arrive(
            &mut w,
            100 + u64::from(i),
            Ip::V4([10, 0, 0, i + 1]),
            20 + u64::from(i),
            &mut log,
        );
    }
    assert!(
        closed_at(&log, 1).is_none(),
        "the honest connection is still open"
    );
    let psk = *w.psk0.expose();
    let (init, _s) = init_for(&w, &h, &ch, &psk, b"honest");
    let ib = init.to_bytes();
    call(
        &mut w,
        80,
        Some(Event::Init {
            conn: 1,
            bytes: &ib,
            at: 80,
        }),
        &mut log,
    );
    assert!(
        write_of(&log).is_some_and(|(_, adv)| adv),
        "the honest Init goes on to its write"
    );
    // The flood evicted only its own connections.
    let evicted = log
        .iter()
        .filter(|(_, a)| matches!(a, Action::Close { conn, .. } if *conn >= 100))
        .count();
    assert!(evicted >= 40 - 15, "{evicted}");
}

#[test]
fn an_honest_new_hello_is_not_evicted_by_challenged_lane_connections() {
    // The openings fill with connections that have their Challenge and are
    // evictable: old Hellos of R recorded by an attacker and repeated from
    // 20 addresses (the lane). A new arrival must evict one of them, never
    // the new Hello of the honest R within its 500 ms.
    let mut w = world_at(100);
    let mut log = Log::new();
    arrive(&mut w, 1, R_IP, 0, &mut log);
    let h = hello(&w, 101, 10);
    send_hello(&mut w, 1, &h, 0, &mut log);
    run(&mut w, 1, 10, &mut log);
    let (_, ch) = challenge_of(&log, 1).unwrap();
    let old = hello(&w, 10, 11);
    for i in 0..20u8 {
        let t = 20 + u64::from(i) * 5;
        let conn = 100 + u64::from(i);
        arrive(&mut w, conn, Ip::V4([10, 0, 1, i + 1]), t, &mut log);
        send_hello(&mut w, conn, &old, t, &mut log);
        run(&mut w, t + 1, t + 4, &mut log);
    }
    run(&mut w, 121, 140, &mut log);
    let lane_challenges = (100..120u64)
        .filter(|&c| challenge_of(&log, c).is_some())
        .count();
    assert!(
        lane_challenges >= 16,
        "the lane got its Challenges ({lane_challenges})"
    );
    assert!(
        closed_at(&log, 1).is_none(),
        "the honest connection is still open"
    );
    let psk = *w.psk0.expose();
    let (init, _s) = init_for(&w, &h, &ch, &psk, b"honest lane");
    let ib = init.to_bytes();
    call(
        &mut w,
        150,
        Some(Event::Init {
            conn: 1,
            bytes: &ib,
            at: 150,
        }),
        &mut log,
    );
    assert!(
        write_of(&log).is_some_and(|(_, adv)| adv),
        "the honest Init goes on to its write"
    );
}

fn writes(log: &Log) -> Vec<(u64, bool)> {
    log.iter()
        .filter_map(|(_, a)| match a {
            Action::Write {
                write, advancing, ..
            } => Some((*write, *advancing)),
            _ => None,
        })
        .collect()
}

fn last_dirty(log: &Log) -> Option<ChainRecord> {
    log.iter().rev().find_map(|(_, a)| match a {
        Action::Dirty { record, .. } => Some(record.duplicate()),
        _ => None,
    })
}

/// R opens `conn` from `peer` at `at` with counter `n` and sends its Init
/// with `psk` 30 ms later.
fn open_with_init(
    w: &mut World,
    conn: u64,
    peer: Ip,
    n: u64,
    at: u64,
    psk: &[u8; 32],
    log: &mut Log,
) -> Initiator {
    arrive(w, conn, peer, at, log);
    let h = hello(w, n, u8::try_from(n % 251).unwrap());
    send_hello(w, conn, &h, at, log);
    run(w, at + 1, at + 10, log);
    let (_, ch) = challenge_of(log, conn).unwrap();
    let (init, state) = init_for(w, &h, &ch, psk, &conn.to_be_bytes());
    let ib = init.to_bytes();
    call(
        w,
        at + 30,
        Some(Event::Init {
            conn,
            bytes: &ib,
            at: at + 30,
        }),
        log,
    );
    state
}

#[test]
fn the_holder_keeps_the_chain_until_its_write_ends() {
    // The connection of the holder resets right after
    // its Init, its write is slow. 2.2 s after the reset an Init with the
    // keys of R, from another address, must not take the chain: a second
    // advancing write from the same record would be pending with the first.
    let mut w = world();
    let mut log = Log::new();
    let psk = *w.psk0.expose();
    let _s1 = open_with_init(&mut w, 1, R_IP, 1, 0, &psk, &mut log);
    let (write1, adv) = write_of(&log).unwrap();
    assert!(adv);
    call(&mut w, 40, Some(Event::PeerClosed { conn: 1 }), &mut log);
    assert_eq!(closed_at(&log, 1), Some((40, true)));
    let s2 = open_with_init(
        &mut w,
        2,
        Ip::V4([192, 168, 1, 88]),
        2,
        2240,
        &psk,
        &mut log,
    );
    run(&mut w, 2271, 2400, &mut log);
    assert_eq!(
        writes(&log).len(),
        1,
        "no second write while the first is pending"
    );
    assert!(!log.iter().any(|(_, a)| matches!(a, Action::Resp { .. })));
    // The write ends: connection 2 goes on read-only, outcome 6.
    call(
        &mut w,
        2400,
        Some(Event::WriteDone {
            write: write1,
            ok: true,
            started: 31,
            ended: 2400,
        }),
        &mut log,
    );
    run(&mut w, 2401, 2410, &mut log);
    let resp = log.iter().find_map(|(_, a)| match a {
        Action::Resp {
            conn: 2,
            bytes,
            outcome,
        } => Some((Resp::parse(bytes).unwrap(), *outcome)),
        _ => None,
    });
    let (resp, outcome) = resp.unwrap();
    assert_eq!(outcome, Outcome::ChainBusy);
    assert_eq!(
        s2.finish(&w.p.a, 0, &w.r_keys, &resp)
            .unwrap()
            .payload
            .outcome,
        Outcome::ChainBusy
    );
    assert_eq!(writes(&log).len(), 1);
    // The write of connection 1 is the state, though its Resp never left.
    assert_ne!(
        w.ingress.record(0).unwrap().cand,
        ChainRecord::new(w.psk0.expose()).unwrap().cand
    );
}

#[test]
fn a_hello_burned_during_a_write_is_kept() {
    // A restricting change while an advancing write is pending: the image
    // keeps the advancing record and gets the new maximum; the commit does
    // not lower it.
    let mut w = world();
    let mut log = Log::new();
    let psk = *w.psk0.expose();
    let _s1 = open_with_init(&mut w, 1, R_IP, 1, 0, &psk, &mut log);
    let pending = log
        .iter()
        .find_map(|(_, a)| match a {
            Action::Write { record, .. } => Some(record.duplicate()),
            _ => None,
        })
        .unwrap();
    let (write1, _) = write_of(&log).unwrap();
    arrive(&mut w, 3, R_IP, 100, &mut log);
    let h5 = hello(&w, 5, 55);
    send_hello(&mut w, 3, &h5, 100, &mut log);
    run(&mut w, 101, 120, &mut log);
    let img = last_dirty(&log).unwrap();
    assert_eq!(img.hello_counter, 5);
    assert_eq!(
        img.cand, pending.cand,
        "the image keeps the pending advancing record"
    );
    assert_eq!(img.cur, pending.cur);
    call(
        &mut w,
        130,
        Some(Event::WriteDone {
            write: write1,
            ok: true,
            started: 31,
            ended: 130,
        }),
        &mut log,
    );
    let rec = w.ingress.record(0).unwrap();
    assert_eq!(
        rec.hello_counter, 5,
        "the commit does not lower the maximum"
    );
    assert_eq!(rec.cand, pending.cand);
}

#[test]
fn a_failed_advancing_write_leaves_the_image() {
    let mut w = world();
    let mut log = Log::new();
    let psk = *w.psk0.expose();
    let before = w.ingress.record(0).unwrap().duplicate();
    let _s1 = open_with_init(&mut w, 1, R_IP, 1, 0, &psk, &mut log);
    let (write1, _) = write_of(&log).unwrap();
    let n = log.len();
    call(
        &mut w,
        50,
        Some(Event::WriteDone {
            write: write1,
            ok: false,
            started: 31,
            ended: 50,
        }),
        &mut log,
    );
    let img = log[n..]
        .iter()
        .find_map(|(_, a)| match a {
            Action::Dirty { record, .. } => Some(record.duplicate()),
            _ => None,
        })
        .unwrap();
    assert_eq!(img.cur, before.cur);
    assert_eq!(img.cand, before.cand);
    assert_eq!(img.hello_counter, 1, "the burned maximum stays");
    assert_eq!(w.ingress.record(0).unwrap().cand, before.cand);
    assert_eq!(closed_at(&log, 1), Some((50, true)));
    assert!(!log.iter().any(|(_, a)| matches!(a, Action::Resp { .. })));
}

#[test]
fn a_number_given_twice_is_ignored() {
    // The second arrival of number 1 neither takes a second opening of the
    // source (2 per address) nor moves its deadline: connection 2 of the
    // same source enters without evicting it.
    let mut w = world();
    let mut log = Log::new();
    arrive(&mut w, 1, R_IP, 0, &mut log);
    arrive(&mut w, 1, R_IP, 500, &mut log);
    arrive(&mut w, 2, R_IP, 600, &mut log);
    run(&mut w, 601, 2700, &mut log);
    assert_eq!(
        closed_at(&log, 1),
        Some((2000, true)),
        "the first deadline holds"
    );
    assert_eq!(closed_at(&log, 2), Some((2600, true)));
    let closes = log
        .iter()
        .filter(|(_, a)| matches!(a, Action::Close { .. }))
        .count();
    assert_eq!(closes, 2);
    // Nor a slot: 300 more arrivals of number 3 leave 254 of the 256 slots
    // free, and the first connection of number 3 is not closed by a slot
    // that another arrival of it took.
    arrive(&mut w, 3, Ip::V4([192, 168, 1, 99]), 3000, &mut log);
    for t in 3001..3301 {
        arrive(&mut w, 3, Ip::V4([192, 168, 1, 99]), t, &mut log);
    }
    run(&mut w, 3301, 5100, &mut log);
    assert_eq!(closed_at(&log, 3), Some((5000, true)));
}

const COPY_IP: Ip = Ip::V4([192, 168, 1, 50]);

/// One handshake of the copy of the keys of R that takes the chain: a new
/// Hello at `at`, its Init 30 ms later with the psk the copy has (cand of T
/// once there is one), its write `write_ms` long, ending well.
fn copy_round(w: &mut World, log: &mut Log, conn: u64, n: u64, at: u64, write_ms: u64) {
    let rec = w.ingress.record(0).unwrap();
    let psk = if rec.cand == [0; 32] {
        rec.cur
    } else {
        rec.cand
    };
    let _s = open_with_init(w, conn, COPY_IP, n, at, &psk, log);
    let (write, adv) = write_of(log).unwrap();
    assert!(adv, "the copy takes the chain");
    let ended = at + 31 + write_ms;
    run(w, at + 31, ended, log);
    call(
        w,
        ended,
        Some(Event::WriteDone {
            write,
            ok: true,
            started: at + 31,
            ended,
        }),
        log,
    );
    assert!(
        log.iter()
            .any(|(_, a)| matches!(a, Action::Resp { conn: c, .. } if *c == conn))
    );
}

/// R (or another copy) from `peer` with an old counter: its Init at `at` +
/// 30 with cur of T, which the holder of the chain left matching.
fn read_only_round(
    w: &mut World,
    log: &mut Log,
    conn: u64,
    peer: Ip,
    n: u64,
    at: u64,
) -> Initiator {
    let psk = w.ingress.record(0).unwrap().cur;
    open_with_init(w, conn, peer, n, at, &psk, log)
}

fn outcome_of(log: &Log, conn: u64) -> Option<Outcome> {
    log.iter().find_map(|(_, a)| match a {
        Action::Resp {
            conn: c, outcome, ..
        } if *c == conn => Some(*outcome),
        _ => None,
    })
}

fn alarms(log: &Log) -> usize {
    log.iter()
        .filter(|(_, a)| matches!(a, Action::Alarm { .. }))
        .count()
}

#[test]
fn a_copy_that_holds_the_chain_meets_the_alarm_of_t() {
    // The copy pushes the
    // counter and holds the chain with fast handshakes of its own; every
    // Init of the real R meets the chain busy and is answered read-only
    // with outcome 6, which counts on T: the fourth in 60 s is the alarm.
    let mut w = world_at(1000);
    let mut log = Log::new();
    for k in 0..4u64 {
        let base = 10_000 + k * 5000;
        copy_round(&mut w, &mut log, 10 + k, 1001 + k, base, 20);
        let _r = read_only_round(&mut w, &mut log, 20 + k, R_IP, 10 + k, base + 200);
        run(&mut w, base + 231, base + 2400, &mut log);
        assert_eq!(
            outcome_of(&log, 20 + k),
            Some(Outcome::ChainBusy),
            "round {k}"
        );
        assert_eq!(alarms(&log), usize::from(k == 3), "round {k}");
    }
    assert!(w.ingress.record(0).unwrap().blocked);
}

#[test]
fn behind_a_slow_disk_the_read_only_handshakes_do_not_count() {
    // A slow disk: every write of T
    // over 0.15 s; the read-only handshakes behind those holders do not
    // count, and four of them are no alarm (section 16.3).
    let mut w = world_at(1000);
    let mut log = Log::new();
    for k in 0..4u64 {
        let base = 10_000 + k * 5000;
        copy_round(&mut w, &mut log, 10 + k, 1001 + k, base, 200);
        let _r = read_only_round(&mut w, &mut log, 20 + k, R_IP, 10 + k, base + 300);
        run(&mut w, base + 331, base + 2500, &mut log);
        assert_eq!(
            outcome_of(&log, 20 + k),
            Some(Outcome::ChainBusy),
            "round {k}"
        );
    }
    assert_eq!(alarms(&log), 0);
    assert!(!w.ingress.record(0).unwrap().blocked);
}

#[test]
fn a_fourth_wait_after_outcome_6_is_the_alarm() {
    // Behind one slow holder (so no read-only
    // handshake counts), four Inits with the keys of R from four addresses
    // wait for it, go read-only when it ends, and wait for a first record:
    // the fourth wait closes the oldest and is the alarm of T.
    let mut w = world_at(1000);
    let mut log = Log::new();
    let psk = w.ingress.record(0).unwrap().cur;
    let _h = open_with_init(&mut w, 10, COPY_IP, 1001, 10_000, &psk, &mut log);
    let (write, _) = write_of(&log).unwrap();
    let peers = [
        R_IP,
        Ip::V4([192, 168, 1, 61]),
        Ip::V4([192, 168, 1, 62]),
        Ip::V4([192, 168, 1, 63]),
    ];
    for (i, p) in (0u64..).zip(peers) {
        let _s = read_only_round(&mut w, &mut log, 20 + i, p, 10 + i, 10_040 + i * 40);
    }
    assert_eq!(alarms(&log), 0, "they wait for the holder");
    run(&mut w, 10_200, 10_500, &mut log);
    call(
        &mut w,
        10_500,
        Some(Event::WriteDone {
            write,
            ok: true,
            started: 10_031,
            ended: 10_500,
        }),
        &mut log,
    );
    run(&mut w, 10_501, 10_600, &mut log);
    for i in 0..4 {
        assert_eq!(
            outcome_of(&log, 20 + i),
            Some(Outcome::ChainBusy),
            "connection {}",
            20 + i
        );
    }
    assert_eq!(alarms(&log), 1);
    assert!(w.ingress.record(0).unwrap().blocked);
    // The oldest wait was closed at once, the other three still wait.
    let closed: Vec<u64> = (20..24).filter(|&c| closed_at(&log, c).is_some()).collect();
    assert_eq!(closed, [20]);
}

/// A whole handshake on `conn` at `at` with `psk`: the Init, its write,
/// the Resp read by R. Returns what R got.
fn complete(
    w: &mut World,
    conn: u64,
    n: u64,
    at: u64,
    psk: &[u8; 32],
    log: &mut Log,
) -> wfss_core::handshake::Completed {
    let state = open_with_init(w, conn, R_IP, n, at, psk, log);
    let (write, advancing) = write_of(log).unwrap();
    assert!(advancing);
    call(
        w,
        at + 40,
        Some(Event::WriteDone {
            write,
            ok: true,
            started: at + 31,
            ended: at + 40,
        }),
        log,
    );
    let resp = log
        .iter()
        .rev()
        .find_map(|(_, a)| match a {
            Action::Resp { conn: c, bytes, .. } if *c == conn => Some(Resp::parse(bytes).unwrap()),
            _ => None,
        })
        .unwrap();
    state.finish(&w.p.a, 0, &w.r_keys, &resp).unwrap()
}

fn last_write(log: &[(u64, Action)]) -> Option<(u64, ChainRecord)> {
    log.iter().rev().find_map(|(_, a)| match a {
        Action::Write {
            write,
            record,
            advancing: true,
            ..
        } => Some((*write, record.duplicate())),
        _ => None,
    })
}

fn done(w: &mut World, write: u64, ok: bool, at: u64, log: &mut Log) {
    call(
        w,
        at,
        Some(Event::WriteDone {
            write,
            ok,
            started: at - 1,
            ended: at,
        }),
        log,
    );
}

#[test]
fn rule_6_on_t_is_announced_only_after_its_write() {
    // Rule 6 on T (section 11.3): the first valid record of R in a session
    // makes T write confirmation := fingerprint; the Resp of T announces it
    // only after that write succeeded, and a failed write leaves it out of
    // the image and of the state.
    let mut w = world();
    let mut log = Log::new();
    let psk = *w.psk0.expose();
    let s1 = complete(&mut w, 1, 1, 0, &psk, &mut log);
    let fp1 = *s1.keys.fingerprint();
    assert_eq!(s1.payload.confirmation, [0; 16]);
    // The session of conn 1 confirms; the write is asked, the state waits.
    let before = log.len();
    call(
        &mut w,
        100,
        Some(Event::Confirmed {
            chain: 0,
            fingerprint: fp1,
        }),
        &mut log,
    );
    let (cw, img) = last_write(&log[before..]).unwrap();
    assert_eq!(img.confirmation, fp1);
    assert_eq!(
        img.cand,
        *s1.keys.psk_next(),
        "the rest of the record as it is"
    );
    assert_eq!(w.ingress.record(0).unwrap().confirmation, [0; 16]);
    // A handshake that answers before the write ends announces zero.
    let mark = log.len();
    let s2 = complete(&mut w, 2, 2, 3000, s1.keys.psk_next(), &mut log);
    assert_eq!(s2.payload.confirmation, [0; 16]);
    // Its restricting change (the maximum of its Hello) and its write carry
    // the confirmation being written.
    let images: Vec<ChainRecord> = log[mark..]
        .iter()
        .filter_map(|(_, a)| match a {
            Action::Dirty { record, .. } | Action::Write { record, .. } => Some(record.duplicate()),
            _ => None,
        })
        .collect();
    assert!(images.len() >= 2);
    assert!(images.iter().all(|r| r.confirmation == fp1));
    // Its record carries the confirmation being written.
    assert_eq!(w.ingress.record(0).unwrap().confirmation, fp1);
    done(&mut w, cw, true, 3100, &mut log);
    assert_eq!(w.ingress.record(0).unwrap().confirmation, fp1);
    // The next Resp announces it.
    let s3 = complete(&mut w, 3, 3, 6000, s2.keys.psk_next(), &mut log);
    assert_eq!(s3.payload.confirmation, fp1);
    // A confirmation whose write fails: out of the image and of the state.
    let fp3 = *s3.keys.fingerprint();
    let before = log.len();
    call(
        &mut w,
        6100,
        Some(Event::Confirmed {
            chain: 0,
            fingerprint: fp3,
        }),
        &mut log,
    );
    let (cw, img) = last_write(&log[before..]).unwrap();
    assert_eq!(img.confirmation, fp3);
    let before = log.len();
    done(&mut w, cw, false, 6110, &mut log);
    let dirty = log[before..]
        .iter()
        .find_map(|(_, a)| match a {
            Action::Dirty { record, .. } => Some(record.duplicate()),
            _ => None,
        })
        .unwrap();
    assert_eq!(dirty.confirmation, fp1);
    assert_eq!(w.ingress.record(0).unwrap().confirmation, fp1);
    let s4 = complete(&mut w, 4, 4, 9000, s3.keys.psk_next(), &mut log);
    assert_eq!(s4.payload.confirmation, fp1);
    // The same fingerprint again: nothing to write.
    let before = log.len();
    call(
        &mut w,
        9100,
        Some(Event::Confirmed {
            chain: 0,
            fingerprint: fp1,
        }),
        &mut log,
    );
    assert!(last_write(&log[before..]).is_none());
}

#[test]
fn a_confirmation_waits_for_the_advancing_write_of_its_chain() {
    let mut w = world();
    let mut log = Log::new();
    let psk = *w.psk0.expose();
    let s1 = complete(&mut w, 1, 1, 0, &psk, &mut log);
    let fp1 = *s1.keys.fingerprint();
    // A second handshake reaches its write; then the first session confirms.
    let st2 = open_with_init(&mut w, 2, R_IP, 2, 3000, s1.keys.psk_next(), &mut log);
    let (hw, himg) = last_write(&log).unwrap();
    assert_eq!(himg.confirmation, [0; 16]);
    let before = log.len();
    call(
        &mut w,
        3040,
        Some(Event::Confirmed {
            chain: 0,
            fingerprint: fp1,
        }),
        &mut log,
    );
    assert!(last_write(&log[before..]).is_none(), "it waits");
    // The handshake write ends: the confirmation is written on its record.
    let before = log.len();
    done(&mut w, hw, true, 3060, &mut log);
    let (cw, img) = last_write(&log[before..]).unwrap();
    assert_eq!(img.confirmation, fp1);
    assert_eq!(
        img.cand, himg.cand,
        "on top of the record of the second handshake"
    );
    let resp = log
        .iter()
        .rev()
        .find_map(|(_, a)| match a {
            Action::Resp { conn: 2, bytes, .. } => Some(Resp::parse(bytes).unwrap()),
            _ => None,
        })
        .unwrap();
    let s2 = st2.finish(&w.p.a, 0, &w.r_keys, &resp).unwrap();
    assert_eq!(s2.payload.confirmation, [0; 16]);
    done(&mut w, cw, true, 3080, &mut log);
    let rec = w.ingress.record(0).unwrap();
    assert_eq!(rec.confirmation, fp1);
    assert_eq!(rec.cand, *s2.keys.psk_next());
}

#[test]
fn bye_6_in_a_session_is_the_alarm_of_t() {
    let mut w = world();
    let mut log = Log::new();
    let psk = *w.psk0.expose();
    let _s1 = complete(&mut w, 1, 1, 0, &psk, &mut log);
    assert_eq!(alarms(&log), 0);
    call(&mut w, 100, Some(Event::Bye6 { chain: 0 }), &mut log);
    assert_eq!(alarms(&log), 1);
    assert!(w.ingress.record(0).unwrap().blocked);
    let dirty = last_dirty(&log).unwrap();
    assert!(dirty.blocked);
}

#[test]
fn a_late_confirmation_never_replaces_a_more_recent_one() {
    // Section 11.3: sessions 1 and 2 recorded in this order; the first
    // record of session 2 arrives first, that of session 1 after it (its
    // side wrote slowly): the confirmation stays on session 2.
    let mut w = world();
    let mut log = Log::new();
    let psk = *w.psk0.expose();
    let s1 = complete(&mut w, 1, 1, 0, &psk, &mut log);
    let s2 = complete(&mut w, 2, 2, 3000, s1.keys.psk_next(), &mut log);
    let (fp1, fp2) = (*s1.keys.fingerprint(), *s2.keys.fingerprint());
    let before = log.len();
    call(
        &mut w,
        3100,
        Some(Event::Confirmed {
            chain: 0,
            fingerprint: fp2,
        }),
        &mut log,
    );
    let (cw, _) = last_write(&log[before..]).unwrap();
    // Session 1 confirms while the write of session 2 is in flight: no
    // write, and after it, none either.
    let before = log.len();
    call(
        &mut w,
        3110,
        Some(Event::Confirmed {
            chain: 0,
            fingerprint: fp1,
        }),
        &mut log,
    );
    assert!(last_write(&log[before..]).is_none());
    done(&mut w, cw, true, 3120, &mut log);
    let before = log.len();
    call(
        &mut w,
        3130,
        Some(Event::Confirmed {
            chain: 0,
            fingerprint: fp1,
        }),
        &mut log,
    );
    assert!(last_write(&log[before..]).is_none());
    assert_eq!(w.ingress.record(0).unwrap().confirmation, fp2);
    // A fingerprint that T never recorded: nothing either.
    let before = log.len();
    call(
        &mut w,
        3140,
        Some(Event::Confirmed {
            chain: 0,
            fingerprint: [0x5C; 16],
        }),
        &mut log,
    );
    assert!(last_write(&log[before..]).is_none());
    let s3 = complete(&mut w, 3, 3, 6000, s2.keys.psk_next(), &mut log);
    assert_eq!(s3.payload.confirmation, fp2);
}
