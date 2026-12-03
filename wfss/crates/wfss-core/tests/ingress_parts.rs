// The parts of the ingress of T: openings and eviction (section 12.3), slots
// (12.4) and the caps with their fair queues (15.1). The cap tests
// check the property that the share is for: a
// source that asks once is served within 1 s while the sources are fewer
// than the cap, whatever the others ask; the two classes of the mac1 cap
// each get at least half; a request older than 1 s is dropped.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    missing_docs,
    reason = "test code"
)]

use wfss_core::addr::Ip;
use wfss_core::caps::{FairCap, Next};
use wfss_core::openings::{Entered, Openings, Slots};

fn v4(d: u8) -> Ip {
    Ip::V4([192, 168, 1, d])
}

fn v6(prefix: u8, host: u8) -> Ip {
    let mut a = [0u8; 16];
    a[0] = 0xFD;
    a[7] = prefix;
    a[15] = host;
    Ip::V6(a)
}

#[test]
fn openings_per_source_prefix_and_total() {
    let mut o = Openings::default();
    // Two per source; the third evicts the oldest incomplete Hello of that
    // source.
    assert_eq!(o.enter(1, v4(1), 1, false, true), Entered::Yes);
    assert_eq!(o.enter(2, v4(1), 2, false, true), Entered::Yes);
    assert_eq!(o.enter(3, v4(1), 3, false, true), Entered::Evicted(1));
    // With a Challenge and not evictable, nobody can be evicted: the new one
    // does not enter.
    let mut o = Openings::default();
    assert_eq!(o.enter(1, v4(1), 1, true, false), Entered::Yes);
    assert_eq!(o.enter(2, v4(1), 2, true, false), Entered::Yes);
    assert_eq!(o.enter(3, v4(1), 3, false, true), Entered::Full);
    // An evictable one with a Challenge goes after the incomplete ones.
    let mut o = Openings::default();
    assert_eq!(o.enter(1, v4(1), 1, true, true), Entered::Yes);
    assert_eq!(o.enter(2, v4(1), 2, false, true), Entered::Yes);
    assert_eq!(o.enter(3, v4(1), 3, false, true), Entered::Evicted(2));
    assert_eq!(o.enter(4, v4(1), 4, false, true), Entered::Evicted(3));
    // Eight per /64: the ninth source of the prefix evicts inside it.
    let mut o = Openings::default();
    for h in 0..8u8 {
        assert_eq!(
            o.enter(u64::from(h), v6(1, h), u64::from(h), false, true),
            Entered::Yes
        );
    }
    for h in 0..4u8 {
        assert_eq!(
            o.enter(
                100 + u64::from(h),
                v6(2, h),
                100 + u64::from(h),
                false,
                true
            ),
            Entered::Yes
        );
    }
    assert_eq!(o.enter(50, v6(1, 50), 50, false, true), Entered::Evicted(0));
    // Sixteen in all: a seventeenth evicts the oldest anywhere.
    for d in 0..4u8 {
        assert_eq!(
            o.enter(200 + u64::from(d), v4(d), 200 + u64::from(d), false, true),
            Entered::Yes
        );
    }
    assert_eq!(o.len(), 16);
    assert_eq!(o.enter(300, v4(9), 300, false, true), Entered::Evicted(1));
    // Leave and update in place.
    assert!(o.leave(300));
    assert!(!o.contains(300));
    assert_eq!(o.enter(2, v6(1, 2), 2, true, false), Entered::Yes);
    o.set_evictable(2, true);
    assert_eq!(o.len(), 15);
}

#[test]
fn slots_free_the_first_arrived() {
    let mut s = Slots::new(3);
    assert_eq!(s.arrive(1, 10), None);
    assert_eq!(s.arrive(2, 20), None);
    assert_eq!(s.arrive(3, 30), None);
    assert_eq!(s.arrive(4, 40), Some(10));
    s.release(2);
    assert_eq!(s.arrive(5, 50), None);
    assert_eq!(s.arrive(6, 60), Some(30));
    assert_eq!(s.len(), 3);
}

