// Tests of the boundary crate: the self-test and the layout check, the
// primitives against published vectors, and the section 19 calls of WFAS v3
// on two devices that share a pair (records built as tests/test_hs.c of
// WFAS v3 builds them).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    missing_docs
)]

use wfas3_sys::consts::{
    DEVICE_RECORD_LEN, MLKEM_CT, MLKEM_PK, MLKEM_SK, PAIR_RECORD_LEN, SEED_LEN,
};
use wfas3_sys::{Device, Error, ExtInfo, Out, tp};

fn hex(s: &str) -> Vec<u8> {
    let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    (0..s.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
        .collect()
}

fn arr<const N: usize>(s: &str) -> [u8; N] {
    hex(s).try_into().unwrap()
}

#[test]
fn selftest_and_layout() {
    assert!(wfas3_sys::layout_matches());
    assert_eq!(wfas3_sys::selftest(), Ok(()));
}

#[test]
fn sha256_and_hmac_vectors() {
    let mut out = [0u8; 32];
    tp::sha256(b"abc", &mut out).unwrap();
    assert_eq!(
        out,
        arr("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad")
    );
    // RFC 4231, test case 1.
    tp::hmac_sha256(&[0x0b; 20], b"Hi There", &mut out).unwrap();
    assert_eq!(
        out,
        arr("b0344c61d8db38535ca8afceaf0bf12b881dc200c9833da726e9376c2e32cff7")
    );
}

#[test]
fn hkdf_vector() {
    // RFC 5869, test case 1.
    let mut prk = [0u8; 32];
    tp::hkdf_extract(&hex("000102030405060708090a0b0c"), &[0x0b; 22], &mut prk).unwrap();
    assert_eq!(
        prk,
        arr("077709362c2e32df0ddc3f0dc47bba6390b6c73bb50f9c3122ec844ad7c2b3e5")
    );
    let mut okm = [0u8; 42];
    tp::hkdf_expand(&prk, &hex("f0f1f2f3f4f5f6f7f8f9"), &mut okm).unwrap();
    assert_eq!(
        okm.to_vec(),
        hex("3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865")
    );
    let mut empty: [u8; 0] = [];
    assert_eq!(tp::hkdf_expand(&prk, b"", &mut empty), Err(Error::Length));
    let mut big = vec![0u8; tp::HKDF_MAX + 1];
    assert_eq!(tp::hkdf_expand(&prk, b"", &mut big), Err(Error::Length));
}

#[test]
fn x25519_vectors() {
    // RFC 7748, section 6.1.
    let a: [u8; 32] = arr("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a");
    let b: [u8; 32] = arr("5dab087e624a8a4b79e17f8b83800ee66f3bb1292618b6fd1c2f8b27ff88e0eb");
    let mut pa = [0u8; 32];
    let mut pb = [0u8; 32];
    tp::x25519_public(&a, &mut pa);
    tp::x25519_public(&b, &mut pb);
    assert_eq!(
        pa,
        arr("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a")
    );
    assert_eq!(
        pb,
        arr("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f")
    );
    let mut k = [0u8; 32];
    tp::x25519(&a, &pb, &mut k).unwrap();
    assert_eq!(
        k,
        arr("4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742")
    );
    // A point of small order gives zero: refused, and the output is zero.
    let mut z = [0x55u8; 32];
    assert_eq!(tp::x25519(&a, &[0u8; 32], &mut z), Err(Error::Auth));
    assert_eq!(z, [0u8; 32]);
}

#[test]
fn aead_vector() {
    // RFC 8439, section 2.8.2.
    let key: [u8; 32] = arr("808182838485868788898a8b8c8d8e8f909192939495969798999a9b9c9d9e9f");
    let nonce: [u8; 12] = arr("070000004041424344454647");
    let ad = hex("50515253c0c1c2c3c4c5c6c7");
    let pt = b"Ladies and Gentlemen of the class of '99: If I could offer you only one tip for the future, sunscreen would be it.";
    let mut ct = vec![0u8; pt.len()];
    let mut tag = [0u8; 16];
    tp::aead_seal(&key, &nonce, &ad, pt, &mut ct, &mut tag).unwrap();
    assert_eq!(
        ct,
        hex(
            "d31a8d34648e60db7b86afbc53ef7ec2a4aded51296e08fea9e2b5a736ee62d63dbea45e8ca9671282fafb69da92728b\
             1a71de0a9e060b2905d6a5b67ecd3b3692ddbd7f2d778b8c9803aee328091b58fab324e4fad675945585808b4831d7bc\
             3ff4def08e4b7a9de576d26586cec64b6116"
        )
    );
    assert_eq!(tag, arr("1ae10b594f09e26a7e902ecbd0600691"));
    let mut back = vec![0u8; ct.len()];
    tp::aead_open(&key, &nonce, &ad, &ct, &tag, &mut back).unwrap();
    assert_eq!(back, pt.to_vec());
    let mut bad = tag;
    bad[0] ^= 1;
    let mut out = vec![0xAAu8; ct.len()];
    assert_eq!(
        tp::aead_open(&key, &nonce, &ad, &ct, &bad, &mut out),
        Err(Error::Auth)
    );
    assert!(out.iter().all(|&x| x == 0));
    let mut short = vec![0u8; ct.len() - 1];
    assert_eq!(
        tp::aead_seal(&key, &nonce, &ad, pt, &mut short, &mut tag),
        Err(Error::Length)
    );
}

#[test]
fn mlkem_roundtrip_and_check() {
    let mut pk = [0u8; MLKEM_PK];
    let mut sk = [0u8; MLKEM_SK];
    tp::mlkem768_keygen(&[7u8; 64], &mut pk, &mut sk);
    assert!(tp::mlkem768_check_pk(&pk));
    let mut ct = [0u8; MLKEM_CT];
    let mut ss1 = [0u8; 32];
    let mut ss2 = [0u8; 32];
    tp::mlkem768_encaps(&pk, &[9u8; 32], &mut ct, &mut ss1);
    tp::mlkem768_decaps(&ct, &sk, &mut ss2);
    assert_eq!(ss1, ss2);
    // A changed ciphertext gives another secret (implicit rejection).
    ct[0] ^= 1;
    tp::mlkem768_decaps(&ct, &sk, &mut ss2);
    assert_ne!(ss1, ss2);
    // A coefficient of 4095 (not below q = 3329) fails the input check.
    let mut bad = pk;
    bad[0] = 0xFF;
    bad[1] |= 0x0F;
    assert!(!tp::mlkem768_check_pk(&bad));
}

struct Pair {
    a: Device,
    b: Device,
    rec_a: [u8; DEVICE_RECORD_LEN],
    pub_a: [u8; 32],
    pub_b: [u8; 32],
}

#[allow(clippy::too_many_arguments)]
fn make_record(
    own_priv: &[u8; 32],
    peer_pub: &[u8; 32],
    k_fix: &[u8; 32],
    psk0: &[u8; 32],
    fp0: &[u8; 16],
    peer_entry: &[u8],
    own_entry: &[u8],
) -> [u8; PAIR_RECORD_LEN] {
    let mut r = [0u8; PAIR_RECORD_LEN];
    r[0] = 1;
    r[2] = 1;
    r[4..36].copy_from_slice(own_priv);
    r[36..68].copy_from_slice(peer_pub);
    r[68..100].copy_from_slice(k_fix);
    r[100..132].copy_from_slice(psk0);
    r[196..228].copy_from_slice(&peer_entry[..32]);
    r[228..260].copy_from_slice(&own_entry[..32]);
    r[284..300].copy_from_slice(fp0);
    r[308..324].copy_from_slice(fp0);
    r
}

fn paired() -> Pair {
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
    let psk0 = [0x44u8; 32];
    let fp0 = [0x55u8; 16];
    a.pair_import(
        0,
        &make_record(&priv_a, &pub_b, &k_fix, &psk0, &fp0, &rec_b, &rec_a),
    )
    .unwrap();
    b.pair_import(
        0,
        &make_record(&priv_b, &pub_a, &k_fix, &psk0, &fp0, &rec_a, &rec_b),
    )
    .unwrap();
    Pair {
        a,
        b,
        rec_a,
        pub_a,
        pub_b,
    }
}

#[test]
fn device_records_round_trip() {
    let p = paired();
    let mut r = [0u8; DEVICE_RECORD_LEN];
    p.a.export(&mut r).unwrap();
    assert_eq!(r, p.rec_a);
    let mut pr = [0u8; PAIR_RECORD_LEN];
    p.a.pair_export(0, &mut pr).unwrap();
    assert_eq!(&pr[36..68], &p.pub_b);
}

#[test]
fn ext_info_derive_dh_mac1() {
    let p = paired();
    let mut ia = ExtInfo {
        s_pub: [0; 32],
        peer_pub: [0; 32],
        guest: 9,
        suspect: 9,
        perms: 9,
    };
    p.a.ext_pair_info(0, &mut ia).unwrap();
    assert_eq!(ia.s_pub, p.pub_a);
    assert_eq!(ia.peer_pub, p.pub_b);
    assert_eq!((ia.guest, ia.suspect), (0, 0));

    // The same keys on the two sides, different keys for different labels.
    let mut ka = [0u8; 32];
    let mut kb = [0u8; 32];
    let mut kc = [0u8; 32];
    p.a.ext_derive(0, b"wfss1 tag i", b"", &mut ka).unwrap();
    p.b.ext_derive(0, b"wfss1 tag i", b"", &mut kb).unwrap();
    p.a.ext_derive(0, b"wfss1 tag hello", b"", &mut kc).unwrap();
    assert_eq!(ka, kb);
    assert_ne!(ka, kc);
    let mut ctx = [0u8; 64];
    ctx[..32].copy_from_slice(&p.pub_a);
    ctx[32..].copy_from_slice(&p.pub_b);
    p.a.ext_derive(0, b"wfss1 psk", &ctx, &mut ka).unwrap();
    p.b.ext_derive(0, b"wfss1 psk", &ctx, &mut kb).unwrap();
    assert_eq!(ka, kb);
    // Outside the closed list of section 19: refused, key erased.
    let mut k = [0xAAu8; 32];
    assert_eq!(
        p.a.ext_derive(0, b"wfss1 psk", &ctx[..63], &mut k),
        Err(Error::Arg)
    );
    assert_eq!(k, [0u8; 32]);
    assert_eq!(
        p.a.ext_derive(0, b"wfss1 other", b"", &mut k),
        Err(Error::Arg)
    );
    assert_eq!(
        p.a.ext_derive(0, b"pair tag LH", b"", &mut k),
        Err(Error::Arg)
    );

    // ss on both sides, and two points in one call.
    let mut sa = [0u8; 32];
    let mut sb = [0u8; 32];
    p.a.ext_dh(0, &p.pub_b, &mut sa, None).unwrap();
    p.b.ext_dh(0, &p.pub_a, &mut sb, None).unwrap();
    assert_eq!(sa, sb);
    let e_priv = [0x66u8; 32];
    let mut e_pub = [0u8; 32];
    tp::x25519_public(&e_priv, &mut e_pub);
    let mut o1 = [0u8; 32];
    let mut o2 = [0u8; 32];
    p.b.ext_dh(0, &e_pub, &mut o1, Some((&p.pub_a, &mut o2)))
        .unwrap();
    let mut es = [0u8; 32];
    tp::x25519(&e_priv, &p.pub_b, &mut es).unwrap();
    assert_eq!(o1, es);
    assert_eq!(o2, sa);
    let mut z = [0u8; 32];
    assert_eq!(p.a.ext_dh(0, &[0u8; 32], &mut z, None), Err(Error::Auth));

    // mac1: what A sends to B is checked by B with its index 0.
    let mut out_a = [0u8; 32];
    let mut in_b = [0u8; 32];
    let mut pairs = 0u64;
    p.a.ext_mac1_out(0, &mut out_a).unwrap();
    p.b.ext_mac1_in(0, &mut in_b, &mut pairs).unwrap();
    assert_eq!(out_a, in_b);
    assert_eq!(pairs & 1, 1);
    let mut k1 = [0u8; 32];
    assert_eq!(p.b.ext_mac1_in(1, &mut k1, &mut pairs), Err(Error::Arg));

    // The entry key of A, as A sends it; B holds it already.
    let mut key = [0u8; 32];
    let mut hash = [0u8; 8];
    let due = p.a.ext_entry_key_out(0, &mut key, &mut hash).unwrap();
    assert_eq!(key, p.rec_a[..32]);
    let mut h = [0u8; 32];
    tp::sha256(&key, &mut h).unwrap();
    assert_eq!(hash, h[..8]);
    assert!(!due);
}

#[test]
fn suspect_closes_the_pair() {
    let mut p = paired();
    let mut out = Out::new();
    p.a.ext_suspect(0, &mut out).unwrap();
    let mut ia = ExtInfo {
        s_pub: [0; 32],
        peer_pub: [0; 32],
        guest: 0,
        suspect: 0,
        perms: 0,
    };
    p.a.ext_pair_info(0, &mut ia).unwrap();
    assert_eq!(ia.suspect, 1);
    let mut k = [0u8; 32];
    assert_eq!(
        p.a.ext_derive(0, b"wfss1 tag i", b"", &mut k),
        Err(Error::State)
    );
    assert_eq!(p.a.ext_dh(0, &p.pub_b, &mut k, None), Err(Error::State));
    assert_eq!(
        p.a.ext_session(0, wfas3_sys::consts::EXT_HANDSHAKE, &mut out),
        Err(Error::State)
    );
}

#[test]
fn unknown_pair_and_out_clear() {
    let p = paired();
    let mut ia = ExtInfo {
        s_pub: [0; 32],
        peer_pub: [0; 32],
        guest: 0,
        suspect: 0,
        perms: 0,
    };
    assert!(p.a.ext_pair_info(5, &mut ia).is_err());
    assert!(p.a.ext_pair_info(64, &mut ia).is_err());
    let mut out = Out::new();
    assert!(out.datagram().is_empty());
    assert!(out.audio().is_empty());
    out.clear();
    assert_eq!(out.events(), 0);
}
