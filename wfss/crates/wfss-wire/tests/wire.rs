// Tests of the formats against the tables of the specification:
// lengths and offsets, every range at its limits, reserved bytes, the rules
// of each outcome of the Resp, the order of the history and of the pairs of
// the image, and the archive files.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::many_single_char_names,
    missing_docs,
    reason = "test code"
)]

use wfss_wire::WireError;
use wfss_wire::chain::{CHAIN_LEN, ChainRecord};
use wfss_wire::hs::{
    Audio, Challenge, Flows, HELLO_LEN, Hello, INIT_LEN, Init, InitPayload, Outcome, PAYLOAD_LEN,
    REFUSE_LEN, RESP_LEN, Refuse, Resp, RespPayload, Session, message_len, message_type, prologue,
};
use wfss_wire::store::{
    ARCHIVE_HEADER_LEN, ArchiveHeader, Control, IMAGE_HEAD_LEN, Image, KeyFile, Limit, PAIR_LEN,
    PairRecord, Permissions, Screen, Settings, WFAS_PAIR_LEN, image_len, write_image,
};

#[test]
fn sizes_of_part_1() {
    assert_eq!(
        (HELLO_LEN, INIT_LEN, RESP_LEN, REFUSE_LEN),
        (68, 1364, 1236, 32)
    );
    assert_eq!(wfss_wire::hs::CHALLENGE_LEN, 36);
    assert_eq!(wfss_wire::hs::PROLOGUE_LEN, 69);
    assert_eq!(CHAIN_LEN, 362);
    assert_eq!(PAIR_LEN, 792);
    assert_eq!(wfss_wire::store::SETTINGS_LEN, 136);
    assert_eq!(image_len(0), Some(177));
    assert_eq!(image_len(64), Some(77_745));
    assert_eq!(image_len(65), None);
    assert_eq!(IMAGE_HEAD_LEN, 177);
    assert_eq!(ARCHIVE_HEADER_LEN + 16, 68);
}

#[test]
fn headers_and_types() {
    for (t, len) in [
        (0x01, 68),
        (0x02, 36),
        (0x10, 1364),
        (0x11, 1236),
        (0x12, 32),
    ] {
        assert_eq!(message_type(&[0xA5, t, 0, 0]), Some(t));
        assert_eq!(message_len(t), Some(len));
    }
    assert_eq!(message_type(&[0xA5, 0x03, 0, 0]), None);
    assert_eq!(message_type(&[0xA5, 0x01, 1, 0]), None);
    assert_eq!(message_type(&[0xA3, 0x10, 0, 0]), None);
    let mut b = [0u8; HELLO_LEN];
    b[..4].copy_from_slice(&[0xA5, 0x01, 0, 0]);
    for (i, x) in b.iter_mut().enumerate().skip(4) {
        *x = u8::try_from(i).unwrap();
    }
    let h = Hello::parse(&b).unwrap();
    assert_eq!(h.to_bytes(), b);
    assert_eq!(h.nonce_r().to_vec(), b[4..36].to_vec());
    assert_eq!(h.tag.to_vec(), b[36..52].to_vec());
    assert_eq!(h.mac1.to_vec(), b[52..68].to_vec());
    b[3] = 1;
    assert_eq!(Hello::parse(&b).err(), Some(WireError::Header));
}

#[test]
fn prologue_bytes() {
    let p = prologue(&[1u8; 32], &[2u8; 32]);
    assert_eq!(&p[..5], &[0x57, 0x46, 0x53, 0x53, 0x01]);
    assert!(p[5..37].iter().all(|&x| x == 1));
    assert!(p[37..].iter().all(|&x| x == 2));
}

