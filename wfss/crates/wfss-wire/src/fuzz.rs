// Entry points of the fuzz targets (fuzz/fuzz_targets/), one per group of
// parsers. Each takes any bytes; when they parse, the value must serialize
// back to the same bytes (or, for the pair record, whose stored control 2 is
// read as 1, to bytes that parse to the same value), and must never panic.
// The unit test at the end runs them over a deterministic corpus on the
// stable toolchain: the valid encodings, every single bit flip of each, the
// lengths around the exact ones, random bytes over valid ones and random
// buffers of every exact length.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Fuzz entry points. Not part of the API of the protocol.

use crate::chain::{CHAIN_LEN, ChainRecord};
use crate::hs::{
    CHALLENGE_LEN, Challenge, HELLO_LEN, Hello, INIT_LEN, Init, InitPayload, PAYLOAD_LEN,
    REFUSE_LEN, RESP_LEN, Refuse, Resp, RespPayload, message_len, message_type,
};
use crate::store::{
    ArchiveHeader, Image, KEY_FILE_LEN, KeyFile, PAIR_LEN, PairRecord, SETTINGS_LEN, Settings,
};

/// If `$data` has the length of `$t` and parses, it serializes back to the
/// same bytes. The serialized form may be a `Zeroizing` array: the typed
/// binding dereferences it.
macro_rules! round_trip {
    ($data:expr, $len:expr, $t:ty) => {
        if let Ok(b) = <&[u8; $len]>::try_from($data)
            && let Ok(v) = <$t>::parse(b)
        {
            let out: &[u8; $len] = &v.to_bytes();
            assert!(out == b, concat!(stringify!($t), ": round trip"));
        }
    };
}

/// Every handshake message and both payloads.
///
/// # Panics
///
/// When a property fails: that is the finding of the fuzzer.
pub fn handshake(data: &[u8]) {
    if let Some(h) = data.first_chunk::<4>()
        && let Some(t) = message_type(h)
    {
        assert!(message_len(t).is_some(), "a known type has a length");
    }
    round_trip!(data, HELLO_LEN, Hello);
    round_trip!(data, CHALLENGE_LEN, Challenge);
    round_trip!(data, INIT_LEN, Init);
    round_trip!(data, RESP_LEN, Resp);
    round_trip!(data, REFUSE_LEN, Refuse);
    round_trip!(data, PAYLOAD_LEN, InitPayload);
    round_trip!(data, PAYLOAD_LEN, RespPayload);
}

/// The chain record, and the history push on it.
///
/// # Panics
///
/// When a property fails: that is the finding of the fuzzer.
pub fn chain(data: &[u8]) {
    round_trip!(data, CHAIN_LEN, ChainRecord);
    if let Ok(b) = <&[u8; CHAIN_LEN]>::try_from(data)
        && let Ok(mut c) = ChainRecord::parse(b)
    {
        let fp = [0x5Au8; 16];
        if c.push_history(&fp).is_ok() {
            assert!(
                ChainRecord::parse(&c.to_bytes()).is_ok(),
                "history push keeps the record valid"
            );
        }
    }
}

/// The WFSS pair record, the settings and the key file.
///
/// # Panics
///
/// When a property fails: that is the finding of the fuzzer.
pub fn records(data: &[u8]) {
    if let Ok(b) = <&[u8; PAIR_LEN]>::try_from(data)
        && let Ok(p) = PairRecord::parse(b)
    {
        let once = p.to_bytes();
        let again = PairRecord::parse(&once).map(|q| q.to_bytes());
        assert!(
            again.is_ok_and(|a| *a == *once),
            "pair record: canonical after one round"
        );
    }
    round_trip!(data, SETTINGS_LEN, Settings);
    round_trip!(data, KEY_FILE_LEN, KeyFile);
}

/// The archive file header and the image.
///
/// # Panics
///
/// When a property fails: that is the finding of the fuzzer.
pub fn archive(data: &[u8]) {
    if let Ok(f) = ArchiveHeader::split(data) {
        assert!(
            f.header.to_bytes() == Ok(*f.aad),
            "archive header: round trip"
        );
    }
    if let Ok(img) = Image::parse(data) {
        for i in 0..img.pair_count() {
            assert!(img.pair(i).is_ok(), "image: a checked pair reads back");
        }
        assert!(
            img.pair(img.pair_count()).is_err(),
            "image: no pair past the last"
        );
        assert!(img.device_record().is_ok(), "image: device record");
    }
}

