// Tests of the records of the control channel in clear (sections 18 and 19
// of the specification): every frame there and back in its
// direction; the fullest records of 19.2 (the frames a rule wants fit);
// every rule of 19.1 and 19.2 that closes with BYE 4, one at a time; the
// limits of every field of part 3 at their edges;
// and, on random plaintexts, that what the parser accepts the writer writes
// again byte for byte.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    missing_docs,
    reason = "test code"
)]

use wfss_wire::WireError;
use wfss_wire::ctl::{
    AudioParams, Config, Dir, Frame, KeyBytes, PLAIN_LEN, Prefs, RecordWriter, Request, State,
    parse, ty,
};

fn record(dir: Dir, frames: &[Frame<'_>]) -> [u8; PLAIN_LEN] {
    let mut w = RecordWriter::new(dir);
    for f in frames {
        w.push(f).unwrap();
    }
    *w.finish().unwrap()
}

fn frames(dir: Dir, pt: &[u8; PLAIN_LEN]) -> Vec<Frame<'_>> {
    parse(dir, pt).unwrap().collect()
}

/// A plaintext written by hand: raw frames, then zeros.
fn raw(parts: &[&[u8]]) -> [u8; PLAIN_LEN] {
    let mut pt = [0u8; PLAIN_LEN];
    let mut at = 0;
    for p in parts {
        pt[at..at + p.len()].copy_from_slice(p);
        at += p.len();
    }
    pt
}

fn err(dir: Dir, pt: &[u8; PLAIN_LEN]) -> WireError {
    parse(dir, pt).err().unwrap()
}

const CONFIG: Config = Config {
    configuration: 3,
    codec: 1,
    width: 1920,
    height: 1080,
    rotation: 0,
    fps: 30,
};
const STATE: State = State {
    video_bitrate: 4_000_000,
    fps: 30,
    scale: 100,
    flags: 0b101,
    width: 1920,
    height: 1080,
    bandwidth: 20_000_000,
    audio_bitrate: 128_000,
    loss: 12,
    rtt: 35,
};
const NONE: Request = Request {
    mode: 0,
    fixed: 0,
    min: 0,
    max: 0,
};
const PREFS: Prefs = Prefs {
    profile: 2,
    scale: Request {
        mode: 1,
        fixed: 0,
        min: 50,
        max: 100,
    },
    fps: Request {
        mode: 2,
        fixed: 60,
        min: 0,
        max: 0,
    },
    bitrate: NONE,
    audio_bitrate: 96_000,
};
const AUDIO: AudioParams = AudioParams {
    epoch: 7,
    channels: 2,
    frame_ms: 10,
    bitrate: 128_000,
    a: 216,
    a_group: 348,
};