#[test]
fn init_resp_refuse_offsets() {
    let mut b = [0u8; INIT_LEN];
    b[..4].copy_from_slice(&[0xA5, 0x10, 0, 0]);
    b[4] = 0x11;
    b[20] = 0x22;
    b[36] = 0x33;
    b[68] = 0x44;
    b[1268] = 0x55;
    b[1348] = 0x66;
    let i = Init::parse(&b).unwrap();
    assert_eq!(
        (
            i.request[0],
            i.tag[0],
            i.e[0],
            i.e1[0],
            i.payload[0],
            i.mac1[0]
        ),
        (0x11, 0x22, 0x33, 0x44, 0x55, 0x66)
    );
    assert_eq!(i.to_bytes(), b);
    let mut r = [0u8; RESP_LEN];
    r[..4].copy_from_slice(&[0xA5, 0x11, 0, 0]);
    r[4] = 1;
    r[36] = 2;
    r[1140] = 3;
    r[1220] = 4;
    let x = Resp::parse(&r).unwrap();
    assert_eq!((x.e[0], x.ekem1[0], x.payload[0], x.mac[0]), (1, 2, 3, 4));
    assert_eq!(x.to_bytes(), r);
    let mut f = [0u8; REFUSE_LEN];
    f[..16].copy_from_slice(&Refuse::head());
    f[16] = 9;
    assert_eq!(Refuse::parse(&f).unwrap().to_bytes(), f);
    f[4] = 2;
    assert_eq!(Refuse::parse(&f).err(), Some(WireError::Range));
    f[4] = 1;
    f[15] = 1;
    assert_eq!(Refuse::parse(&f).err(), Some(WireError::Reserved));
    let c = Challenge { challenge: [7; 32] };
    assert_eq!(Challenge::parse(&c.to_bytes()).unwrap().challenge, [7; 32]);
}

fn init_payload() -> InitPayload {
    InitPayload {
        flows: Flows {
            video: true,
            audio: true,
            control: true,
        },
        h265: true,
        max_width: 3840,
        max_height: 2160,
        max_fps: 60,
        max_datagram: 1400,
        media_index: 0xDEAD_BEEF,
        media_port: 50000,
        multicast: true,
        confirmation: [9; 16],
    }
}

#[test]
fn init_payload_fields_and_ranges() {
    let b = *init_payload().to_bytes();
    assert_eq!(b[0], 7);
    assert_eq!(b[1], 3);
    assert_eq!(&b[2..4], &3840u16.to_be_bytes());
    assert_eq!(&b[10..14], &0xDEAD_BEEFu32.to_be_bytes());
    assert_eq!(b[16], 1);
    assert_eq!(&b[17..33], &[9; 16]);
    assert!(b[33..].iter().all(|&x| x == 0));
    assert_eq!(*InitPayload::parse(&b).unwrap().to_bytes(), b);
    let bad = |f: &dyn Fn(&mut [u8; PAYLOAD_LEN]), e: WireError| {
        let mut x = b;
        f(&mut x);
        assert_eq!(InitPayload::parse(&x).err(), Some(e));
    };
    bad(&|x| x[0] = 8, WireError::Reserved);
    bad(&|x| x[0] = 4, WireError::Range); // control without video
    bad(&|x| x[0] = 0, WireError::Range); // nothing asked
    bad(&|x| x[1] = 2, WireError::Range); // H.264 missing
    bad(&|x| x[1] = 5, WireError::Reserved);
    bad(
        &|x| x[2..4].copy_from_slice(&15u16.to_be_bytes()),
        WireError::Range,
    );
    bad(
        &|x| x[4..6].copy_from_slice(&8193u16.to_be_bytes()),
        WireError::Range,
    );
    bad(
        &|x| x[8..10].copy_from_slice(&575u16.to_be_bytes()),
        WireError::Range,
    );
    bad(
        &|x| x[8..10].copy_from_slice(&1401u16.to_be_bytes()),
        WireError::Range,
    );
    bad(&|x| x[10..14].copy_from_slice(&[0; 4]), WireError::Range);
    bad(&|x| x[14..16].copy_from_slice(&[0; 2]), WireError::Range);
    bad(&|x| x[16] = 2, WireError::Range);
    bad(&|x| x[63] = 1, WireError::Reserved);
    let mut ok = b;
    ok[2..4].copy_from_slice(&16u16.to_be_bytes());
    ok[4..6].copy_from_slice(&8192u16.to_be_bytes());
    ok[8..10].copy_from_slice(&576u16.to_be_bytes());
    ok[0] = 2; // audio only
    assert!(InitPayload::parse(&ok).is_ok());
}

fn session() -> Session {
    Session {
        flows: Flows {
            video: true,
            audio: true,
            control: false,
        },
        codec: 1,
        multicast: false,
        video_datagram: 1200,
        media_index: 77,
        audio: Some(Audio {
            bitrate: 128_000,
            frame_ms: 20,
            channels: 2,
            datagram: 376,
        }),
        local_addr: [0xFE, 0x80, 0, 0, 0, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8],
        local_port: 14114,
    }
}