/// The records of the control channel in clear (sections 18 and 19): the
/// first 240 bytes, read as a record of R and as a record of T. What the
/// parser accepts, the writer writes again byte for byte (one way to write
/// each record), and every frame of it is one the writer takes in order.
/// Every command of a parsed record is one that `cmd::parse` reads with its
/// limits (section 33.2) and writes again byte for byte, and no piece of
/// TEXT carries a character that closes (section 33.7).
///
/// # Panics
///
/// When a property fails: that is the finding of the fuzzer.
pub fn control(data: &[u8]) {
    let mut pt = [0u8; crate::ctl::PLAIN_LEN];
    for (d, s) in pt.iter_mut().zip(data) {
        *d = *s;
    }
    for dir in [crate::ctl::Dir::R, crate::ctl::Dir::T] {
        if let Ok(frames) = crate::ctl::parse(dir, &pt) {
            let mut w = crate::ctl::RecordWriter::new(dir);
            for f in frames {
                assert!(
                    w.push(&f).is_ok(),
                    "control: a parsed frame is written again"
                );
                if let crate::ctl::Frame::Command { ty, body } = f {
                    let c = crate::cmd::parse(ty, body);
                    assert!(c.is_ok(), "control: a parsed command has its limits");
                    if let Ok(c) = c {
                        let mut out = [0u8; crate::cmd::COMMAND_MAX];
                        let n = c.write(&mut out);
                        assert!(
                            n.is_ok_and(|n| out.get(..n) == Some(body)),
                            "control: a command is written again"
                        );
                        if let crate::cmd::Command::Text { piece, .. } = c {
                            assert!(
                                piece
                                    .chars()
                                    .all(|ch| crate::text::class(ch) != crate::text::Class::Danger),
                                "control: no character that closes in TEXT"
                            );
                        }
                    }
                }
            }
            let again = w.finish();
            assert!(again.is_ok_and(|a| *a == pt), "control: the same bytes");
        }
    }
}

/// The datagrams of the media channel in clear and GROUP (part 4): from
/// the input, a plaintext towards T, one towards R with a fragment size
/// taken from the input, and a GROUP; whatever parses is written again
/// byte for byte, and the frame and flags `peek_video` reads before the
/// fragment size are those of the parsed VIDEO.
///
/// # Panics
///
/// When a property fails: that is the finding of the fuzzer.
pub fn media(data: &[u8]) {
    use crate::media::{
        GROUP_LEN, GroupFrame, GroupHeader, TO_T_PLAIN, ToR, UnicastHeader, encode_audio,
        encode_probe, encode_to_t, encode_video, parse_to_r, parse_to_t, peek_video,
    };
    let _ = UnicastHeader::parse(data);
    let _ = GroupHeader::parse(data);
    let mut to_t = [0u8; TO_T_PLAIN];
    for (d, s) in to_t.iter_mut().zip(data) {
        *d = *s;
    }
    if let Ok((sent, body)) = parse_to_t(&to_t) {
        assert!(
            encode_to_t(sent, &body).is_ok_and(|x| x == to_t),
            "media: the same bytes towards T"
        );
    }
    let mut group = [0u8; GROUP_LEN];
    for (d, s) in group.iter_mut().zip(data) {
        *d = *s;
    }
    if let Ok(g) = GroupFrame::parse(&group) {
        assert!(
            g.encode().is_ok_and(|x| *x == group),
            "media: the same GROUP"
        );
    }
    // Towards R: the first two bytes choose the fragment size (or none),
    // the rest is the plaintext.
    let Some((sel, pt)) = data.split_first_chunk::<2>() else {
        return;
    };
    let frag = match u16::from_be_bytes(*sel) {
        0 => None,
        n => Some(usize::from(n % 1400).max(1)),
    };
    let peek = peek_video(pt);
    if let Ok((sent, got)) = parse_to_r(pt, frag) {
        if let ToR::Video(v) = &got {
            assert!(
                peek == Some((v.head.frame, v.head.flags)),
                "media: peek_video reads the frame and the flags"
            );
        }
        let mut out = [0u8; 2048];
        let Some(out) = out.get_mut(..pt.len()) else {
            return;
        };
        let again = match got {
            ToR::Video(v) => frag.map(|f| encode_video(sent, &v.head, v.data, f, out)),
            ToR::Audio(a) => Some(encode_audio(sent, &a, out)),
            ToR::Probe => Some(encode_probe(sent, out)),
        };
        assert!(
            again.is_some_and(|r| r.is_ok()) && out == pt,
            "media: the same bytes towards R"
        );
    }
}

