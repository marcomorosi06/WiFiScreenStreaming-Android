// Tests of the media datagrams under their keys (sections 23.3, 23.5, 23.6,
// 27.5 and 27.6 of the specification): the nonce and the
// associated data against the primitive itself; the order of the checks
// (fixed bytes, index, window, tag) and that the counter is marked only
// after the tag; the tags of the slots of the group, the random bytes of
// the free slots, and that a member of the group, who has its key, cannot
// forge a datagram for another member; the limit of 2^60.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    missing_docs,
    reason = "test code"
)]

mod common;

use common::TestRng;
use wfss_core::Error;
use wfss_core::datagram::{Drop, GroupRx, GroupTx, UnicastRx, UnicastTx};
use wfss_wire::media::{GroupAddr, GroupFrame, UnicastHeader};

const KEY: [u8; 32] = [0x6B; 32];

#[test]
fn unicast_nonce_and_associated_data() {
    let mut tx = UnicastTx::new(&KEY, 0x0A0B_0C0D);
    let pt = [0x42u8; 224];
    let mut first = [0u8; 256];
    tx.seal(&pt, &mut first).unwrap();
    let mut dg = [0u8; 256];
    assert_eq!(tx.seal(&pt, &mut dg).unwrap(), 1);
    let h = UnicastHeader::parse(&dg).unwrap();
    assert_eq!((h.index, h.counter), (0x0A0B_0C0D, 1));
    // ChaCha20-Poly1305, nonce 00000000 || u64 1, AD = the 16 bytes.
    let mut nonce = [0u8; 12];
    nonce[11] = 1;
    let mut ct = [0u8; 224];
    let mut tag = [0u8; 16];
    wfas3_sys::tp::aead_seal(&KEY, &nonce, &dg[..16], &pt, &mut ct, &mut tag).unwrap();
    assert_eq!(dg[16..240], ct);
    assert_eq!(dg[240..], tag);
    // The receiver, in any order within the window.
    let mut rx = UnicastRx::new(&KEY, 0x0A0B_0C0D);
    let mut out = [0u8; 224];
    assert_eq!(rx.open(&dg, &mut out), Ok(1));
    assert_eq!(out, pt);
    assert_eq!(rx.open(&first, &mut out), Ok(0));
    assert_eq!(rx.open(&dg, &mut out), Err(Drop::Replay));
}

#[test]
fn the_order_of_the_checks() {
    let mut tx = UnicastTx::new(&KEY, 5);
    let mut rx = UnicastRx::new(&KEY, 5);
    let mut out = [0u8; 224];
    let mut dg = [0u8; 256];
    tx.seal(&[0; 224], &mut dg).unwrap();
    // The fixed bytes.
    let mut x = dg;
    x[0] = 0xA4;
    assert_eq!(rx.open(&x, &mut out), Err(Drop::Header));
    // Another index.
    let mut x = dg;
    x[7] = 6;
    assert_eq!(rx.open(&x, &mut out), Err(Drop::Unknown));
    // A changed counter: the tag fails, and the counter is not marked.
    let mut x = dg;
    x[15] = 9;
    assert_eq!(rx.open(&x, &mut out), Err(Drop::Tag));
    assert_eq!(out, [0; 224], "the plaintext stays zero");
    // A changed byte of the ciphertext or of the tag.
    for at in [16usize, 100, 239, 240, 255] {
        let mut x = dg;
        x[at] ^= 1;
        assert_eq!(rx.open(&x, &mut out), Err(Drop::Tag), "{at}");
    }
    // The failures did not mark counter 0 nor 9.
    assert_eq!(rx.open(&dg, &mut out), Ok(0));
    let mut d9 = [0u8; 256];
    for _ in 0..9 {
        tx.seal(&[0; 224], &mut d9).unwrap();
    }
    tx.seal(&[0; 224], &mut d9).unwrap();
    assert_eq!(UnicastHeader::parse(&d9).unwrap().counter, 10);
    assert_eq!(rx.open(&d9, &mut out), Ok(10));
    // Far behind the window: dropped before the tag.
    let mut far = UnicastTx::new(&KEY, 5);
    let mut old = [0u8; 256];
    far.seal(&[0; 224], &mut old).unwrap();
    for _ in 0..5000 {
        tx.seal(&[0; 224], &mut dg).unwrap();
    }
    assert_eq!(rx.open(&dg, &mut out), Ok(5010));
    assert_eq!(rx.open(&old, &mut out), Err(Drop::Replay));
    // A wrong key.
    let mut other = UnicastRx::new(&[1; 32], 5);
    assert_eq!(other.open(&dg, &mut out), Err(Drop::Tag));
}

fn frame<'a>(
    group: u32,
    epoch: u32,
    key: &'a [u8; 32],
    tag_key: &'a [u8; 32],
    slot: u8,
) -> GroupFrame<'a> {
    GroupFrame {
        group,
        epoch,
        next: 0,
        key,
        tag_key,
        slot,
        addr: GroupAddr::V4([239, 255, 0, 1]),
        dg: 1200,
    }
}