#[test]
fn resp_payload_accepted() {
    for outcome in [Outcome::Accepted, Outcome::Waiting] {
        let p = RespPayload {
            outcome,
            session: Some(session()),
            confirmation: [3; 16],
            t_max: 1 << 62,
        };
        let b = *p.to_bytes();
        assert_eq!(&b[4..6], &1200u16.to_be_bytes());
        assert_eq!(&b[10..14], &128_000u32.to_be_bytes());
        assert_eq!(&b[16..18], &376u16.to_be_bytes());
        assert_eq!(&b[34..42], &(1u64 << 62).to_be_bytes());
        assert_eq!(&b[58..60], &14114u16.to_be_bytes());
        assert_eq!(*RespPayload::parse(&b).unwrap().to_bytes(), b);
        let mut x = b;
        x[34..42].copy_from_slice(&((1u64 << 62) + 1).to_be_bytes());
        assert_eq!(RespPayload::parse(&x).err(), Some(WireError::Range)); // above 2^62
        let mut x = b;
        x[17] ^= 1; // A not the formula
        assert!(RespPayload::parse(&x).is_err());
        let mut x = b;
        x[42..58].copy_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xFF, 192, 168, 1, 2]);
        assert!(RespPayload::parse(&x).is_err()); // IPv4-mapped
        x[42..58].copy_from_slice(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 192, 168, 1, 2]);
        assert!(RespPayload::parse(&x).is_ok());
        let mut x = b;
        x[58..60].copy_from_slice(&[0, 0]);
        assert!(RespPayload::parse(&x).is_err());
        let mut x = b;
        x[61] = 1;
        assert_eq!(RespPayload::parse(&x).err(), Some(WireError::Reserved));
    }
    // Without audio, bytes 10 to 17 are zero.
    let mut s = session();
    s.flows.audio = false;
    s.audio = None;
    let b = *RespPayload {
        outcome: Outcome::Accepted,
        session: Some(s),
        confirmation: [0; 16],
        t_max: 5,
    }
    .to_bytes();
    assert!(b[10..18].iter().all(|&x| x == 0));
    assert!(RespPayload::parse(&b).is_ok());
    let mut x = b;
    x[14] = 10;
    assert!(RespPayload::parse(&x).is_err());
}

// Section 8.7: a Resp with outcome 0 or 4 without video has codec 0, D = 0
// and no control. section 8.7: the local address is neither IPv4-mapped nor
// all zero, and the local port is not 0.
#[test]
fn resp_payload_without_video_and_local_address() {
    let mut s = session();
    s.flows = Flows {
        video: false,
        audio: true,
        control: false,
    };
    s.codec = 0;
    s.video_datagram = 0;
    for outcome in [Outcome::Accepted, Outcome::Waiting] {
        let b = *RespPayload {
            outcome,
            session: Some(s),
            confirmation: [1; 16],
            t_max: 7,
        }
        .to_bytes();
        assert_eq!(&b[1..6], &[2, 0, 0, 0, 0]);
        assert!(RespPayload::parse(&b).is_ok());
        let bad = |f: &dyn Fn(&mut [u8; PAYLOAD_LEN])| {
            let mut x = b;
            f(&mut x);
            assert_eq!(RespPayload::parse(&x).err(), Some(WireError::Range));
        };
        bad(&|x| x[1] = 6); // control without video
        bad(&|x| x[2] = 1); // a codec without video
        bad(&|x| x[4..6].copy_from_slice(&576u16.to_be_bytes())); // D without video
        bad(&|x| x[1] = 0); // nothing granted
        bad(&|x| x[3] = 2); // media path out of range
        bad(&|x| x[6..10].copy_from_slice(&[0; 4])); // media index 0
        bad(&|x| x[42..58].copy_from_slice(&[0; 16])); // all-zero address
        bad(&|x| x[58..60].copy_from_slice(&[0; 2])); // port 0
    }
    // ::1 (15 zero bytes, then 1) is an IPv6 address, accepted as such.
    let mut s = session();
    s.local_addr = [0; 16];
    s.local_addr[15] = 1;
    let b = *RespPayload {
        outcome: Outcome::Accepted,
        session: Some(s),
        confirmation: [0; 16],
        t_max: 0,
    }
    .to_bytes();
    assert!(RespPayload::parse(&b).is_ok());
}

#[test]
fn audio_formula_and_sets() {
    for br in wfss_wire::hs::AUDIO_BITRATES {
        for ms in [10u8, 20] {
            let a = Audio::datagram_for(br, ms).unwrap();
            assert_eq!(u32::from(a), br * u32::from(ms) / 8000 + 56);
        }
    }
    assert_eq!(Audio::datagram_for(64_000, 10), Some(136));
    assert_eq!(Audio::datagram_for(256_000, 20), Some(696));
}