/// The CONFIGs that the first two bytes of `video` choose from.
const VIDEO_SIZES: [(u16, u16); 8] = [
    (1280, 720),
    (64, 64),
    (1920, 1080),
    (1366, 768),
    (640, 480),
    (100, 70),
    (3840, 2160),
    (16, 16),
];

/// The checks before the decoder (24.5 and 24.6): the first byte
/// chooses the codec, the top sub-layer and the droppable flag, the second
/// the sizes and the fps of CONFIG; the rest is a keyframe after its
/// descriptor and, the same bytes, any other frame. Never a panic; the NAL
/// units of a stream that splits cover it exactly; a keyframe that passes
/// begins with the SPS (H.264) or VPS (H.265) that parses; the frame of the
/// builders for the same CONFIG passes.
///
/// # Panics
///
/// When a property fails.
pub fn video(data: &[u8]) {
    use crate::video::{
        Expect, H264, H265, InForce, Nals, Pps264, Pps265, Sps264, Sps265, Vps265, check_frame,
        check_keyframe,
    };
    use crate::video_build::{Shape, frame};
    let Some((&[c, s], rest)) = data.split_first_chunk::<2>() else {
        return;
    };
    let codec = if c & 1 == 0 { H264 } else { H265 };
    let Some(&(width, height)) = VIDEO_SIZES.get(usize::from(s & 7)) else {
        return;
    };
    let fps = [30, 60, 1, 144]
        .get(usize::from((s >> 3) & 3))
        .copied()
        .unwrap_or(30);
    let e = Expect {
        codec,
        width,
        height,
        fps,
    };
    let key = check_keyframe(&e, rest);
    if key.is_ok() {
        let first = Nals::new(rest).next().and_then(Result::ok);
        let parsed = first.is_some_and(|(_, n)| {
            if codec == H264 {
                Sps264::parse(n).is_ok()
            } else {
                Vps265::parse(n).is_ok()
            }
        });
        assert!(parsed, "video: a keyframe that passes begins with its set");
    }
    let top = key.map_or((c >> 1) & 7, |f| f.top_layer).min(6);
    let _ = check_frame(&e, &InForce { top_layer: top }, c & 0x80 != 0, rest);
    let mut covered = 0;
    let mut whole = true;
    for item in Nals::new(rest) {
        let Ok((sc, n)) = item else {
            whole = false;
            break;
        };
        covered += sc + n.len();
        let _ = (Sps264::parse(n), Pps264::parse(n), Vps265::parse(n));
        let _ = (Sps265::parse(n), Pps265::parse(n));
    }
    if whole {
        assert_eq!(covered, rest.len(), "video: the NAL units cover the stream");
    }
    let shape = Shape {
        codec,
        width,
        height,
        fps,
        rotation: 0,
    };
    let mut buf = [0u8; 512];
    let n = frame(&mut buf, &shape, true, false, u64::from(c), 400);
    assert!(
        n.and_then(|n| buf.get(6..n))
            .is_some_and(|au| check_keyframe(&e, au).is_ok()),
        "video: the frame of the builders passes"
    );
}

/// Run every entry point on one input.
pub fn all(data: &[u8]) {
    handshake(data);
    chain(data);
    records(data);
    archive(data);
    control(data);
    media(data);
    video(data);
}

#[cfg(test)]
#[allow(
    clippy::indexing_slicing,
    clippy::unwrap_used,
    clippy::too_many_lines,
    reason = "test code"
)]
mod tests {
    extern crate std;

    use std::vec::Vec;