#[test]
fn every_frame_there_and_back() {
    let group = [0x5A; 100];
    let key = [0x11; 32];
    let piece = [0x22; 220];
    let last_t = [0x33; 68];
    let t1 = record(
        Dir::T,
        &[
            Frame::ControlState { state: 1, epoch: 9 },
            Frame::Ping([1, 2, 3, 4]),
            Frame::RekeyPart {
                phase: 2,
                piece: 5,
                pieces: 6,
                data: &last_t,
            },
            Frame::EntryKeyAck([7; 8]),
            Frame::ViewState(1),
            Frame::Path(1),
        ],
    );
    let t2 = record(
        Dir::T,
        &[
            Frame::Group(&group),
            Frame::Config(CONFIG),
            Frame::AudioParams(AUDIO),
        ],
    );
    let t3 = record(
        Dir::T,
        &[
            Frame::EntryKey(KeyBytes(&key)),
            Frame::Prefs(PREFS),
            Frame::State(STATE),
            Frame::Clock {
                video: u64::MAX,
                audio: 1,
            },
        ],
    );
    let text = [b'a'; 220];
    let r1 = record(
        Dir::R,
        &[
            Frame::ControlAck(9),
            Frame::Pong([1, 2, 3, 4]),
            Frame::RekeyPart {
                phase: 1,
                piece: 0,
                pieces: 6,
                data: &piece,
            },
        ],
    );
    let r2 = record(
        Dir::R,
        &[
            Frame::EntryKeyAck([8; 8]),
            Frame::AudioAck(7),
            Frame::GroupAck { group: 1, epoch: 2 },
            Frame::ControlRelease,
            Frame::ControlRequest,
            Frame::EntryKey(KeyBytes(&key)),
            Frame::Prefs(PREFS),
            Frame::Command {
                ty: 0x01,
                body: &[0, 1, 2, 3],
            },
            Frame::Command {
                ty: 0x03,
                body: &[1, 1],
            },
            Frame::Command {
                ty: 0x01,
                body: &[9, 9, 9, 9],
            },
            Frame::Command {
                ty: 0x07,
                body: &[],
            },
        ],
    );
    let r3 = record(
        Dir::R,
        &[Frame::Command {
            ty: ty::TEXT,
            body: &[[1u8].as_slice(), &text].concat(),
        }],
    );
    for (dir, pt, n) in [
        (Dir::T, t1, 6),
        (Dir::T, t2, 3),
        (Dir::T, t3, 4),
        (Dir::R, r1, 3),
        (Dir::R, r2, 11),
        (Dir::R, r3, 1),
    ] {
        let got = frames(dir, &pt);
        assert_eq!(got.len(), n);
        // Written again from what was read: the same bytes.
        assert_eq!(record(dir, &got), pt);
    }
    assert_eq!(frames(Dir::T, &t2)[1], Frame::Config(CONFIG));
    assert_eq!(frames(Dir::T, &t3)[2], Frame::State(STATE));
    // A record of PADDING only.
    assert_eq!(frames(Dir::R, &[0; PLAIN_LEN]).len(), 0);
    // BYE alone, and FORGET before BYE 8.
    for (dir, fs) in [
        (Dir::R, vec![Frame::Bye(0)]),
        (Dir::T, vec![Frame::Bye(5)]),
        (Dir::T, vec![Frame::Forget, Frame::Bye(8)]),
        (Dir::R, vec![Frame::Forget, Frame::Bye(8)]),
    ] {
        let pt = record(dir, &fs);
        assert_eq!(frames(dir, &pt), fs);
    }
}

#[test]
fn the_fullest_records_fit() {
    // The frames a rule wants in a record, all in one.
    let piece = [0u8; 220];
    let mut w = RecordWriter::new(Dir::T);
    w.push(&Frame::ControlState { state: 6, epoch: 1 }).unwrap();
    w.push(&Frame::Ping([9; 4])).unwrap();
    w.push(&Frame::RekeyPart {
        phase: 2,
        piece: 0,
        pieces: 6,
        data: &piece,
    })
    .unwrap();
    assert_eq!(w.free(), 240 - 236);
    assert_eq!(w.push(&Frame::ViewState(1)), Ok(()), "3 bytes still fit");
    assert_eq!(
        w.push(&Frame::Path(0)),
        Err(WireError::Length),
        "one byte left"
    );
    let mut w = RecordWriter::new(Dir::R);
    w.push(&Frame::ControlAck(1)).unwrap();
    w.push(&Frame::Pong([9; 4])).unwrap();
    w.push(&Frame::RekeyPart {
        phase: 1,
        piece: 3,
        pieces: 6,
        data: &piece,
    })
    .unwrap();
    assert_eq!(w.free(), 240 - 235);
    w.push(&Frame::Command {
        ty: 0x07,
        body: &[],
    })
    .unwrap();
    assert_eq!(w.free(), 3, "RELEASE_ALL fits");
}