#[test]
fn resp_payload_other_outcomes() {
    for outcome in [
        Outcome::Busy,
        Outcome::NotAllowed,
        Outcome::NothingInCommon,
        Outcome::ChainBusy,
    ] {
        let p = RespPayload {
            outcome,
            session: None,
            confirmation: [4; 16],
            t_max: 99,
        };
        let b = *p.to_bytes();
        assert!(b[1..18].iter().all(|&x| x == 0));
        assert!(b[42..].iter().all(|&x| x == 0));
        assert_eq!(*RespPayload::parse(&b).unwrap().to_bytes(), b);
        for i in (1..18).chain(42..64) {
            let mut x = b;
            x[i] = 1;
            assert!(RespPayload::parse(&x).is_err(), "byte {i} must be zero");
        }
    }
    let p = RespPayload {
        outcome: Outcome::Suspect,
        session: None,
        confirmation: [0; 16],
        t_max: 0,
    };
    let b = *p.to_bytes();
    assert_eq!(b[0], 5);
    assert!(b[1..].iter().all(|&x| x == 0));
    assert!(RespPayload::parse(&b).is_ok());
    for i in 1..64 {
        let mut x = b;
        x[i] = 1;
        assert!(
            RespPayload::parse(&x).is_err(),
            "outcome 5: byte {i} must be zero"
        );
    }
    let mut x = b;
    x[0] = 7;
    assert_eq!(RespPayload::parse(&x).err(), Some(WireError::Range));
}

fn chain(seed: u8) -> ChainRecord {
    let mut c = ChainRecord::new(&[seed; 32]).unwrap();
    c.cand = [seed.wrapping_add(1); 32];
    c.push_history(&[seed; 16]).unwrap();
    c.confirmation = [seed; 16];
    c.anchor = [seed; 16];
    c.errors = 1;
    c.hello_counter = 1234;
    c
}

#[test]
fn chain_record() {
    let c = chain(5);
    let b = *c.to_bytes();
    assert_eq!(&b[0..32], &[5; 32]);
    assert_eq!(&b[32..64], &[6; 32]);
    assert!(b[64..304].iter().all(|&x| x == 0)); // 15 empty slots first
    assert_eq!(&b[304..320], &[5; 16]); // the most recent last
    assert_eq!(b[352], 1);
    assert_eq!(b[353], 0);
    assert_eq!(&b[354..362], &1234u64.to_be_bytes());
    assert_eq!(*ChainRecord::parse(&b).unwrap().to_bytes(), b);
    let mut x = b;
    x[64] = 1; // a used slot before an empty one
    assert_eq!(ChainRecord::parse(&x).err(), Some(WireError::Order));
    let mut x = b;
    x[0..32].copy_from_slice(&[0; 32]);
    assert_eq!(ChainRecord::parse(&x).err(), Some(WireError::Range));
    let mut x = b;
    x[353] = 2;
    assert_eq!(ChainRecord::parse(&x).err(), Some(WireError::Range));
    let mut x = b;
    x[354] = 0x80;
    assert_eq!(ChainRecord::parse(&x).err(), Some(WireError::Range));
    assert!(ChainRecord::new(&[0; 32]).is_err());
    // 17 pushes: the oldest falls out, the order stays.
    let mut c = ChainRecord::new(&[1; 32]).unwrap();
    for i in 1..=17u8 {
        c.push_history(&[i; 16]).unwrap();
    }
    assert_eq!(c.history[0], [2; 16]);
    assert_eq!(c.history[15], [17; 16]);
    assert!(c.push_history(&[0; 16]).is_err());
}

fn pair(peer: u8) -> PairRecord {
    let mut name = [0u8; 32];
    name[..5].copy_from_slice("Marco".as_bytes());
    PairRecord {
        peer_pub: [peer; 32],
        name,
        opens: chain(peer),
        answers: chain(peer.wrapping_add(50)),
        screen: Screen::Ask,
        control: Control::Ask,
        limit: Limit::Minutes30,
        while_used: false,
    }
}