    use super::all;
    use crate::chain::{CHAIN_LEN, ChainRecord};
    use crate::hs::{
        Audio, CHALLENGE_LEN, Challenge, Flows, HELLO_LEN, Hello, INIT_LEN, Init, InitPayload,
        Outcome, PAYLOAD_LEN, REFUSE_LEN, RESP_LEN, Refuse, Resp, RespPayload, Session,
    };
    use crate::store::{
        ARCHIVE_TAG_LEN, ArchiveHeader, Control, DEVICE_RECORD_LEN, Image, KEY_FILE_LEN, KeyFile,
        Limit, PAIR_LEN, PairRecord, SETTINGS_LEN, Screen, Settings, WFAS_PAIR_LEN, image_len,
        write_image,
    };

    /// xorshift64: deterministic, so every run sees the same corpus.
    struct XorShift(u64);

    impl XorShift {
        fn next(&mut self) -> u64 {
            let mut x = self.0;
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            self.0 = x;
            x
        }

        fn byte(&mut self) -> u8 {
            self.next().to_le_bytes()[0]
        }

        fn below(&mut self, n: usize) -> usize {
            usize::try_from(self.next() % u64::try_from(n).unwrap()).unwrap()
        }

        fn fill(&mut self, b: &mut [u8]) {
            for x in b {
                *x = self.byte();
            }
        }

        fn arr<const N: usize>(&mut self) -> [u8; N] {
            let mut a = [0u8; N];
            self.fill(&mut a);
            a
        }
    }

    /// The parser a seed belongs to.
    #[derive(Clone, Copy, Debug)]
    enum Kind {
        Hello,
        Challenge,
        Init,
        Resp,
        Refuse,
        InitPayload,
        RespPayload,
        Chain,
        Pair,
        Settings,
        KeyFile,
        Image,
        Archive,
        ControlR,
        ControlT,
        MediaToT,
        MediaToR,
        Group,
        Video,
    }

    fn parses(k: Kind, d: &[u8]) -> bool {
        match k {
            Kind::Hello => <&[u8; HELLO_LEN]>::try_from(d).is_ok_and(|b| Hello::parse(b).is_ok()),
            Kind::Challenge => {
                <&[u8; CHALLENGE_LEN]>::try_from(d).is_ok_and(|b| Challenge::parse(b).is_ok())
            }
            Kind::Init => <&[u8; INIT_LEN]>::try_from(d).is_ok_and(|b| Init::parse(b).is_ok()),
            Kind::Resp => <&[u8; RESP_LEN]>::try_from(d).is_ok_and(|b| Resp::parse(b).is_ok()),
            Kind::Refuse => {
                <&[u8; REFUSE_LEN]>::try_from(d).is_ok_and(|b| Refuse::parse(b).is_ok())
            }
            Kind::InitPayload => {
                <&[u8; PAYLOAD_LEN]>::try_from(d).is_ok_and(|b| InitPayload::parse(b).is_ok())
            }
            Kind::RespPayload => {
                <&[u8; PAYLOAD_LEN]>::try_from(d).is_ok_and(|b| RespPayload::parse(b).is_ok())
            }
            Kind::Chain => {
                <&[u8; CHAIN_LEN]>::try_from(d).is_ok_and(|b| ChainRecord::parse(b).is_ok())
            }
            Kind::Pair => {
                <&[u8; PAIR_LEN]>::try_from(d).is_ok_and(|b| PairRecord::parse(b).is_ok())
            }
            Kind::Settings => {
                <&[u8; SETTINGS_LEN]>::try_from(d).is_ok_and(|b| Settings::parse(b).is_ok())
            }
            Kind::KeyFile => {
                <&[u8; KEY_FILE_LEN]>::try_from(d).is_ok_and(|b| KeyFile::parse(b).is_ok())
            }
            Kind::Image => Image::parse(d).is_ok(),
            Kind::Archive => ArchiveHeader::split(d).is_ok(),
            Kind::ControlR | Kind::ControlT => {
                let dir = if matches!(k, Kind::ControlR) {
                    crate::ctl::Dir::R
                } else {
                    crate::ctl::Dir::T
                };
                <&[u8; crate::ctl::PLAIN_LEN]>::try_from(d)
                    .is_ok_and(|b| crate::ctl::parse(dir, b).is_ok())
            }
            Kind::MediaToT => <&[u8; crate::media::TO_T_PLAIN]>::try_from(d)
                .is_ok_and(|b| crate::media::parse_to_t(b).is_ok()),
            Kind::Group => <&[u8; crate::media::GROUP_LEN]>::try_from(d)
                .is_ok_and(|b| crate::media::GroupFrame::parse(b).is_ok()),
            Kind::Video => d.split_first_chunk::<2>().is_some_and(|(cs, rest)| {
                let (width, height) = super::VIDEO_SIZES[usize::from(cs[1] & 7)];
                let expect = crate::video::Expect {
                    codec: 1 + (cs[0] & 1),
                    width,
                    height,
                    fps: [30, 60, 1, 144][usize::from((cs[1] >> 3) & 3)],
                };
                crate::video::check_keyframe(&expect, rest).is_ok()
            }),
            Kind::MediaToR => d.split_first_chunk::<2>().is_some_and(|(sel, pt)| {
                let frag = match u16::from_be_bytes(*sel) {
                    0 => None,
                    n => Some(usize::from(n % 1400).max(1)),
                };
                crate::media::parse_to_r(pt, frag).is_ok()
            }),
        }
    }