#[test]
fn the_group_and_its_slots() {
    let gk = [0x77u8; 32];
    let tags: Vec<[u8; 32]> = (0..3u8).map(|i| [0x10 + i; 32]).collect();
    let mut tx = GroupTx::new(9, 4, &gk, 0);
    for (slot, k) in [(2u8, &tags[0]), (5, &tags[1]), (15, &tags[2])] {
        tx.set_slot(slot, Some(k)).unwrap();
    }
    assert_eq!(tx.set_slot(16, None), Err(Error::State));
    let mut rng = TestRng::new(b"group");
    let pt = [0x33u8; 1200 - 164];
    let mut dg = vec![0u8; 1200];
    assert_eq!(tx.seal(&pt, &mut rng, &mut dg).unwrap(), 0);
    let mut rx: Vec<GroupRx> = [(2u8, &tags[0]), (5, &tags[1]), (15, &tags[2])]
        .iter()
        .map(|(slot, k)| GroupRx::from_frame(&frame(9, 4, &gk, k, *slot)))
        .collect();
    let mut out = vec![0u8; 1200 - 164];
    for r in &mut rx {
        assert_eq!(r.open(&dg, &mut out), Ok(0));
        assert_eq!(out, pt);
        assert_eq!(r.open(&dg, &mut out), Err(Drop::Replay));
    }
    // The tag of a slot is the first 8 bytes of HMAC-SHA256 of all that
    // precedes the tags.
    let mut full = [0u8; 32];
    wfas3_sys::tp::hmac_sha256(&tags[1], &dg[..1200 - 128], &mut full).unwrap();
    assert_eq!(dg[1200 - 128 + 5 * 8..1200 - 128 + 6 * 8], full[..8]);
    // Free slots carry random bytes: two datagrams differ there.
    let mut dg2 = vec![0u8; 1200];
    tx.seal(&pt, &mut rng, &mut dg2).unwrap();
    assert_ne!(dg[1200 - 128..1200 - 120], dg2[1200 - 128..1200 - 120]);
    // Another group or epoch: unknown.
    let mut other = GroupRx::from_frame(&frame(9, 5, &gk, &tags[0], 2));
    assert_eq!(other.open(&dg2, &mut out), Err(Drop::Unknown));
    let mut other = GroupRx::from_frame(&frame(8, 4, &gk, &tags[0], 2));
    assert_eq!(other.open(&dg2, &mut out), Err(Drop::Unknown));
}

#[test]
fn a_member_cannot_forge_for_another() {
    // The member of slot 2 has the key of the group and its own key of the
    // tags: it forges a datagram with a valid AEAD tag and its own valid
    // slot tag, and copies the tags of the other slots from a real one.
    let gk = [0x77u8; 32];
    let (k2, k5) = ([0x12u8; 32], [0x15u8; 32]);
    let mut real = GroupTx::new(9, 4, &gk, 0);
    real.set_slot(2, Some(&k2)).unwrap();
    real.set_slot(5, Some(&k5)).unwrap();
    let mut rng = TestRng::new(b"forge");
    let mut honest = vec![0u8; 1000];
    real.seal(&[1u8; 1000 - 164], &mut rng, &mut honest)
        .unwrap();
    let mut forger = GroupTx::new(9, 4, &gk, 1);
    forger.set_slot(2, Some(&k2)).unwrap();
    let mut fake = vec![0u8; 1000];
    forger
        .seal(&[0xEEu8; 1000 - 164], &mut rng, &mut fake)
        .unwrap();
    fake[1000 - 128 + 5 * 8..1000 - 128 + 6 * 8]
        .copy_from_slice(&honest[1000 - 128 + 5 * 8..1000 - 128 + 6 * 8]);
    let mut out = vec![0u8; 1000 - 164];
    let mut victim = GroupRx::from_frame(&frame(9, 4, &gk, &k5, 5));
    assert_eq!(victim.open(&fake, &mut out), Err(Drop::SlotTag));
    let mut accomplice = GroupRx::from_frame(&frame(9, 4, &gk, &k2, 2));
    assert_eq!(
        accomplice.open(&fake, &mut out),
        Ok(1),
        "only the forger's own slot"
    );
    // A changed byte anywhere before the tags breaks every slot tag.
    for at in [0usize, 19, 20, 500, 1000 - 129] {
        let mut x = honest.clone();
        x[at] ^= 1;
        let mut v = GroupRx::from_frame(&frame(9, 4, &gk, &k5, 5));
        assert!(v.open(&x, &mut out).is_err(), "{at}");
    }
}

#[test]
fn the_limit_of_2_60() {
    let gk = [0x77u8; 32];
    let mut sender = GroupTx::new(9, 4, &gk, (1 << 60) - 1);
    let mut rng = TestRng::new(b"limit");
    let mut dg = vec![0u8; 600];
    assert!(sender.seal(&[0u8; 600 - 164], &mut rng, &mut dg).is_ok());
    assert_eq!(
        sender.seal(&[0u8; 600 - 164], &mut rng, &mut dg),
        Err(Error::Exhausted)
    );
    // A receiver drops a counter at 2^60 before the tag.
    let mut rx = GroupRx::from_frame(&GroupFrame {
        next: 0,
        ..frame(9, 4, &gk, &[1; 32], 0)
    });
    let mut x = dg.clone();
    x[12..20].copy_from_slice(&(1u64 << 60).to_be_bytes());
    let mut out = vec![0u8; 600 - 164];
    assert_eq!(rx.open(&x, &mut out), Err(Drop::Replay));
}