#[test]
fn types_directions_lengths_and_padding() {
    // Unknown types, `20` among them.
    for t in [0x09u8, 0x20, 0x36, 0x7F, 0xFF] {
        assert_eq!(err(Dir::R, &raw(&[&[t, 0]])), WireError::Header, "{t:#x}");
        assert_eq!(err(Dir::T, &raw(&[&[t, 0]])), WireError::Header, "{t:#x}");
    }
    // The wrong direction.
    let wrong: [(Dir, &[u8]); 8] = [
        (Dir::R, &[ty::PING, 4, 1, 2, 3, 4]),
        (Dir::T, &[ty::PONG, 4, 1, 2, 3, 4]),
        (Dir::R, &[ty::VIEW_STATE, 1, 1]),
        (Dir::T, &[0x01, 4, 0, 0, 0, 0]),
        (Dir::T, &[ty::CONTROL_REQUEST, 0]),
        (Dir::R, &[ty::CONTROL_STATE, 3, 1, 0, 1]),
        (Dir::T, &[ty::AUDIO_ACK, 1, 0]),
        (Dir::T, &[ty::GROUP_ACK, 8, 0, 0, 0, 1, 0, 0, 0, 1]),
    ];
    for (dir, f) in wrong {
        assert_eq!(err(dir, &raw(&[f])), WireError::Header, "{f:?}");
    }
    // A length other than that of the type.
    assert_eq!(
        err(Dir::T, &raw(&[&[ty::PING, 3, 1, 2, 3]])),
        WireError::Length
    );
    assert_eq!(err(Dir::T, &raw(&[&[ty::CONFIG, 8]])), WireError::Length);
    assert_eq!(
        err(Dir::R, &raw(&[&[ty::FORGET, 1, 0], &[ty::BYE, 1, 8]])),
        WireError::Length
    );
    assert_eq!(
        err(Dir::R, &raw(&[&[ty::TEXT, 1, 1]])),
        WireError::Length,
        "TEXT with no byte"
    );
    let mut long = vec![ty::TEXT, 222, 1];
    long.extend([b'a'; 221]);
    assert_eq!(
        err(Dir::R, &raw(&[&long])),
        WireError::Length,
        "TEXT of 221 bytes"
    );
    // A frame past the end of the record.
    let mut pt = [0u8; PLAIN_LEN];
    pt[0] = 0x07;
    pt[1] = 0;
    pt[2] = ty::GROUP_ACK;
    pt[3] = 240;
    assert_eq!(err(Dir::R, &pt), WireError::Length);
    let mut pt = [0u8; PLAIN_LEN];
    for i in 0..119 {
        pt[2 * i] = 0x07;
    }
    pt[238] = 0x07;
    pt[239] = 0;
    assert!(
        parse(Dir::R, &pt).is_ok(),
        "120 RELEASE_ALL fill it exactly"
    );
    pt[238] = 0;
    pt[239] = 0x07;
    assert_eq!(
        err(Dir::R, &pt),
        WireError::Reserved,
        "a lone byte after PADDING"
    );
    let mut pt = [0u8; PLAIN_LEN];
    for i in 0..119 {
        pt[2 * i] = 0x07;
    }
    pt[238] = 0x08;
    pt[239] = 1;
    assert_eq!(err(Dir::R, &pt), WireError::Length, "a frame past the end");
    // Padding that is not zero.
    let mut pt = raw(&[&[ty::PING, 4, 1, 2, 3, 4]]);
    pt[200] = 1;
    assert_eq!(err(Dir::T, &pt), WireError::Reserved);
}