    fn with_header(t: u8, len: usize, rng: &mut XorShift) -> Vec<u8> {
        let mut v = std::vec![0u8; len];
        rng.fill(&mut v);
        v[..4].copy_from_slice(&[0xA5, t, 0, 0]);
        v
    }

    fn chain(rng: &mut XorShift, used: usize) -> ChainRecord {
        let mut c = ChainRecord::new(&[0x11; 32]).unwrap();
        c.cur = rng.arr();
        c.cur[0] |= 1;
        c.cand = rng.arr();
        for _ in 0..used {
            let mut fp: [u8; 16] = rng.arr();
            fp[15] |= 1;
            c.push_history(&fp).unwrap();
        }
        c.confirmation = rng.arr();
        c.anchor = rng.arr();
        c.errors = rng.byte();
        c.blocked = rng.byte() & 1 == 1;
        c.hello_counter = rng.next() >> 1;
        c
    }

    fn pair(rng: &mut XorShift, peer: u8) -> PairRecord {
        let mut name = [0u8; 32];
        name[..6].copy_from_slice("Andr\u{e9}".as_bytes());
        PairRecord {
            peer_pub: [peer; 32],
            name,
            opens: chain(rng, 3),
            answers: chain(rng, 16),
            screen: Screen::Always,
            control: Control::Unattended,
            limit: Limit::Hours4,
            while_used: true,
        }
    }

    fn settings() -> Settings {
        let mut s = Settings {
            interface_count: 2,
            ..Settings::default()
        };
        s.interfaces[0][..3].copy_from_slice(b"wg0");
        s.interfaces[1][..15].copy_from_slice(b"tun-abcdefghijk");
        s
    }

