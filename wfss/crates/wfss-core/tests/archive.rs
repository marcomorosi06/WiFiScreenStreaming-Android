// Tests of the archive file and the records around it (sections 6.1 to 6.5
// of the specification): the file sealed with the key of one write,
// its reading in the order of section 6.3, the name of the temporary file,
// the local name cleaned as WFAS v3 13.2, the WFSS record of a new pair on a
// real device, and the pair code.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    missing_docs,
    reason = "test code"
)]

mod common;

use common::paired;
use wfas3_sys::consts::PAIR_RECORD_LEN;
use wfas3_sys::tp;
use wfss_core::Error;
use wfss_core::archive::{clean_name, new_pair, open, pair_code, seal, tmp_name};
use wfss_core::keys::{PairInfo, psk0};
use wfss_wire::WireError;
use wfss_wire::chain::ChainRecord;
use wfss_wire::store::{
    ARCHIVE_HEADER_LEN, Control, DEVICE_RECORD_LEN, Limit, PairRecord, Screen, Settings, image_len,
    write_image,
};

const K: [u8; 32] = [0x4B; 32];
const SALT: [u8; 32] = [0x53; 32];

/// An image with `n` pairs (peers 1 to n, chains with cur 0x10 + i).
fn image(n: u8) -> Vec<u8> {
    let rows: Vec<([u8; 420], PairRecord)> = (0..n)
        .map(|i| {
            (
                [i; 420],
                PairRecord {
                    peer_pub: [i + 1; 32],
                    name: [0; 32],
                    opens: ChainRecord::new(&[0x10 + i; 32]).unwrap(),
                    answers: ChainRecord::new(&[0x50 + i; 32]).unwrap(),
                    screen: Screen::Ask,
                    control: Control::Never,
                    limit: Limit::Minutes30,
                    while_used: false,
                },
            )
        })
        .collect();
    let refs: Vec<(&[u8; 420], &PairRecord)> = rows.iter().map(|(w, r)| (w, r)).collect();
    let mut out = vec![0u8; image_len(refs.len()).unwrap()];
    write_image(
        &mut out,
        &[3; DEVICE_RECORD_LEN],
        &Settings::default(),
        &refs,
    )
    .unwrap();
    out
}

/// `K_w` and the sealed bytes of `image` built here from the primitives, so
/// that a file with an image a reader refuses can be made.
fn seal_raw(k: &[u8; 32], salt: &[u8; 32], image: &[u8]) -> Vec<u8> {
    let mut header = [0u8; ARCHIVE_HEADER_LEN];
    header[..8].copy_from_slice(b"WFSSARCH");
    header[8] = 1;
    header[16..48].copy_from_slice(salt);
    header[48..].copy_from_slice(&u32::try_from(image.len()).unwrap().to_be_bytes());
    let mut info = Vec::from(&b"wfss1 archive"[..]);
    info.extend_from_slice(salt);
    let mut kw = [0u8; 32];
    tp::hkdf_expand(k, &info, &mut kw).unwrap();
    // Nonce 0: twelve zero bytes.
    let mut ct = vec![0u8; image.len()];
    let mut tag = [0u8; 16];
    tp::aead_seal(&kw, &[0; 12], &header, image, &mut ct, &mut tag).unwrap();
    let mut file = header.to_vec();
    file.extend_from_slice(&ct);
    file.extend_from_slice(&tag);
    file
}

#[test]
fn a_file_opens_with_its_key_only() {
    for n in [0, 1, 3] {
        let img = image(n);
        let file = seal(&K, &SALT, &img).unwrap();
        assert_eq!(file.len(), 52 + img.len() + 16);
        assert_eq!(&file[..8], b"WFSSARCH");
        assert_eq!(file[8], 1);
        assert_eq!(&file[9..16], &[0; 7]);
        assert_eq!(&file[16..48], &SALT);
        assert_eq!(
            &file[48..52],
            &u32::try_from(img.len()).unwrap().to_be_bytes()
        );
        // The same bytes as the primitives give (section 6.3).
        assert_eq!(file, seal_raw(&K, &SALT, &img));
        assert_eq!(open(&K, &file).unwrap().expose(), img.as_slice());
        // Another key, another salt.
        assert_eq!(open(&[0x4C; 32], &file).err(), Some(Error::Auth));
        let other = seal(&K, &[0x54; 32], &img).unwrap();
        assert_ne!(other[52..], file[52..]);
    }
}

