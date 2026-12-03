// Shared test helpers: a deterministic random source (for the vectors; never
// in the library) and two devices of WFAS v3 sharing one pair, built as the
// boundary tests of wfas3-sys build it.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::format_collect,
    unreachable_pub,
    reason = "test code"
)]

use wfas3_sys::consts::{DEVICE_RECORD_LEN, PAIR_RECORD_LEN, SEED_LEN};
use wfas3_sys::{Device, tp};
use wfss_core::Error;
use wfss_core::rng::Rng;

/// SHA-256(seed || u64 counter) blocks: deterministic, for tests only.
pub struct TestRng {
    seed: [u8; 32],
    counter: u64,
    buf: [u8; 32],
    used: usize,
}

impl TestRng {
    pub fn new(label: &[u8]) -> Self {
        let mut seed = [0u8; 32];
        tp::sha256(label, &mut seed).unwrap();
        Self {
            seed,
            counter: 0,
            buf: [0; 32],
            used: 32,
        }
    }
}

impl Rng for TestRng {
    fn fill(&mut self, out: &mut [u8]) -> Result<(), Error> {
        for b in out {
            if self.used == 32 {
                let mut m = [0u8; 40];
                m[..32].copy_from_slice(&self.seed);
                m[32..].copy_from_slice(&self.counter.to_be_bytes());
                tp::sha256(&m, &mut self.buf).unwrap();
                self.counter += 1;
                self.used = 0;
            }
            *b = self.buf[self.used];
            self.used += 1;
        }
        Ok(())
    }
}

/// A source that always fails (section 3.4: the operation fails closed).
pub struct FailingRng;

impl Rng for FailingRng {
    fn fill(&mut self, _out: &mut [u8]) -> Result<(), Error> {
        Err(Error::Random)
    }
}

fn make_record(
    own_priv: &[u8; 32],
    peer_pub: &[u8; 32],
    k_fix: &[u8; 32],
    peer_entry: &[u8],
    own_entry: &[u8],
) -> [u8; PAIR_RECORD_LEN] {
    // The layout of the WFAS v3 pair record used by the boundary tests of
    // wfas3-sys: tests only, WFSS never reads these records.
    let mut r = [0u8; PAIR_RECORD_LEN];
    r[0] = 1;
    r[2] = 1;
    r[4..36].copy_from_slice(own_priv);
    r[36..68].copy_from_slice(peer_pub);
    r[68..100].copy_from_slice(k_fix);
    r[100..132].copy_from_slice(&[0x44u8; 32]);
    r[196..228].copy_from_slice(&peer_entry[..32]);
    r[228..260].copy_from_slice(&own_entry[..32]);
    r[284..300].copy_from_slice(&[0x55u8; 16]);
    r[308..324].copy_from_slice(&[0x55u8; 16]);
    r
}

/// Device A (here always R) and device B (here always T), pair slot 0 on
/// both.
pub struct Pair {
    pub a: Device,
    pub b: Device,
    pub pub_a: [u8; 32],
    pub pub_b: [u8; 32],
    /// The device records the library gave at init (the vectors read the
    /// entry keys from them).
    pub rec_a: [u8; DEVICE_RECORD_LEN],
    pub rec_b: [u8; DEVICE_RECORD_LEN],
}

pub fn paired() -> Pair {
    wfas3_sys::selftest().unwrap();
    let mut a = Device::new().unwrap();
    let mut b = Device::new().unwrap();
    let mut rec_a = [0u8; DEVICE_RECORD_LEN];
    let mut rec_b = [0u8; DEVICE_RECORD_LEN];
    a.init(&[1u8; SEED_LEN], &mut rec_a, false, 1_000_000)
        .unwrap();
    b.init(&[2u8; SEED_LEN], &mut rec_b, false, 1_000_000)
        .unwrap();
    let priv_a = [0x11u8; 32];
    let priv_b = [0x22u8; 32];
    let mut pub_a = [0u8; 32];
    let mut pub_b = [0u8; 32];
    tp::x25519_public(&priv_a, &mut pub_a);
    tp::x25519_public(&priv_b, &mut pub_b);
    let k_fix = [0x33u8; 32];
    a.pair_import(0, &make_record(&priv_a, &pub_b, &k_fix, &rec_b, &rec_a))
        .unwrap();
    b.pair_import(0, &make_record(&priv_b, &pub_a, &k_fix, &rec_a, &rec_b))
        .unwrap();
    Pair {
        a,
        b,
        pub_a,
        pub_b,
        rec_a,
        rec_b,
    }
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