    fn session(flows: Flows) -> Session {
        Session {
            flows,
            codec: if flows.video { 2 } else { 0 },
            multicast: flows.video,
            video_datagram: if flows.video { 1400 } else { 0 },
            media_index: 0x0102_0304,
            audio: flows.audio.then_some(Audio {
                bitrate: 256_000,
                frame_ms: 20,
                channels: 2,
                datagram: 696,
            }),
            local_addr: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 10, 0, 0, 7],
            local_port: 40_000,
        }
    }

    fn image(rng: &mut XorShift, peers: &[u8]) -> Vec<u8> {
        let records: Vec<([u8; WFAS_PAIR_LEN], PairRecord)> = peers
            .iter()
            .map(|&p| (rng.arr::<WFAS_PAIR_LEN>(), pair(rng, p)))
            .collect();
        let refs: Vec<(&[u8; WFAS_PAIR_LEN], &PairRecord)> =
            records.iter().map(|(w, p)| (w, p)).collect();
        let mut out = std::vec![0u8; image_len(peers.len()).unwrap()];
        write_image(
            &mut out,
            &rng.arr::<DEVICE_RECORD_LEN>(),
            &settings(),
            &refs,
        )
        .unwrap();
        out
    }

    /// Valid encodings of every format, each tagged with its parser.
    fn seeds(rng: &mut XorShift) -> Vec<(Kind, Vec<u8>)> {
        let mut s = std::vec![
            (Kind::Hello, with_header(0x01, HELLO_LEN, rng)),
            (Kind::Challenge, with_header(0x02, CHALLENGE_LEN, rng)),
            (Kind::Init, with_header(0x10, INIT_LEN, rng)),
            (Kind::Resp, with_header(0x11, RESP_LEN, rng)),
        ];
        s.push((Kind::Refuse, Refuse { mac: rng.arr() }.to_bytes().to_vec()));
        let ip = InitPayload {
            flows: Flows {
                video: true,
                audio: true,
                control: true,
            },
            h265: true,
            max_width: 8192,
            max_height: 16,
            max_fps: 0,
            max_datagram: 576,
            media_index: 1,
            media_port: 65_535,
            multicast: true,
            confirmation: rng.arr(),
        };
        s.push((Kind::InitPayload, ip.to_bytes().to_vec()));
        let video_control = Flows {
            video: true,
            audio: false,
            control: true,
        };
        let audio_only = Flows {
            video: false,
            audio: true,
            control: false,
        };
        let all_flows = Flows {
            video: true,
            audio: true,
            control: true,
        };
        for (outcome, flows) in [
            (Outcome::Accepted, all_flows),
            (Outcome::Accepted, video_control),
            (Outcome::Waiting, audio_only),
        ] {
            let p = RespPayload {
                outcome,
                session: Some(session(flows)),
                confirmation: rng.arr(),
                t_max: 1 << 62,
            };
            s.push((Kind::RespPayload, p.to_bytes().to_vec()));
        }
        for outcome in [
            Outcome::Busy,
            Outcome::NotAllowed,
            Outcome::NothingInCommon,
            Outcome::ChainBusy,
        ] {
            let p = RespPayload {
                outcome,
                session: None,
                confirmation: rng.arr(),
                t_max: rng.next() >> 2,
            };
            s.push((Kind::RespPayload, p.to_bytes().to_vec()));
        }
        let p = RespPayload {
            outcome: Outcome::Suspect,
            session: None,
            confirmation: [0; 16],
            t_max: 0,
        };
        s.push((Kind::RespPayload, p.to_bytes().to_vec()));
        s.push((Kind::Chain, chain(rng, 0).to_bytes().to_vec()));
        s.push((Kind::Chain, chain(rng, 16).to_bytes().to_vec()));
        s.push((Kind::Pair, pair(rng, 7).to_bytes().to_vec()));
        s.push((Kind::Settings, Settings::default().to_bytes().to_vec()));
        s.push((Kind::Settings, settings().to_bytes().to_vec()));
        s.push((
            Kind::KeyFile,
            KeyFile {
                iv: rng.arr(),
                ciphertext: rng.arr(),
                tag: rng.arr(),
            }
            .to_bytes()
            .to_vec(),
        ));
        s.push((Kind::Image, image(rng, &[])));
        s.push((Kind::Image, image(rng, &[3])));
        s.push((Kind::Image, image(rng, &[3, 9])));
        let n = image_len(1).unwrap();
        let h = ArchiveHeader {
            salt: rng.arr(),
            image_len: u32::try_from(n).unwrap(),
        };
        let mut file = h.to_bytes().unwrap().to_vec();
        let mut body = std::vec![0u8; n + ARCHIVE_TAG_LEN];
        rng.fill(&mut body);
        file.extend_from_slice(&body);
        s.push((Kind::Archive, file));
        // Records of the control channel in clear (sections 18 and 19).
        let piece = [0x5Au8; 220];
        let records: [(Kind, crate::ctl::Dir, &[crate::ctl::Frame<'_>]); 4] = [
            (
                Kind::ControlT,
                crate::ctl::Dir::T,
                &[
                    crate::ctl::Frame::ControlState { state: 1, epoch: 3 },
                    crate::ctl::Frame::Ping([1, 2, 3, 4]),
                    crate::ctl::Frame::ViewState(1),
                ],
            ),
            (
                Kind::ControlR,
                crate::ctl::Dir::R,
                &[
                    crate::ctl::Frame::ControlAck(3),
                    crate::ctl::Frame::Pong([1, 2, 3, 4]),
                    crate::ctl::Frame::RekeyPart {
                        phase: 1,
                        piece: 0,
                        pieces: 6,
                        data: &piece,
                    },
                ],
            ),
            (
                Kind::ControlR,
                crate::ctl::Dir::R,
                &[
                    crate::ctl::Frame::Command {
                        ty: 0x01,
                        body: &[1, 2, 3, 4],
                    },
                    crate::ctl::Frame::Command {
                        ty: 0x07,
                        body: &[],
                    },
                    crate::ctl::Frame::Command {
                        ty: 0x05,
                        body: &[0x00, 0xE0, 0x01],
                    },
                    crate::ctl::Frame::Command {
                        ty: 0x06,
                        body: b"\x01caf\xc3\xa9 \xe2\x80\x8d ok",
                    },
                    crate::ctl::Frame::Command {
                        ty: 0x02,
                        body: &[0xF0, 0x00, 0x10, 0x00],
                    },
                    crate::ctl::Frame::Command {
                        ty: 0x04,
                        body: &[0xF8, 0x80, 0x07, 0x80],
                    },
                    crate::ctl::Frame::Command {
                        ty: 0x03,
                        body: &[0x05, 0x00],
                    },
                    crate::ctl::Frame::Command {
                        ty: 0x08,
                        body: &[0x01],
                    },
                ],
            ),
            (
                Kind::ControlT,
                crate::ctl::Dir::T,
                &[crate::ctl::Frame::Forget, crate::ctl::Frame::Bye(8)],
            ),
        ];
        for (kind, dir, frames) in records {
            let mut writer = crate::ctl::RecordWriter::new(dir);
            for f in frames {
                writer.push(f).unwrap();
            }
            s.push((kind, writer.finish().unwrap().to_vec()));
        }
        // Datagrams of the media in clear and GROUP (part 4).
        {
            use crate::media::{
                Audio, GroupAddr, GroupFrame, Nack, NackEntry, Recover, Report, ToT, VideoHead,
                encode_audio, encode_probe, encode_to_t, encode_video,
            };
            let entry = NackEntry {
                frame: 5,
                first: 3,
                count: 2,
            };
            for body in [
                ToT::Report(Report::default()),
                ToT::Nack(Nack::new(&[entry; 27]).unwrap()),
                ToT::Recover(Recover {
                    config: 1,
                    reason: 2,
                    last_good: 9,
                }),
                ToT::Punch,
            ] {
                s.push((Kind::MediaToT, encode_to_t(7, &body).unwrap().to_vec()));
            }
            let (k1, k2) = ([1u8; 32], [2u8; 32]);
            for addr in [
                GroupAddr::V4([239, 255, 1, 1]),
                GroupAddr::V6({
                    let mut v6 = [0u8; 16];
                    v6[0] = 0xFF;
                    v6[1] = 0x12;
                    v6[12] = 0x80;
                    v6
                }),
            ] {
                let frame = GroupFrame {
                    group: 1,
                    epoch: 2,
                    next: 3,
                    key: &k1,
                    tag_key: &k2,
                    slot: 4,
                    addr,
                    dg: 1200,
                };
                s.push((Kind::Group, frame.encode().unwrap().to_vec()));
            }
            // VIDEO with F = 1142 (selector 1142), AUDIO and PROBE.
            let head = VideoHead {
                config: 1,
                flags: 1,
                frame: 1,
                fragment: 0,
                len: 100,
                capture: 0,
            };
            let mut video = std::vec![0u8; 2 + 26 + 1142];
            video[..2].copy_from_slice(&1142u16.to_be_bytes());
            encode_video(1, &head, &[7u8; 100], 1142, &mut video[2..]).unwrap();
            s.push((Kind::MediaToR, video));
            let opus = [3u8; 160];
            let mut audio = std::vec![0u8; 2 + 184];
            encode_audio(
                1,
                &Audio {
                    epoch: 0,
                    position: 0,
                    capture: 0,
                    opus: &opus,
                },
                &mut audio[2..],
            )
            .unwrap();
            s.push((Kind::MediaToR, audio));
            let mut probe = std::vec![0u8; 2 + 1168];
            probe[..2].copy_from_slice(&1142u16.to_be_bytes());
            encode_probe(1, &mut probe[2..]).unwrap();
            s.push((Kind::MediaToR, probe));
        }
        // Keyframes of both codecs (24.5), after the two bytes of their
        // CONFIG and without the descriptor.
        for (c, sel) in [(0u8, 0u8), (1, 0), (0, 3), (1, 5), (0x0C, 2)] {
            let (width, height) = super::VIDEO_SIZES[usize::from(sel & 7)];
            let shape = crate::video_build::Shape {
                codec: 1 + (c & 1),
                width,
                height,
                fps: 30,
                rotation: 0,
            };
            let mut buf = [0u8; 200];
            let n = crate::video_build::frame(&mut buf, &shape, true, false, 1, 120).unwrap();
            let mut seed = std::vec![c, sel];
            seed.extend_from_slice(&buf[6..n]);
            s.push((Kind::Video, seed));
        }
        s
    }

    /// Run the entry points on the mutants of one seed; return how many.
    fn mutants(kind: Kind, seed: &[u8], rng: &mut XorShift) -> usize {
        let mut runs = 0usize;
        // Every single bit flip.
        let mut accepted = 0usize;
        for i in 0..seed.len() * 8 {
            let mut m = seed.to_vec();
            m[i / 8] ^= 1 << (i % 8);
            all(&m);
            accepted += usize::from(parses(kind, &m));
            runs += 1;
        }
        // Formats with opaque fields keep parsing; none takes every flip.
        assert!(accepted < seed.len() * 8, "{kind:?}: some flip is refused");
        if matches!(
            kind,
            Kind::Hello | Kind::Challenge | Kind::Init | Kind::Resp | Kind::Refuse | Kind::KeyFile
        ) {
            assert!(accepted > 0, "{kind:?}: some flip parses");
        }
        // Lengths around the exact one (the datagrams towards R have the
        // sizes of their session, a frame of video the length of its
        // slices: no exact length of their own).
        let exact = !matches!(kind, Kind::MediaToR | Kind::Video);
        for cut in 1..=3 {
            if let Some(n) = seed.len().checked_sub(cut) {
                all(&seed[..n]);
                assert!(
                    !exact || !parses(kind, &seed[..n]),
                    "{kind:?}: shorter by {cut}"
                );
            }
            let mut longer = seed.to_vec();
            for _ in 0..cut {
                longer.push(rng.byte());
            }
            all(&longer);
            assert!(
                !exact || !parses(kind, &longer),
                "{kind:?}: longer by {cut}"
            );
            runs += 2;
        }
        // Random bytes over the valid encoding.
        for _ in 0..256 {
            let mut m = seed.to_vec();
            for _ in 0..=rng.below(4) {
                let at = rng.below(m.len());
                m[at] = rng.byte();
            }
            all(&m);
            runs += 1;
        }
        runs
    }

    #[test]
    fn corpus() {
        let mut rng = XorShift(0x5746_5353_0001_0001);
        let seeds = seeds(&mut rng);
        let mut runs = 0usize;
        for (kind, seed) in &seeds {
            assert!(parses(*kind, seed), "{kind:?}: the seed parses");
            all(seed);
            runs += mutants(*kind, seed, &mut rng);
        }
        // Random buffers of every exact length, and the short ones.
        let lens = [
            HELLO_LEN,
            CHALLENGE_LEN,
            INIT_LEN,
            RESP_LEN,
            REFUSE_LEN,
            PAYLOAD_LEN,
            CHAIN_LEN,
            PAIR_LEN,
            SETTINGS_LEN,
            KEY_FILE_LEN,
            image_len(0).unwrap(),
            image_len(1).unwrap(),
            52 + image_len(0).unwrap() + ARCHIVE_TAG_LEN,
            crate::media::TO_T_PLAIN,
            crate::media::GROUP_LEN,
            2 + 1168,
        ];
        for len in lens {
            for _ in 0..256 {
                let mut m = std::vec![0u8; len];
                rng.fill(&mut m);
                all(&m);
                runs += 1;
            }
        }
        for len in 0..=8 {
            let mut m = std::vec![0u8; len];
            rng.fill(&mut m);
            all(&m);
            runs += 1;
        }
        // Guard against an empty corpus (it holds about 96,000 inputs).
        assert!(runs > 50_000, "corpus size {runs}");
    }
}
