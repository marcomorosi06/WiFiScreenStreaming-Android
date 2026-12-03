// One chain at the ingress of T (crate::gate), on the rules of sections 13.4
// to 13.6 and 16 of the specification: races of copies and originals, an
// interrupted attempt and a recorded Hello.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::many_single_char_names,
    missing_docs,
    reason = "test code"
)]

use wfss_core::addr::Ip;
use wfss_core::counter::Kind;
use wfss_core::gate::{ChainGate, HelloVerdict, InitVerdict};

const R: Ip = Ip::V4([192, 168, 1, 10]);
const A: Ip = Ip::V4([192, 168, 1, 66]);
const B: Ip = Ip::V4([192, 168, 1, 67]);
const R_CONN: u64 = 1;
const A_CONN: u64 = 2;

#[test]
fn the_original_beaten_in_the_race_gets_its_challenge() {
    // A copy heard in the air arrives
    // first from another source: it is the new Hello; the original of R is
    // its first twin and gets a Challenge, not evictable like the new one.
    let mut g = ChainGate::new(10, false);
    let (v, e) = g.hello(A_CONN, A, 11, 1000);
    assert_eq!(
        (v, e.kind, e.burned),
        (
            HelloVerdict::Challenge { nonevictable: true },
            Kind::New,
            true
        )
    );
    let (v, e) = g.hello(R_CONN, R, 11, 1003);
    assert_eq!(
        (v, e.kind),
        (HelloVerdict::Challenge { nonevictable: true }, Kind::Twin)
    );
    // A third copy from the same source as the first twin: closed (one twin
    // per source); from another source: a twin, evictable.
    assert_eq!(g.hello(3, R, 11, 1004).0, HelloVerdict::Close);
    assert_eq!(
        g.hello(4, B, 11, 1005).0,
        HelloVerdict::Challenge {
            nonevictable: false
        }
    );
}

#[test]
fn a_copy_that_closes_at_its_challenge_does_not_make_r_read_only() {
    // The copy closes after its Challenge: an opening
    // pause starts, which does not make the chain busy at R's Init.
    let mut g = ChainGate::new(10, false);
    for (round, n) in [(0u64, 11u64), (1, 12)] {
        let t = 1000 + round * 10_000;
        assert!(matches!(
            g.hello(A_CONN, A, n, t).0,
            HelloVerdict::Challenge { .. }
        ));
        assert!(matches!(
            g.hello(R_CONN, R, n, t + 2).0,
            HelloVerdict::Challenge { .. }
        ));
        g.ended_before_tag(A_CONN, true, t + 20);
        assert_eq!(g.init_tag(R_CONN, R, t + 40), InitVerdict::Take);
        g.finished(R_CONN, t + 100, false);
    }
    assert!(!g.blocked());
}

#[test]
fn r_waits_past_the_busy_chain() {
    // R's Init took the chain; R saw nothing (its connection was reset); T
    // finished at 1100. R sends its next Hello not before 5 s from the
    // Challenge it received (section 17.4): the chain is free again.
    let mut g = ChainGate::new(10, false);
    assert!(matches!(
        g.hello(R_CONN, R, 11, 1000).0,
        HelloVerdict::Challenge { nonevictable: true }
    ));
    assert_eq!(g.init_tag(R_CONN, R, 1050), InitVerdict::Take);
    g.finished(R_CONN, 1100, false);
    let challenge_at = 1010;
    let next_hello = challenge_at + 5000;
    assert!(matches!(
        g.hello(5, R, 12, next_hello).0,
        HelloVerdict::Challenge { nonevictable: true }
    ));
    assert_eq!(g.init_tag(5, R, next_hello + 40), InitVerdict::Take);
    // Within the 2 s after the finish it would have been read-only.
    let mut h = ChainGate::new(10, false);
    h.hello(R_CONN, R, 11, 1000);
    h.init_tag(R_CONN, R, 1050);
    h.finished(R_CONN, 1100, false);
    h.hello(6, R, 12, 1500);
    assert_eq!(h.init_tag(6, R, 1550), InitVerdict::ReadOnly);
}