#[test]
fn pair_record() {
    let p = pair(10);
    let b = *p.to_bytes();
    assert_eq!(&b[0..32], &[10; 32]);
    assert_eq!(&b[64..96], &[10; 32]);
    assert_eq!(&b[426..458], &[60; 32]);
    assert_eq!((b[788], b[789], b[790], b[791]), (1, 1, 0, 0));
    assert_eq!(*PairRecord::parse(&b).unwrap().to_bytes(), b);
    let mut x = b;
    x[789] = 2; // without confirmation
    assert_eq!(PairRecord::parse(&x).unwrap().control, Control::Unattended);
    x[789] = 3;
    assert!(PairRecord::parse(&x).is_err());
    // Byte 790: the limit, 0 to 4; byte 791: bit 0 only.
    for (control, limit, flags, ok) in [
        (0u8, 0u8, 0u8, true),
        (0, 1, 0, false), // never: 30 minutes only
        (0, 0, 1, false), // never: bit 0 zero
        (1, 4, 0, true),
        (1, 3, 1, false), // ask: bit 0 zero
        (1, 5, 0, false), // no limit 5
        (2, 4, 1, true),
        (2, 0, 0, true),
        (2, 2, 2, false), // a reserved bit
        (2, 2, 0x80, false),
    ] {
        let mut x = b;
        x[789] = control;
        x[790] = limit;
        x[791] = flags;
        let r = PairRecord::parse(&x);
        assert_eq!(r.is_ok(), ok, "{control} {limit} {flags}");
        if let Ok(r) = r {
            assert_eq!(*r.to_bytes(), x);
            assert!(r.permissions().canonical());
        }
    }
    let mut q = pair(3);
    let ask_used = Permissions {
        while_used: true,
        ..Permissions::PAIRED
    };
    assert!(q.set_permissions(&ask_used).is_err());
    assert_eq!(q.permissions(), Permissions::PAIRED);
    let free = Permissions {
        screen: Screen::Always,
        control: Control::Unattended,
        limit: Limit::Unlimited,
        while_used: true,
    };
    q.set_permissions(&free).unwrap();
    assert_eq!(
        PairRecord::parse(&q.to_bytes()).unwrap().permissions(),
        free
    );
    for v in 0..=255u8 {
        assert_eq!(
            Limit::from_level(v).map(Limit::level),
            (v <= 4).then_some(v)
        );
    }
    let mut x = b;
    x[788] = 3;
    assert!(PairRecord::parse(&x).is_err());
    let mut x = b;
    x[40] = 0xFF; // not UTF-8
    assert!(PairRecord::parse(&x).is_err());
    let mut x = b;
    x[40] = b'x'; // a byte after the end of the name
    assert!(PairRecord::parse(&x).is_err());
    let mut x = b;
    x[..32].copy_from_slice(&[0; 32]);
    assert!(PairRecord::parse(&x).is_err());
    let mut s = [0u8; 32];
    s[..6].copy_from_slice("Andr\u{e9}".as_bytes());
    let mut q = pair(1);
    q.name = s;
    assert!(PairRecord::parse(&q.to_bytes()).is_ok());
}

#[test]
fn settings() {
    let d = Settings::default();
    let b = d.to_bytes();
    assert_eq!(b[0], 4);
    assert_eq!(b[1], 0b11010);
    assert_eq!(Settings::parse(&b).unwrap(), d);
    assert!(!d.unattended);
    let u = Settings {
        unattended: true,
        ..d.clone()
    };
    let ub = u.to_bytes();
    assert_eq!(ub[1], 0b11_1010);
    assert_eq!(Settings::parse(&ub).unwrap(), u);
    let mut s = d.clone();
    s.interface_count = 2;
    s.interfaces[0][..4].copy_from_slice(b"wg0\0");
    s.interfaces[1][..15].copy_from_slice(b"tun-abcdefghijk");
    let b = s.to_bytes();
    assert_eq!(Settings::parse(&b).unwrap(), s);
    let bad = |f: &dyn Fn(&mut [u8; 136])| {
        let mut x = b;
        f(&mut x);
        assert!(Settings::parse(&x).is_err());
    };
    bad(&|x| x[0] = 0);
    bad(&|x| x[0] = 17);
    bad(&|x| x[1] = 0x40);
    bad(&|x| x[1] = 0x80);
    bad(&|x| x[2] = 9);
    bad(&|x| x[3] = 1);
    bad(&|x| x[2] = 1); // second name used but not counted
    bad(&|x| x[8] = b'/');
    bad(&|x| x[8] = b':'); // Linux refuses ':' too (dev_valid_name)
    bad(&|x| x[8] = b' ');
    bad(&|x| x[8] = 0x7F);
    bad(&|x| x[8..11].copy_from_slice(b".\0\0")); // "."
    bad(&|x| x[8..11].copy_from_slice(b"..\0")); // ".."
    bad(&|x| x[8] = 0); // empty name counted
    bad(&|x| x[24 + 15] = b'x'); // 16 bytes without NUL
    bad(&|x| x[10] = 0xC3);
}

