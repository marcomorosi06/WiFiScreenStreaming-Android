// Kani proofs of the parsers: for every input of the exact length, parsing
// never panics, and a value that parses serializes back to the same bytes
// (the pair record: to bytes that parse to the same bytes); the history push
// keeps a record valid; the audio datagram formula never overflows; the
// archive header and the empty image never panic; the checks before the
// decoder (24.5) never panic on a short frame, their NAL units cover what
// splits, and the level that T gives its encoder is one that R accepts for
// those sizes. Run with `cargo kani -p wfss-wire` (README.md).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

use crate::chain::{CHAIN_LEN, ChainRecord};
use crate::hs::{
    Audio, CHALLENGE_LEN, Challenge, HELLO_LEN, Hello, INIT_LEN, Init, InitPayload, PAYLOAD_LEN,
    REFUSE_LEN, RESP_LEN, Refuse, Resp, RespPayload,
};
use crate::store::{
    ArchiveHeader, IMAGE_HEAD_LEN, Image, KEY_FILE_LEN, KeyFile, PAIR_LEN, PairRecord,
    SETTINGS_LEN, Settings,
};
use crate::video::{
    Expect, H264, H265, InForce, Nals, Pps264, Sps264, Sps265, Vps265, check_frame, check_keyframe,
    level_264, level_265,
};

#[kani::proof]
fn hello_round_trip() {
    let b: [u8; HELLO_LEN] = kani::any();
    if let Ok(h) = Hello::parse(&b) {
        assert!(h.to_bytes() == b);
    }
}

#[kani::proof]
fn challenge_round_trip() {
    let b: [u8; CHALLENGE_LEN] = kani::any();
    if let Ok(c) = Challenge::parse(&b) {
        assert!(c.to_bytes() == b);
    }
}

#[kani::proof]
fn init_round_trip() {
    let b: [u8; INIT_LEN] = kani::any();
    if let Ok(i) = Init::parse(&b) {
        assert!(i.to_bytes() == b);
    }
}

#[kani::proof]
fn resp_round_trip() {
    let b: [u8; RESP_LEN] = kani::any();
    if let Ok(r) = Resp::parse(&b) {
        assert!(r.to_bytes() == b);
    }
}

#[kani::proof]
fn refuse_round_trip() {
    let b: [u8; REFUSE_LEN] = kani::any();
    if let Ok(r) = Refuse::parse(&b) {
        assert!(r.to_bytes() == b);
    }
}

#[kani::proof]
fn init_payload_round_trip() {
    let b: [u8; PAYLOAD_LEN] = kani::any();
    if let Ok(p) = InitPayload::parse(&b) {
        assert!(*p.to_bytes() == b);
        assert!(p.media_index != 0 && p.media_port != 0);
        assert!(p.flows.video || (p.flows.audio && !p.flows.control));
    }
}

#[kani::proof]
fn resp_payload_round_trip() {
    let b: [u8; PAYLOAD_LEN] = kani::any();
    if let Ok(p) = RespPayload::parse(&b) {
        assert!(*p.to_bytes() == b);
        assert!(p.t_max <= crate::hs::T_MAX_LIMIT);
        assert!(p.session.is_some() == p.outcome.starts_session());
        if let Some(s) = p.session {
            assert!(s.flows.video || !s.flows.control);
            assert!(s.local_port != 0);
        }
    }
}

#[kani::proof]
#[kani::unwind(20)]
fn chain_round_trip_and_push() {
    let b: [u8; CHAIN_LEN] = kani::any();
    if let Ok(mut c) = ChainRecord::parse(&b) {
        assert!(*c.to_bytes() == b);
        let fp: [u8; 16] = kani::any();
        if c.push_history(&fp).is_ok() {
            assert!(ChainRecord::parse(&c.to_bytes()).is_ok());
        }
    }
}

#[kani::proof]
#[kani::unwind(40)]
fn pair_record_canonical() {
    let b: [u8; PAIR_LEN] = kani::any();
    if let Ok(p) = PairRecord::parse(&b) {
        // One state, one record: what parses is written back byte for
        // byte, and its permissions are canonical (section 6.5).
        assert!(*p.to_bytes() == b);
        assert!(p.permissions().canonical());
    }
}

#[kani::proof]
#[kani::unwind(20)]
fn settings_round_trip() {
    let b: [u8; SETTINGS_LEN] = kani::any();
    if let Ok(s) = Settings::parse(&b) {
        assert!(s.to_bytes() == b);
    }
}