#[test]
fn order_duplicates_and_bye() {
    let ping: &[u8] = &[ty::PING, 4, 1, 2, 3, 4];
    let cs: &[u8] = &[ty::CONTROL_STATE, 3, 1, 0, 1];
    let view: &[u8] = &[ty::VIEW_STATE, 1, 1];
    let bye: &[u8] = &[ty::BYE, 1, 0];
    assert!(parse(Dir::T, &raw(&[cs, ping, view])).is_ok());
    assert_eq!(
        err(Dir::T, &raw(&[ping, cs])),
        WireError::Order,
        "out of order"
    );
    assert_eq!(err(Dir::T, &raw(&[ping, ping])), WireError::Order, "twice");
    let ack: &[u8] = &[ty::CONTROL_ACK, 2, 0, 1];
    let answer: &[u8] = &[ty::PONG, 4, 1, 2, 3, 4];
    let prefs = {
        let mut v = vec![ty::PREFS, 44];
        v.extend([0u8; 44]);
        v
    };
    let abs: &[u8] = &[0x01, 4, 0, 0, 0, 0];
    let key: &[u8] = &[0x05, 3, 0, 4, 1];
    assert!(
        parse(Dir::R, &raw(&[ack, answer, &prefs, abs, key, abs, key])).is_ok(),
        "commands repeat"
    );
    assert_eq!(err(Dir::R, &raw(&[answer, ack])), WireError::Order);
    assert_eq!(
        err(Dir::R, &raw(&[abs, &prefs])),
        WireError::Order,
        "a frame after the commands"
    );
    // The record with BYE: BYE alone, or FORGET and BYE 8.
    assert_eq!(err(Dir::T, &raw(&[ping, bye])), WireError::Order);
    assert_eq!(err(Dir::T, &raw(&[bye, ping])), WireError::Order);
    assert_eq!(
        err(Dir::T, &raw(&[&[ty::BYE, 1, 8]])),
        WireError::Order,
        "BYE 8 without FORGET"
    );
    assert_eq!(
        err(Dir::T, &raw(&[&[ty::FORGET, 0], bye])),
        WireError::Order,
        "FORGET before BYE 0"
    );
    assert_eq!(
        err(Dir::T, &raw(&[&[ty::FORGET, 0]])),
        WireError::Order,
        "FORGET alone"
    );
    assert_eq!(
        err(Dir::T, &raw(&[&[ty::FORGET, 0], &[ty::BYE, 1, 8], ping])),
        WireError::Order
    );
    assert_eq!(
        err(Dir::T, &raw(&[ping, &[ty::FORGET, 0], &[ty::BYE, 1, 8]])),
        WireError::Order
    );
    // The writer refuses the same.
    let mut w = RecordWriter::new(Dir::T);
    w.push(&Frame::Ping([1; 4])).unwrap();
    assert_eq!(
        w.push(&Frame::ControlState { state: 0, epoch: 0 }),
        Err(WireError::Order)
    );
    assert_eq!(w.push(&Frame::Ping([2; 4])), Err(WireError::Order));
    assert_eq!(w.push(&Frame::Bye(0)), Err(WireError::Order));
    let mut w = RecordWriter::new(Dir::R);
    w.push(&Frame::Forget).unwrap();
    assert!(w.finish().is_err(), "FORGET without its BYE 8");
}

fn one(dir: Dir, t: u8, body: &[u8]) -> Result<(), WireError> {
    let mut f = vec![t, u8::try_from(body.len()).unwrap()];
    f.extend_from_slice(body);
    parse(dir, &raw(&[&f])).map(|_| ())
}

fn config_bytes(codec: u8, w: u16, h: u16, rot: u8) -> Vec<u8> {
    let mut b = vec![1, codec];
    b.extend(w.to_be_bytes());
    b.extend(h.to_be_bytes());
    b.push(rot);
    b.extend(30u16.to_be_bytes());
    b
}