#[test]
fn image_order_and_parts() {
    let dev = [0xD0u8; 40];
    let st = Settings::default();
    let w1 = [1u8; WFAS_PAIR_LEN];
    let w2 = [2u8; WFAS_PAIR_LEN];
    let (p1, p2) = (pair(3), pair(9));
    let mut img = vec![0u8; image_len(2).unwrap()];
    write_image(&mut img, &dev, &st, &[(&w1, &p1), (&w2, &p2)]).unwrap();
    let i = Image::parse(&img).unwrap();
    assert_eq!(i.pair_count(), 2);
    assert_eq!(i.device_record().unwrap(), &dev);
    assert_eq!(i.settings(), &st);
    let first = i.pair(0).unwrap();
    assert_eq!(first.wfas, &w1);
    assert_eq!(first.wfss.peer_pub, [3; 32]);
    assert_eq!(i.pair(1).unwrap().wfss.peer_pub, [9; 32]);
    assert!(i.pair(2).is_err());
    // Out of order, or twice the same peer: refused when written and read.
    assert_eq!(
        write_image(&mut img, &dev, &st, &[(&w2, &p2), (&w1, &p1)]),
        Err(WireError::Order)
    );
    assert_eq!(
        write_image(&mut img, &dev, &st, &[(&w1, &p1), (&w1, &p1)]),
        Err(WireError::Order)
    );
    let mut sw = vec![0u8; image_len(2).unwrap()];
    write_image(&mut sw, &dev, &st, &[(&w1, &p1), (&w2, &p2)]).unwrap();
    let a = IMAGE_HEAD_LEN;
    let b = a + 1212;
    let tmp: Vec<u8> = sw[a..b].to_vec();
    sw.copy_within(b..b + 1212, a);
    sw[b..b + 1212].copy_from_slice(&tmp);
    assert_eq!(Image::parse(&sw).err(), Some(WireError::Order));
    // Length must match the count.
    assert!(Image::parse(&img[..img.len() - 1]).is_err());
    let mut wrong = img.clone();
    wrong[176] = 3;
    assert!(Image::parse(&wrong).is_err());
    let mut empty = vec![0u8; image_len(0).unwrap()];
    write_image(&mut empty, &dev, &st, &[]).unwrap();
    assert_eq!(Image::parse(&empty).unwrap().pair_count(), 0);
}

#[test]
fn archive_file_and_key_file() {
    let h = ArchiveHeader {
        salt: [7; 32],
        image_len: 177 + 1212,
    };
    let hb = h.to_bytes().unwrap();
    assert_eq!(&hb[..8], b"WFSSARCH");
    assert_eq!(hb[8], 1);
    assert!(hb[9..16].iter().all(|&x| x == 0));
    assert_eq!(&hb[48..52], &1389u32.to_be_bytes());
    let mut file = hb.to_vec();
    file.extend(std::iter::repeat_n(0xCC, 1389));
    file.extend([0xEE; 16]);
    let f = ArchiveHeader::split(&file).unwrap();
    assert_eq!(f.header, h);
    assert_eq!(f.aad, &hb);
    assert_eq!(f.ciphertext.len(), 1389);
    assert_eq!(f.tag, &[0xEE; 16]);
    assert!(ArchiveHeader::split(&file[..file.len() - 1]).is_err());
    let mut more = file.clone();
    more.push(0);
    assert!(ArchiveHeader::split(&more).is_err());
    let mut bad = file.clone();
    bad[8] = 2;
    assert!(ArchiveHeader::split(&bad).is_err());
    let mut bad = file;
    bad[12] = 1;
    assert!(ArchiveHeader::split(&bad).is_err());
    assert!(
        ArchiveHeader {
            salt: [0; 32],
            image_len: 178
        }
        .to_bytes()
        .is_err()
    );
    assert!(
        ArchiveHeader {
            salt: [0; 32],
            image_len: 177 + 1212 * 65
        }
        .to_bytes()
        .is_err()
    );
    let k = KeyFile {
        iv: [1; 12],
        ciphertext: [2; 32],
        tag: [3; 16],
    };
    let kb = k.to_bytes();
    assert_eq!(&kb[..8], b"WFSSKEY1");
    assert_eq!(KeyFile::parse(&kb).unwrap().to_bytes(), kb);
}
