// The hint index of T (section 13.3) against a reference model: random moves
// of the maxima of many chains (steps of one, jumps inside and beyond the
// window), clears, with real HMAC-like hints and with hints whose first 8
// bytes collide on purpose, so that probing and backward-shift deletion are
// exercised. After every operation every hint of every window is found with
// its chain and counter, and nothing else is.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    missing_docs,
    reason = "test code"
)]

mod common;

use std::collections::BTreeMap;

use common::TestRng;
use wfss_core::hints::{Found, HintIndex};
use wfss_core::rng::below;

fn real_hint(chain: usize, n: u64) -> [u8; 16] {
    let mut m = [0u8; 16];
    m[..8].copy_from_slice(&n.to_be_bytes());
    m[8] = u8::try_from(chain).unwrap();
    let mut d = [0u8; 32];
    wfas3_sys::tp::sha256(&m, &mut d).unwrap();
    d[..16].try_into().unwrap()
}

fn colliding_hint(chain: usize, n: u64) -> [u8; 16] {
    // The first 8 bytes take 61 values: long clusters in the table.
    let mut h = [0u8; 16];
    h[..8].copy_from_slice(&(n % 61).to_be_bytes());
    h[8..15].copy_from_slice(&n.to_be_bytes()[1..]);
    h[15] = u8::try_from(chain).unwrap();
    h
}

fn check(idx: &HintIndex, model: &BTreeMap<usize, (u64, u64)>, hint: fn(usize, u64) -> [u8; 16]) {
    let mut total = 0usize;
    for (&chain, &(low, high)) in model {
        assert_eq!(idx.window(chain), Some((low, high)));
        for n in low..=high {
            assert_eq!(
                idx.lookup(&hint(chain, n)),
                Some(Found { chain, n }),
                "chain {chain} n {n}"
            );
        }
        total += usize::try_from(high - low + 1).unwrap();
        if low > 1 {
            assert_eq!(idx.lookup(&hint(chain, low - 1)), None);
        }
        assert_eq!(idx.lookup(&hint(chain, high + 1)), None);
    }
    assert_eq!(idx.len(), total);
}

fn exercise(hint: fn(usize, u64) -> [u8; 16], label: &[u8], chains: usize, ops: usize) {
    let mut rng = TestRng::new(label);
    let mut idx = HintIndex::new(chains).unwrap();
    let mut maxima = vec![0u64; chains];
    let mut model: BTreeMap<usize, (u64, u64)> = BTreeMap::new();
    for _ in 0..ops {
        let chain =
            usize::try_from(below(&mut rng, u64::try_from(chains).unwrap()).unwrap()).unwrap();
        match below(&mut rng, 10).unwrap() {
            0 => {
                idx.clear(chain);
                model.remove(&chain);
            }
            op => {
                let step = match op {
                    1..=5 => below(&mut rng, 3).unwrap(),
                    6 | 7 => below(&mut rng, 300).unwrap(),
                    _ => below(&mut rng, 5000).unwrap(),
                };
                let m = maxima[chain] + step;
                if model.contains_key(&chain) && m < maxima[chain] {
                    continue;
                }
                let before = idx.window(chain);
                let computed = idx.set_max(chain, m, |n| Ok(hint(chain, n))).unwrap();
                maxima[chain] = m;
                let low = m.saturating_sub(63).max(1);
                let high = m + 256;
                // Only the counters that entered the window were computed.
                let expect = match before {
                    Some((_, h0)) if low <= h0 => high - h0,
                    _ => high - low + 1,
                };
                assert_eq!(u64::from(computed), expect);
                model.insert(chain, (low, high));
            }
        }
        check(&idx, &model, hint);
    }
    // A maximum that goes back is refused.
    let c = *model.keys().next().unwrap();
    assert!(idx.set_max(c, 0, |n| Ok(hint(c, n))).is_err());
}

#[test]
fn index_with_real_hints() {
    exercise(real_hint, b"hints real", 8, 500);
}

#[test]
fn index_with_colliding_hints() {
    exercise(colliding_hint, b"hints colliding", 3, 250);
}

#[test]
fn full_size_index() {
    // 64 chains, every window full: 20,480 hints, each found.
    let mut idx = HintIndex::new(64).unwrap();
    for chain in 0..64 {
        idx.set_max(chain, 1000, |n| Ok(real_hint(chain, n)))
            .unwrap();
    }
    assert_eq!(idx.len(), 64 * 320);
    for chain in 0..64 {
        for n in 937..=1256 {
            assert_eq!(idx.lookup(&real_hint(chain, n)), Some(Found { chain, n }));
        }
    }
    assert!(HintIndex::new(0).is_err());
    assert!(HintIndex::new(257).is_err());
}