#[kani::proof]
fn key_file_round_trip() {
    let b: [u8; KEY_FILE_LEN] = kani::any();
    if let Ok(k) = KeyFile::parse(&b) {
        assert!(k.to_bytes() == b);
    }
}

#[kani::proof]
fn audio_formula() {
    let bitrate: u32 = kani::any();
    let ms: u8 = kani::any();
    let _ = Audio::datagram_for(bitrate, ms);
}

#[kani::proof]
fn archive_header_short() {
    let b: [u8; 80] = kani::any();
    let _ = ArchiveHeader::split(&b);
}

#[kani::proof]
#[kani::unwind(20)]
fn image_empty() {
    let b: [u8; IMAGE_HEAD_LEN] = kani::any();
    if let Ok(img) = Image::parse(&b) {
        assert!(img.pair_count() == 0);
        assert!(img.pair(0).is_err());
    }
}

#[kani::proof]
#[kani::unwind(14)]
fn video_short_frames_never_panic() {
    let b: [u8; 12] = kani::any();
    let codec: bool = kani::any();
    let e = Expect {
        codec: if codec { H265 } else { H264 },
        width: 64,
        height: 64,
        fps: 30,
    };
    let _ = check_keyframe(&e, &b);
    let _ = check_frame(&e, &InForce { top_layer: 1 }, kani::any(), &b);
}

#[kani::proof]
#[kani::unwind(14)]
fn video_nal_units_cover_the_stream() {
    let b: [u8; 12] = kani::any();
    let mut covered = 0usize;
    let mut whole = true;
    for item in Nals::new(&b) {
        match item {
            Ok((sc, n)) => {
                assert!(sc == 3 || sc == 4);
                assert!(!n.is_empty() && n.last() != Some(&0));
                covered += sc + n.len();
            }
            Err(_) => {
                whole = false;
                break;
            }
        }
    }
    assert!(!whole || covered == b.len());
}

#[kani::proof]
#[kani::unwind(40)]
fn video_parameter_sets_never_panic() {
    let b: [u8; 10] = kani::any();
    let _ = Sps264::parse(&b);
    let _ = Pps264::parse(&b);
    let _ = Vps265::parse(&b);
    let _ = Sps265::parse(&b);
}

#[kani::proof]
#[kani::unwind(22)]
fn video_levels_for_the_encoder_are_valid() {
    let w: u16 = kani::any();
    let h: u16 = kani::any();
    let fps: u16 = kani::any();
    kani::assume(w >= 16 && w <= 8192 && h >= 16 && h <= 8192 && fps >= 1 && fps <= 144);
    let l = level_264(u32::from(w).div_ceil(16), u32::from(h).div_ceil(16), fps);
    assert!(
        [
            10, 11, 12, 13, 20, 21, 22, 30, 31, 32, 40, 41, 42, 50, 51, 52, 60, 61, 62
        ]
        .contains(&l)
    );
    let l = level_265(u32::from(w), u32::from(h), fps);
    assert!([30, 60, 63, 90, 93, 120, 123, 150, 153, 156, 180, 183, 186].contains(&l));
}

#[kani::proof]
#[kani::unwind(8)]
fn commands_never_panic_and_are_written_again() {
    let t: u8 = kani::any();
    let b: [u8; 5] = kani::any();
    let n: usize = kani::any();
    kani::assume(n <= 5);
    let body = b.get(..n).unwrap_or(&[]);
    if let Ok(c) = crate::cmd::parse(t, body) {
        let mut out = [0u8; crate::cmd::COMMAND_MAX];
        let w = c.write(&mut out);
        assert!(w.is_ok_and(|w| out.get(..w) == Some(body)));
        assert_eq!(c.ty(), t);
    }
}

#[kani::proof]
#[kani::unwind(12)]
fn the_class_of_every_character() {
    let c: char = kani::any();
    let k = crate::text::class(c);
    if c == '\t' || c == '\n' || c == '\u{200c}' || c == '\u{200d}' {
        assert!(k == crate::text::Class::Allowed);
    }
    if ('\u{e000}'..='\u{f8ff}').contains(&c) || ('\u{202a}'..='\u{202e}').contains(&c) {
        assert!(k == crate::text::Class::Danger);
    }
}