#[test]
fn limits_of_the_fields() {
    let range = Err(WireError::Range);
    // CONFIG.
    assert_eq!(
        one(Dir::T, ty::CONFIG, &config_bytes(2, 16, 8192, 3)),
        Ok(())
    );
    assert_eq!(
        one(Dir::T, ty::CONFIG, &config_bytes(0, 1920, 1080, 0)),
        range
    );
    assert_eq!(
        one(Dir::T, ty::CONFIG, &config_bytes(3, 1920, 1080, 0)),
        range
    );
    assert_eq!(
        one(Dir::T, ty::CONFIG, &config_bytes(1, 15, 1080, 0)),
        range
    );
    assert_eq!(
        one(Dir::T, ty::CONFIG, &config_bytes(1, 1920, 8193, 0)),
        range
    );
    assert_eq!(
        one(Dir::T, ty::CONFIG, &config_bytes(1, 1920, 1080, 4)),
        range
    );
    assert_eq!(
        one(Dir::T, ty::CONFIG, &config_bytes(1, 6000, 6000, 0)),
        Ok(()),
        "36,000,000 pixels"
    );
    assert_eq!(
        one(Dir::T, ty::CONFIG, &config_bytes(1, 6000, 6001, 0)),
        range
    );
    // STATE.
    let state = |scale: u8, flags: u8, loss: u16| {
        let mut b = vec![0; 24];
        b[6] = scale;
        b[7] = flags;
        b[20..22].copy_from_slice(&loss.to_be_bytes());
        one(Dir::T, ty::STATE, &b)
    };
    assert_eq!(state(10, 7, 1000), Ok(()));
    assert_eq!(state(100, 0, 0), Ok(()));
    assert_eq!(state(9, 0, 0), range);
    assert_eq!(state(101, 0, 0), range);
    assert_eq!(state(50, 8, 0), range);
    assert_eq!(state(50, 0, 1001), range);
    // PREFS.
    let prefs = |profile: u8, q: [u32; 4], audio: u32| {
        let mut b = vec![profile];
        b.push(u8::try_from(q[0]).unwrap());
        for v in &q[1..] {
            b.extend(v.to_be_bytes());
        }
        b.extend([0u8; 26]);
        b.extend(audio.to_be_bytes());
        one(Dir::R, ty::PREFS, &b)
    };
    assert_eq!(
        prefs(3, [1, 0, 10, 0], 256_000),
        Ok(()),
        "maximum 0: no ceiling"
    );
    assert_eq!(prefs(0, [1, 0, 10, 10], 0), Ok(()));
    assert_eq!(prefs(0, [2, 77, 0, 0], 0), Ok(()));
    assert_eq!(prefs(4, [0, 0, 0, 0], 0), range);
    assert_eq!(prefs(0, [3, 0, 0, 0], 0), range);
    assert_eq!(prefs(0, [0, 1, 0, 0], 0), range);
    assert_eq!(prefs(0, [1, 5, 0, 0], 0), range);
    assert_eq!(prefs(0, [1, 0, 11, 10], 0), range);
    assert_eq!(prefs(0, [2, 7, 1, 0], 0), range);
    assert_eq!(prefs(0, [0, 0, 0, 0], 100_000), range);
    // AUDIO_PARAMS: A and A multicast exact.
    let audio = |ch: u8, ms: u8, res: u8, br: u32, a: u16, ag: u16| {
        let mut b = vec![0, ch, ms, res];
        b.extend(br.to_be_bytes());
        b.extend(a.to_be_bytes());
        b.extend(ag.to_be_bytes());
        one(Dir::T, ty::AUDIO_PARAMS, &b)
    };
    assert_eq!(audio(2, 10, 0, 128_000, 216, 348), Ok(()));
    assert_eq!(audio(1, 20, 0, 256_000, 696, 828), Ok(()));
    assert_eq!(
        audio(1, 10, 0, 64_000, 136, 268),
        Ok(()),
        "the smallest A and A multicast"
    );
    assert_eq!(audio(3, 10, 0, 128_000, 216, 348), range);
    assert_eq!(audio(2, 15, 0, 128_000, 296, 428), range);
    assert_eq!(audio(2, 10, 1, 128_000, 216, 348), Err(WireError::Reserved));
    assert_eq!(audio(2, 10, 0, 100_000, 181, 313), range);
    assert_eq!(audio(2, 10, 0, 128_000, 217, 348), range);
    assert_eq!(audio(2, 10, 0, 128_000, 216, 349), range);
    // REKEY_PART: the phase of the sender, 6 canonical pieces.
    let rekey = |dir: Dir, phase: u8, piece: u8, pieces: u8, n: usize| {
        let mut b = vec![phase, piece, pieces];
        b.extend(vec![0xAB; n]);
        one(dir, ty::REKEY_PART, &b)
    };
    assert_eq!(rekey(Dir::R, 1, 0, 6, 220), Ok(()));
    assert_eq!(rekey(Dir::R, 1, 5, 6, 164), Ok(()));
    assert_eq!(rekey(Dir::T, 2, 5, 6, 68), Ok(()));
    assert_eq!(rekey(Dir::R, 2, 0, 6, 220), range, "the phase of T from R");
    assert_eq!(rekey(Dir::T, 1, 0, 6, 220), range);
    assert_eq!(rekey(Dir::R, 1, 0, 5, 220), range);
    assert_eq!(rekey(Dir::R, 1, 6, 6, 164), range, "a seventh piece");
    assert_eq!(
        rekey(Dir::R, 1, 0, 6, 164),
        Err(WireError::Length),
        "a short piece before the last"
    );
    assert_eq!(
        rekey(Dir::R, 1, 5, 6, 68),
        Err(WireError::Length),
        "the last of T from R"
    );
    assert_eq!(rekey(Dir::R, 1, 0, 6, 0), Err(WireError::Length));
    // The enumerations.
    assert_eq!(one(Dir::T, ty::VIEW_STATE, &[2]), Ok(()));
    assert_eq!(one(Dir::T, ty::VIEW_STATE, &[3]), range);
    assert_eq!(one(Dir::T, ty::PATH, &[1]), Ok(()));
    assert_eq!(one(Dir::T, ty::PATH, &[2]), range);
    assert_eq!(one(Dir::R, ty::BYE, &[7]), Ok(()));
    assert_eq!(one(Dir::R, ty::BYE, &[9]), range);
}