#[test]
fn a_recorded_hello_gets_nothing_later() {
    // A Hello repeated after the 10 minutes of the cache. The twin window has
    // closed: the same counter is recent and is closed; an old one gets
    // only an evictable Challenge of the lane, once per 2 s per source.
    let mut g = ChainGate::new(100, false);
    g.hello(R_CONN, R, 101, 1000);
    g.init_tag(R_CONN, R, 1050);
    g.finished(R_CONN, 1200, false);
    assert_eq!(g.hello(7, A, 101, 4000).0, HelloVerdict::Close);
    assert_eq!(
        g.hello(8, A, 30, 600_000).0,
        HelloVerdict::Challenge {
            nonevictable: false
        }
    );
    assert_eq!(g.hello(9, A, 30, 601_000).0, HelloVerdict::Close);
    assert_eq!(
        g.hello(10, B, 30, 601_000).0,
        HelloVerdict::Challenge {
            nonevictable: false
        }
    );
    assert_eq!(
        g.hello(11, A, 30, 602_000).0,
        HelloVerdict::Challenge {
            nonevictable: false
        }
    );
}

#[test]
fn busy_chain_pause_beyond_read_only_and_waits() {
    let mut g = ChainGate::new(10, false);
    // A holder past its tag: a new Hello gets its Challenge, evictable; its
    // Init waits for the holder.
    g.hello(R_CONN, R, 11, 1000);
    assert_eq!(g.init_tag(R_CONN, R, 1050), InitVerdict::Take);
    assert_eq!(
        g.hello(20, A, 12, 1100).0,
        HelloVerdict::Challenge {
            nonevictable: false
        }
    );
    assert_eq!(g.init_tag(20, A, 1150), InitVerdict::WaitHolder);
    // One read-only per chain and per source every 2 s.
    assert_eq!(g.init_tag(21, A, 1160), InitVerdict::Close);
    g.finished(R_CONN, 1300, true);
    assert!(g.holder_was_slow());
    assert_eq!(g.init_tag(22, B, 1400), InitVerdict::ReadOnly);
    assert_eq!(g.init_tag(23, A, 3200), InitVerdict::ReadOnly);
    assert!(g.free(3300));
    // A second new Hello while the first may still take the chain is
    // evictable.
    let mut h = ChainGate::new(10, false);
    assert_eq!(
        h.hello(30, R, 11, 1000).0,
        HelloVerdict::Challenge { nonevictable: true }
    );
    assert_eq!(
        h.hello(31, A, 12, 1001).0,
        HelloVerdict::Challenge {
            nonevictable: false
        }
    );
    // In an opening pause a new Hello is evictable.
    let mut p = ChainGate::new(10, false);
    p.hello(40, A, 11, 1000);
    p.ended_before_tag(40, true, 1100);
    assert_eq!(
        p.hello(41, R, 12, 1200).0,
        HelloVerdict::Challenge {
            nonevictable: false
        }
    );
    assert_eq!(
        p.init_tag(41, R, 1250),
        InitVerdict::Take,
        "a pause does not make the chain busy"
    );
    // Beyond the threshold: blocked with the alarm, through the lane.
    let mut b = ChainGate::new(10, false);
    let (v, e) = b.hello(50, R, 10 + (1 << 24) + 1, 1000);
    assert_eq!(
        (v, e.kind, e.alarm),
        (
            HelloVerdict::Challenge {
                nonevictable: false
            },
            Kind::Beyond,
            true
        )
    );
    assert!(b.blocked());
    assert_eq!(b.init_tag(50, R, 1050), InitVerdict::Blocked);
    // On a blocked chain any n goes through the lane.
    assert_eq!(
        b.hello(51, A, 11, 1100).0,
        HelloVerdict::Challenge {
            nonevictable: false
        }
    );
    // A fourth connection waiting for a BYE 6 closes the oldest and blocks.
    let mut w = ChainGate::new(10, false);
    assert_eq!(w.six_wait(60), None);
    assert_eq!(w.six_wait(61), None);
    w.six_done(60);
    assert_eq!(w.six_wait(62), None);
    assert_eq!(w.six_wait(63), None);
    assert!(!w.blocked());
    assert_eq!(w.six_wait(64), Some(61));
    assert!(w.blocked());
}