#[test]
fn a_reader_checks_in_the_order_of_section_6_3() {
    let img = image(1);
    let file = seal(&K, &SALT, &img).unwrap();
    // 1. The length, before anything else: with the wrong key too.
    let mut short = file.clone();
    short.pop();
    assert!(matches!(open(&[0; 32], &short), Err(Error::Format(_))));
    let mut long = file.clone();
    long.push(0);
    assert!(matches!(open(&[0; 32], &long), Err(Error::Format(_))));
    assert!(matches!(open(&K, &file[..10]), Err(Error::Format(_))));
    // A length that no image has (n not 177 + 1212 p).
    let odd = seal_raw(&K, &SALT, &[0u8; 200]);
    assert!(matches!(open(&[0; 32], &odd), Err(Error::Format(_))));
    // 2. Magic, version, reserved bytes, before the tag: with the wrong key.
    for (at, v) in [(0usize, b'X'), (8, 2), (9, 1), (15, 0x80)] {
        let mut f = file.clone();
        f[at] = v;
        assert!(
            matches!(open(&[0; 32], &f), Err(Error::Format(_))),
            "byte {at}"
        );
    }
    // 3. The tag: any change of the header (salt, length field kept), of
    // the ciphertext or of the tag.
    for at in [16usize, 47, 52, 52 + img.len() - 1, file.len() - 1] {
        let mut f = file.clone();
        f[at] ^= 1;
        assert_eq!(open(&K, &f).err(), Some(Error::Auth), "byte {at}");
    }
    // 4. The image last: a sealed image that a reader refuses (pairs not
    // in ascending order), with a good tag.
    let mut bad = image(2);
    let (a, b) = (177, 177 + 1212);
    let first = bad[a..b].to_vec();
    let second = bad[b..].to_vec();
    bad[a..a + 1212].copy_from_slice(&second);
    bad[a + 1212..].copy_from_slice(&first);
    let f = seal_raw(&K, &SALT, &bad);
    assert_eq!(open(&K, &f).err(), Some(Error::Format(WireError::Order)));
    // The same image with a wrong tag fails on the tag first.
    let mut g = f.clone();
    let last = g.len() - 1;
    g[last] ^= 1;
    assert_eq!(open(&K, &g).err(), Some(Error::Auth));
    // A file a reader would refuse is never made (section 6.3).
    assert_eq!(
        seal(&K, &SALT, &bad).err(),
        Some(Error::Format(WireError::Order))
    );
}

#[test]
fn the_name_of_the_temporary_file() {
    assert_eq!(
        &tmp_name(&[0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF]),
        b"archive.tmp.0123456789abcdef"
    );
    assert_eq!(&tmp_name(&[0; 8]), b"archive.tmp.0000000000000000");
    assert_eq!(&tmp_name(&[0xFF; 8]), b"archive.tmp.ffffffffffffffff");
}

#[test]
fn a_name_cleaned_as_wfas_v3() {
    let mut raw = [0u8; 32];
    raw[..6].copy_from_slice(b"Laptop");
    let mut want = [0u8; 32];
    want[..6].copy_from_slice(b"Laptop");
    assert_eq!(clean_name(&raw), want);
    // A control character is removed, invalid UTF-8 becomes '?', a
    // direction mark (U+202E) is removed.
    let mut raw = [0u8; 32];
    raw[..10].copy_from_slice(b"a\x07b\xFFc\xE2\x80\xAEd!");
    let mut want = [0u8; 32];
    want[..6].copy_from_slice(b"ab?cd!");
    assert_eq!(clean_name(&raw), want);
    // A whole valid name is kept, multi-byte characters included.
    let mut raw = [0u8; 32];
    let s = "Caff\u{e8} di Mar\u{ed}a".as_bytes();
    raw[..s.len()].copy_from_slice(s);
    assert_eq!(clean_name(&raw), raw);
    // Always valid UTF-8 and zero padded.
    for b in 0..=255u8 {
        let c = clean_name(&[b; 32]);
        assert!(wfss_wire::store::name_valid(&c), "byte {b}");
    }
}