/// Drive a cap for `ms` milliseconds; `feed(now, cap)` queues the requests
/// of that millisecond; returns the instant each request was served or
/// expired.
fn drive(
    cap: &mut FairCap<u32>,
    ms: u64,
    mut feed: impl FnMut(u64, &mut FairCap<u32>),
) -> (
    std::collections::BTreeMap<u64, u64>,
    std::collections::BTreeMap<u64, u64>,
) {
    let mut served = std::collections::BTreeMap::new();
    let mut expired = std::collections::BTreeMap::new();
    for now in 0..ms {
        feed(now, cap);
        loop {
            match cap.next(now) {
                Next::Serve(r) => {
                    served.insert(r, now);
                }
                Next::Expired(r) => {
                    expired.insert(r, now);
                }
                Next::Wait(_) => break,
            }
        }
    }
    (served, expired)
}

#[test]
fn an_honest_source_is_served_within_a_second_under_a_flood() {
    // 1000 units per second; 900 flooding sources ask one request every
    // millisecond each; the honest source asks once at 500 ms.
    let mut cap = FairCap::new(1000, 5000, false, 0).unwrap();
    let honest = u64::MAX;
    let mut next_req = 0u64;
    let (served, expired) = drive(&mut cap, 2000, |now, cap| {
        for s in 0..900u32 {
            next_req += 1;
            let _ = cap.push(0, s, next_req, 1, now).unwrap();
        }
        if now == 500 {
            // The queues are full: the request dropped is one of the flood.
            assert_ne!(cap.push(0, 999_999, honest, 1, now).unwrap(), Some(honest));
        }
    });
    let at = *served.get(&honest).expect("the honest request is served");
    assert!(at < 1500, "served at {at}");
    assert!(!expired.contains_key(&honest));
    // The rate holds: about 1000 per second, plus the burst.
    assert!(served.len() <= 2000 + 10 + 1, "{}", served.len());
}

#[test]
fn the_two_classes_share_and_lend() {
    // Both classes flooded: each gets about half.
    let mut cap = FairCap::new(1000, 4000, true, 0).unwrap();
    let mut n = 0u64;
    let mut class_of = std::collections::BTreeMap::new();
    let (served, _) = drive(&mut cap, 1000, |now, cap| {
        for class in 0..2usize {
            for s in 0..5u32 {
                n += 1;
                class_of.insert(n, class);
                let _ = cap.push(class, s, n, 1, now).unwrap();
            }
        }
    });
    let c0 = served.keys().filter(|r| class_of[r] == 0).count();
    let c1 = served.len() - c0;
    assert!(c0.abs_diff(c1) <= 2, "{c0} {c1}");
    // Class 1 idle: class 0 gets everything.
    let mut cap = FairCap::new(1000, 4000, true, 0).unwrap();
    let mut m = 0u64;
    let (served, _) = drive(&mut cap, 1000, |now, cap| {
        for s in 0..5u32 {
            m += 1;
            let _ = cap.push(0, s, m, 1, now).unwrap();
        }
    });
    assert!(served.len() >= 990, "{}", served.len());
}

#[test]
fn requests_expire_after_a_second_and_costs_count() {
    let mut cap = FairCap::new(10, 100, false, 0).unwrap();
    for r in 0..50u64 {
        assert_eq!(cap.push(0, 1, r, 1, 0).unwrap(), None);
    }
    let (served, expired) = drive(&mut cap, 1100, |_, _| {});
    assert!(served.len() <= 10 + 1 + 1, "{}", served.len());
    assert_eq!(served.len() + expired.len(), 50);
    assert!(expired.values().all(|&t| t >= 1000));
    // A request of cost 5 starts with one unit and leaves a debt of 4: the
    // next request waits for it (the rate holds on average).
    let mut cap = FairCap::new(10, 100, false, 0).unwrap();
    cap.push(0, 1, 1, 5, 0).unwrap();
    let (served, _) = drive(&mut cap, 1000, |now, cap| {
        if now == 1 {
            cap.push(0, 2, 2, 1, now).unwrap();
        }
    });
    assert_eq!(served[&1], 0);
    assert!(served[&2] >= 400, "{}", served[&2]);
    // Full queues drop the most unfair request: that of the key that asked
    // most.
    let mut cap = FairCap::new(1, 3, false, 0).unwrap();
    assert_eq!(cap.push(0, 1, 1, 1, 0).unwrap(), None);
    assert_eq!(cap.push(0, 1, 2, 1, 0).unwrap(), None);
    assert_eq!(cap.push(0, 1, 3, 1, 0).unwrap(), None);
    assert_eq!(cap.push(0, 2, 4, 1, 0).unwrap(), Some(3));
    assert!(FairCap::<u32>::new(0, 1, false, 0).is_err());
    assert!(cap.push(1, 1, 9, 1, 0).is_err());
}