/// xorshift64*, deterministic.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
}

#[test]
fn what_parses_is_written_again_byte_for_byte() {
    // Random records built from valid frames in a random order, and the same
    // with one byte changed: whatever parses writes again the same bytes.
    let mut rng = Rng(0x5746_5353_4354_4C31);
    let mut parsed = 0;
    let key = [0x42u8; 32];
    let group = [0x24u8; 100];
    let piece = [0x77u8; 220];
    for i in 0..20_000u32 {
        let dir = if i % 2 == 0 { Dir::R } else { Dir::T };
        let pool: Vec<Frame<'_>> = match dir {
            Dir::T => vec![
                Frame::ControlState { state: 1, epoch: 2 },
                Frame::Ping([1, 2, 3, 4]),
                Frame::RekeyPart {
                    phase: 2,
                    piece: 1,
                    pieces: 6,
                    data: &piece,
                },
                Frame::ViewState(1),
                Frame::Path(0),
                Frame::Group(&group),
                Frame::Config(CONFIG),
                Frame::AudioParams(AUDIO),
                Frame::EntryKey(KeyBytes(&key)),
                Frame::Prefs(PREFS),
                Frame::State(STATE),
                Frame::Clock { video: 5, audio: 6 },
            ],
            Dir::R => vec![
                Frame::ControlAck(3),
                Frame::Pong([1, 2, 3, 4]),
                Frame::AudioAck(1),
                Frame::GroupAck { group: 4, epoch: 5 },
                Frame::ControlRequest,
                Frame::EntryKey(KeyBytes(&key)),
                Frame::Prefs(PREFS),
                Frame::Command {
                    ty: 0x01,
                    body: &[1, 2, 3, 4],
                },
                Frame::Command {
                    ty: 0x05,
                    body: &[0, 4, 1],
                },
                Frame::Command {
                    ty: 0x07,
                    body: &[],
                },
            ],
        };
        let mut w = RecordWriter::new(dir);
        let picks = usize::try_from(rng.next() % 8).unwrap();
        for _ in 0..picks {
            let f =
                &pool[usize::try_from(rng.next() % u64::try_from(pool.len()).unwrap()).unwrap()];
            let _ = w.push(f);
        }
        let mut pt = *w.finish().unwrap();
        if rng.next().is_multiple_of(2) {
            let at = usize::try_from(rng.next() % 240).unwrap();
            pt[at] ^= 1 << (rng.next() % 8);
        }
        if let Ok(fs) = parse(dir, &pt) {
            let fs: Vec<Frame<'_>> = fs.collect();
            assert_eq!(record(dir, &fs), pt);
            parsed += 1;
        }
    }
    assert!(parsed > 10_000, "{parsed}");
}