#[test]
fn the_record_of_a_new_pair() {
    let p = paired();
    let info = PairInfo::read(&p.a, 0).unwrap();
    let mut declared = [0u8; 32];
    declared[..8].copy_from_slice(b"Phone\x01\x02X");
    let r = new_pair(&p.a, 0, Some(&declared)).unwrap();
    assert_eq!(r.peer_pub, p.pub_b);
    let mut name = [0u8; 32];
    name[..6].copy_from_slice(b"PhoneX");
    assert_eq!(r.name, name);
    assert_eq!((r.screen, r.control), (Screen::Ask, Control::Ask));
    let o = psk0(&p.a, 0, &info.opens()).unwrap();
    let a = psk0(&p.a, 0, &info.answers()).unwrap();
    assert_eq!(
        *r.opens.to_bytes(),
        *ChainRecord::new(o.expose()).unwrap().to_bytes()
    );
    assert_eq!(
        *r.answers.to_bytes(),
        *ChainRecord::new(a.expose()).unwrap().to_bytes()
    );
    assert_ne!(o.expose(), a.expose());
    // The other device of the pair makes the mirror chains.
    let rb = new_pair(&p.b, 0, None).unwrap();
    assert_eq!(rb.peer_pub, p.pub_a);
    assert_eq!(*rb.answers.to_bytes(), *r.opens.to_bytes());
    assert_eq!(*rb.opens.to_bytes(), *r.answers.to_bytes());
    // Found without WFSS: no name, "never" for both.
    assert_eq!(rb.name, [0; 32]);
    assert_eq!((rb.screen, rb.control), (Screen::Never, Control::Never));
    // A pair the library does not have.
    assert!(new_pair(&p.a, 7, None).is_err());
}

#[test]
fn a_guest_pair_cannot_come_from_an_archive() {
    // WFAS v3 never stores a guest and refuses one at import (its 13.6), so
    // an archive cannot give the library a guest; a guest made by a
    // pairing never reaches the writer (`new_pair` and `Writer::import`
    // refuse it).
    let mut p = paired();
    let mut rec = [0u8; PAIR_RECORD_LEN];
    p.a.pair_export(0, &mut rec).unwrap();
    rec[1] |= 0x01; // WFAS3_PF_GUEST
    assert!(p.a.pair_import(3, &rec).is_err());
    assert!(!PairInfo::read(&p.a, 0).unwrap().guest);
}

#[test]
fn the_pair_code() {
    let a = [0x11u8; 32];
    let b = [0x22u8; 32];
    let code = pair_code(&a, &b).unwrap();
    assert_eq!(code, pair_code(&b, &a).unwrap(), "both devices");
    // SHA-256("wfss1 pair code" || low || high), the first 4 bytes.
    let mut m = Vec::from(&b"wfss1 pair code"[..]);
    m.extend_from_slice(&a);
    m.extend_from_slice(&b);
    let mut h = [0u8; 32];
    tp::sha256(&m, &mut h).unwrap();
    let want = format!("{:02X}{:02X}-{:02X}{:02X}", h[0], h[1], h[2], h[3]);
    assert_eq!(&code, want.as_bytes());
    assert_eq!(code[4], b'-');
    assert!(
        code.iter()
            .enumerate()
            .all(|(i, c)| i == 4 || c.is_ascii_digit() || (b'A'..=b'F').contains(c))
    );
    // The order is that of 32-byte big-endian numbers.
    let mut lo = [0xFFu8; 32];
    lo[0] = 0x01;
    let mut hi = [0u8; 32];
    hi[0] = 0x02;
    let mut m = Vec::from(&b"wfss1 pair code"[..]);
    m.extend_from_slice(&lo);
    m.extend_from_slice(&hi);
    tp::sha256(&m, &mut h).unwrap();
    let want = format!("{:02X}{:02X}-{:02X}{:02X}", h[0], h[1], h[2], h[3]);
    assert_eq!(&pair_code(&hi, &lo).unwrap(), want.as_bytes());
    // A pair with itself does not exist.
    assert!(pair_code(&a, &a).is_err());
}
