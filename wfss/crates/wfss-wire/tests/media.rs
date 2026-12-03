// Tests of the formats of the media channel (part 4 of the
// specification): the headers, every type there and back, every limit at
// its edges (sections 24.1, 25.3, 25.4, 27.3, 27.4 and 23.5), the zero
// bytes, and on random plaintexts that what parses is written again byte
// for byte.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    clippy::panic,
    missing_docs,
    reason = "test code"
)]

use wfss_wire::WireError;
use wfss_wire::media::{
    Audio, GroupAddr, GroupFrame, GroupHeader, NACK_TO_END, Nack, NackEntry, Recover, Report,
    TO_T_PLAIN, ToR, ToT, UnicastHeader, VideoHead, encode_audio, encode_probe, encode_to_t,
    encode_video, flags, kind, parse_to_r, parse_to_t,
};

const D: usize = 1200;
const F: usize = D - 58;
const FG: usize = 1000 - 190;

#[test]
fn headers() {
    let h = UnicastHeader {
        index: 0xDEAD_BEEF,
        counter: 0x0102_0304_0506_0708,
    };
    let b = h.encode();
    assert_eq!(b[..4], [0xA5, 0x20, 0, 0]);
    assert_eq!(UnicastHeader::parse(&b).unwrap(), h);
    let mut bad = b;
    bad[1] = 0x30;
    assert_eq!(UnicastHeader::parse(&bad), Err(WireError::Header));
    assert_eq!(UnicastHeader::parse(&b[..15]), Err(WireError::Length));
    let g = GroupHeader {
        group: 7,
        epoch: 9,
        counter: 11,
    };
    let b = g.encode();
    assert_eq!(b[..4], [0xA5, 0x30, 0, 0]);
    assert_eq!(GroupHeader::parse(&b).unwrap(), g);
    assert_eq!(UnicastHeader::parse(&b), Err(WireError::Header));
}

fn head(len: u32, fragment: u16, fl: u8) -> VideoHead {
    VideoHead {
        config: 3,
        flags: fl,
        frame: 77,
        fragment,
        len,
        capture: 0x1122_3344_5566_7788,
    }
}

fn video_pt(h: &VideoHead, frag: usize, field: usize) -> Vec<u8> {
    let from = usize::from(h.fragment) * frag;
    let n = (usize::try_from(h.len).unwrap() - from).min(frag);
    let data: Vec<u8> = (0..n)
        .map(|i| u8::try_from((from + i) % 251).unwrap())
        .collect();
    let mut pt = vec![0u8; 26 + field];
    encode_video(0xABCD, h, &data, frag, &mut pt).unwrap();
    pt
}

#[test]
fn video_fragments_and_limits() {
    // A frame of 2.5 fragments: first, middle and last.
    let len = u32::try_from(F * 2 + F / 2).unwrap();
    for (k, n) in [(0u16, F), (1, F), (2, F / 2)] {
        let h = head(len, k, flags::KEYFRAME);
        let pt = video_pt(&h, F, F);
        let (sent, got) = parse_to_r(&pt, Some(F)).unwrap();
        assert_eq!(sent, 0xABCD);
        let ToR::Video(v) = got else { panic!() };
        assert_eq!(v.head, h);
        assert_eq!(v.data.len(), n);
        assert_eq!(v.data[0], u8::try_from((usize::from(k) * F) % 251).unwrap());
    }
    // L from 1 to L_max = F x 8192.
    let max = u32::try_from(F * 8192).unwrap();
    assert!(parse_to_r(&video_pt(&head(1, 0, 0), F, F), Some(F)).is_ok());
    assert!(parse_to_r(&video_pt(&head(max, 8191, 0), F, F), Some(F)).is_ok());
    let mut pt = video_pt(&head(1, 0, 0), F, F);
    pt[14..18].copy_from_slice(&0u32.to_be_bytes());
    assert_eq!(parse_to_r(&pt, Some(F)), Err(WireError::Range), "L = 0");
    pt[14..18].copy_from_slice(&(max + 1).to_be_bytes());
    assert_eq!(
        parse_to_r(&pt, Some(F)),
        Err(WireError::Range),
        "L above L_max"
    );
    // The index below the number of fragments.
    let mut pt = video_pt(&head(len, 2, 0), F, F);
    pt[12..14].copy_from_slice(&3u16.to_be_bytes());
    assert_eq!(parse_to_r(&pt, Some(F)), Err(WireError::Range));
    // Flags: 01 and 04 never together; other bits zero.
    let mut pt = video_pt(&head(10, 0, flags::DROPPABLE | flags::RETRANSMISSION), F, F);
    assert!(parse_to_r(&pt, Some(F)).is_ok());
    pt[7] = flags::KEYFRAME | flags::DROPPABLE;
    assert_eq!(parse_to_r(&pt, Some(F)), Err(WireError::Range));
    pt[7] = 0x10;
    assert_eq!(parse_to_r(&pt, Some(F)), Err(WireError::Reserved));
    pt[7] = 0;
    pt[1] = 1;
    assert_eq!(
        parse_to_r(&pt, Some(F)),
        Err(WireError::Reserved),
        "reserved common byte"
    );
    // The zero bytes after the last fragment.
    let mut pt = video_pt(&head(len, 2, 0), F, F);
    let last = pt.len() - 1;
    pt[last] = 1;
    assert_eq!(parse_to_r(&pt, Some(F)), Err(WireError::Reserved));
    // A viewer in the group: fragments of Fg everywhere, also in a unicast
    // retransmission whose field of F bytes ends with zero bytes.
    let h = head(u32::try_from(FG * 3).unwrap(), 1, flags::RETRANSMISSION);
    let mut pt = video_pt(&h, FG, F);
    let ToR::Video(v) = parse_to_r(&pt, Some(FG)).unwrap().1 else {
        panic!()
    };
    assert_eq!(v.data.len(), FG);
    pt[26 + FG] = 9;
    assert_eq!(parse_to_r(&pt, Some(FG)), Err(WireError::Reserved));
    // A field shorter than the fragment size, or no video size at all.
    let pt = video_pt(&head(100, 0, 0), FG, FG);
    assert_eq!(parse_to_r(&pt, Some(F)), Err(WireError::Length));
    assert_eq!(parse_to_r(&pt, None), Err(WireError::Length));
    // The writer refuses what the parser refuses.
    let mut out = vec![0u8; 26 + F];
    assert_eq!(
        encode_video(0, &head(0, 0, 0), &[], F, &mut out),
        Err(WireError::Range)
    );
    assert_eq!(
        encode_video(0, &head(10, 0, 0), &[1; 9], F, &mut out),
        Err(WireError::Length)
    );
}

#[test]
fn audio_and_probe() {
    // A = 216 at 128 kbit/s with frames of 10 ms: an Opus frame of 160.
    let opus = [0x5Au8; 160];
    let a = Audio {
        epoch: 7,
        position: 48_000,
        capture: 123,
        opus: &opus,
    };
    let mut pt = [0u8; 216 - 32];
    encode_audio(5, &a, &mut pt).unwrap();
    let (sent, got) = parse_to_r(&pt, None).unwrap();
    assert_eq!(sent, 5);
    assert_eq!(got, ToR::Audio(a));
    // The epoch first: an AUDIO comes back also in a datagram of the size D.
    let mut big = vec![0u8; D - 32];
    let opus_d = vec![1u8; D - 56];
    encode_audio(5, &Audio { opus: &opus_d, ..a }, &mut big).unwrap();
    assert!(matches!(parse_to_r(&big, Some(F)).unwrap().1, ToR::Audio(x) if x.epoch == 7));
    pt[7] = 1;
    assert_eq!(parse_to_r(&pt, None), Err(WireError::Reserved));
    assert_eq!(encode_audio(5, &a, &mut [0u8; 100]), Err(WireError::Length));
    // PROBE: zero bytes, and only in a datagram of the video size.
    let mut p = vec![0u8; D - 32];
    encode_probe(9, &mut p).unwrap();
    assert_eq!(parse_to_r(&p, Some(F)).unwrap(), (9, ToR::Probe));
    assert_eq!(parse_to_r(&p, None), Err(WireError::Length));
    p[100] = 1;
    assert_eq!(parse_to_r(&p, Some(F)), Err(WireError::Reserved));
    // The types of R and unknown types, towards R.
    for t in [
        0u8,
        kind::REPORT,
        kind::NACK,
        kind::RECOVER,
        kind::PUNCH,
        8,
        0xFF,
    ] {
        let mut x = vec![0u8; D - 32];
        x[0] = t;
        assert_eq!(parse_to_r(&x, Some(F)), Err(WireError::Header), "{t}");
    }
}

fn to_t(body: &ToT) -> [u8; TO_T_PLAIN] {
    encode_to_t(0x0102_0304, body).unwrap()
}

#[test]
fn the_returns_of_r() {
    let rep = Report {
        highest: u32::MAX,
        received: u16::MAX,
        lost: 1,
        bytes: 2,
        interval: 3,
        queue: 4,
        echo: 5,
        held: 6,
        last_frame: 7,
    };
    for body in [
        ToT::Report(rep),
        ToT::Report(Report::default()),
        ToT::Punch,
        ToT::Recover(Recover {
            config: 255,
            reason: 3,
            last_good: 9,
        }),
        ToT::Nack(
            Nack::new(&[NackEntry {
                frame: 1,
                first: 0,
                count: 1,
            }])
            .unwrap(),
        ),
        ToT::Nack(
            Nack::new(
                &[NackEntry {
                    frame: 2,
                    first: 8191,
                    count: NACK_TO_END,
                }; 27],
            )
            .unwrap(),
        ),
    ] {
        let pt = to_t(&body);
        assert_eq!(parse_to_t(&pt).unwrap(), (0x0102_0304, body));
    }
    // A NACK of 27 entries uses 217 bytes of the 218.
    let full = to_t(&ToT::Nack(
        Nack::new(
            &[NackEntry {
                frame: u32::MAX,
                first: 1,
                count: 1,
            }; 27],
        )
        .unwrap(),
    ));
    assert_eq!(full[6], 27);
    assert_eq!(full[6 + 217..], [0]);
    // Sections 25.3 and 25.4: the limits of an entry and of k.
    let entry = |first: u16, count: u16| NackEntry {
        frame: 0,
        first,
        count,
    };
    assert!(entry(8000, 192).check().is_ok());
    assert_eq!(entry(8000, 193).check(), Err(WireError::Range));
    assert_eq!(entry(8192, NACK_TO_END).check(), Err(WireError::Range));
    assert_eq!(entry(0, 0).check(), Err(WireError::Range));
    assert_eq!(Nack::new(&[]), Err(WireError::Range));
    assert_eq!(Nack::new(&[entry(0, 1); 28]), Err(WireError::Range));
    let mut pt = to_t(&ToT::Nack(Nack::new(&[entry(0, 1)]).unwrap()));
    pt[6] = 0;
    assert_eq!(parse_to_t(&pt), Err(WireError::Range), "k = 0");
    pt[6] = 28;
    assert_eq!(parse_to_t(&pt), Err(WireError::Range), "k = 28");
    pt[6] = 2;
    assert_eq!(
        parse_to_t(&pt),
        Err(WireError::Range),
        "a second entry of count 0"
    );
    let mut pt = to_t(&ToT::Nack(Nack::new(&[entry(0, 1)]).unwrap()));
    pt[6 + 9] = 1;
    assert_eq!(
        parse_to_t(&pt),
        Err(WireError::Reserved),
        "a byte after the entries"
    );
    // RECOVER: reasons 1 to 3.
    let mut pt = to_t(&ToT::Recover(Recover {
        config: 0,
        reason: 1,
        last_good: 0,
    }));
    for (r, ok) in [(0u8, false), (1, true), (2, true), (3, true), (4, false)] {
        pt[7] = r;
        assert_eq!(parse_to_t(&pt).is_ok(), ok, "{r}");
    }
    // PUNCH: all zero after the common bytes; the types of T are refused.
    let mut pt = to_t(&ToT::Punch);
    pt[223] = 1;
    assert_eq!(parse_to_t(&pt), Err(WireError::Reserved));
    for t in [0u8, kind::VIDEO, kind::AUDIO, kind::PROBE, 8] {
        let mut x = [0u8; TO_T_PLAIN];
        x[0] = t;
        assert_eq!(parse_to_t(&x), Err(WireError::Header), "{t}");
    }
    // REPORT with a byte after it.
    let mut pt = to_t(&ToT::Report(rep));
    pt[6 + 26] = 1;
    assert_eq!(parse_to_t(&pt), Err(WireError::Reserved));
}

fn group_bytes(family: u8, addr: [u8; 16], dg: u16) -> [u8; 100] {
    let mut b = [0u8; 100];
    b[..4].copy_from_slice(&9u32.to_be_bytes());
    b[4..8].copy_from_slice(&3u32.to_be_bytes());
    b[8..16].copy_from_slice(&1000u64.to_be_bytes());
    b[16..48].fill(0x11);
    b[48..80].fill(0x22);
    b[80] = 15;
    b[81] = family;
    b[82..98].copy_from_slice(&addr);
    b[98..].copy_from_slice(&dg.to_be_bytes());
    b
}

fn v4(a: [u8; 4]) -> [u8; 16] {
    let mut x = [0u8; 16];
    x[12..].copy_from_slice(&a);
    x
}

fn v6(low: u32) -> [u8; 16] {
    let mut x = [0u8; 16];
    x[0] = 0xFF;
    x[1] = 0x12;
    x[12..].copy_from_slice(&low.to_be_bytes());
    x
}

#[test]
fn group_frames() {
    let range = Err(WireError::Range);
    for (family, addr) in [
        (4, v4([239, 255, 0, 0])),
        (4, v4([239, 255, 254, 255])),
        (6, v6(0x8000_0000)),
        (6, v6(u32::MAX)),
    ] {
        let b = group_bytes(family, addr, 1200);
        let g = GroupFrame::parse(&b).unwrap();
        assert_eq!(g.key, &[0x11; 32]);
        assert_eq!(g.tag_key, &[0x22; 32]);
        assert_eq!(*g.encode().unwrap(), b);
    }
    assert_eq!(
        GroupFrame::parse(&group_bytes(4, v4([239, 255, 1, 2]), 576))
            .unwrap()
            .addr,
        GroupAddr::V4([239, 255, 1, 2])
    );
    // The ranges of the address (27.4).
    for (family, addr) in [
        (4, v4([239, 255, 255, 250])),
        (4, v4([239, 254, 0, 1])),
        (4, v4([224, 0, 0, 251])),
        (6, v6(0x7FFF_FFFF)),
    ] {
        assert_eq!(
            GroupFrame::parse(&group_bytes(family, addr, 1200)).map(|_| ()),
            range
        );
    }
    let mut a = v6(0x8000_0001);
    a[1] = 0x02;
    assert_eq!(
        GroupFrame::parse(&group_bytes(6, a, 1200)).map(|_| ()),
        range,
        "ff02::"
    );
    let mut a = v6(0x8000_0001);
    a[7] = 1;
    assert_eq!(
        GroupFrame::parse(&group_bytes(6, a, 1200)).map(|_| ()),
        range,
        "middle bits"
    );
    let mut a = v4([239, 255, 0, 1]);
    a[0] = 1;
    assert_eq!(
        GroupFrame::parse(&group_bytes(4, a, 1200)).map(|_| ()),
        Err(WireError::Reserved),
        "the first 12 bytes of an IPv4"
    );
    assert_eq!(
        GroupFrame::parse(&group_bytes(5, v4([239, 255, 0, 1]), 1200)).map(|_| ()),
        range
    );
    // Id, next counter, slot, Dg.
    let ok = group_bytes(4, v4([239, 255, 0, 1]), 1200);
    let mut b = ok;
    b[..4].fill(0);
    assert_eq!(GroupFrame::parse(&b).map(|_| ()), range, "id 0");
    let mut b = ok;
    b[8..16].copy_from_slice(&(1u64 << 60).to_be_bytes());
    assert_eq!(
        GroupFrame::parse(&b).map(|_| ()),
        range,
        "next counter 2^60"
    );
    let mut b = ok;
    b[80] = 16;
    assert_eq!(GroupFrame::parse(&b).map(|_| ()), range, "slot 16");
    for dg in [575u16, 1401] {
        assert_eq!(
            GroupFrame::parse(&group_bytes(4, v4([239, 255, 0, 1]), dg)).map(|_| ()),
            range
        );
    }
    // The keys are not shown.
    let shown = format!("{:?}", GroupFrame::parse(&ok).unwrap());
    assert!(!shown.contains("17, 17"), "{shown}");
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
    let mut rng = Rng(0x4D45_4449_4131);
    let mut parsed = [0u32; 3];
    for i in 0..30_000u32 {
        // Towards T: a valid datagram with a byte changed, or random bytes.
        let mut pt = match i % 3 {
            0 => to_t(&ToT::Report(Report {
                highest: u32::try_from(rng.next() >> 32).unwrap(),
                ..Report::default()
            })),
            1 => to_t(&ToT::Nack(
                Nack::new(
                    &[NackEntry {
                        frame: 1,
                        first: u16::try_from(rng.next() % 8192).unwrap(),
                        count: 1,
                    }; 3],
                )
                .unwrap(),
            )),
            _ => {
                let mut x = [0u8; TO_T_PLAIN];
                for b in x.iter_mut().take(40) {
                    *b = u8::try_from(rng.next() % 256).unwrap();
                }
                x[0] = u8::try_from(rng.next() % 8).unwrap();
                x[1] = 0;
                x
            }
        };
        let at = usize::try_from(rng.next() % 40).unwrap();
        pt[at] ^= 1 << (rng.next() % 8);
        if let Ok((sent, body)) = parse_to_t(&pt) {
            assert_eq!(encode_to_t(sent, &body).unwrap(), pt);
            parsed[0] += 1;
        }
        // Towards R: a VIDEO or a GROUP with a byte changed.
        let len = u32::try_from(1 + rng.next() % u64::try_from(F * 4).unwrap()).unwrap();
        let h = head(
            len,
            u16::try_from(rng.next() % 4).unwrap()
                % u16::try_from(len.div_ceil(u32::try_from(F).unwrap())).unwrap(),
            0,
        );
        let mut v = video_pt(&h, F, F);
        let at = usize::try_from(rng.next() % u64::try_from(v.len()).unwrap()).unwrap();
        v[at] ^= 1 << (rng.next() % 8);
        if let Ok((sent, ToR::Video(x))) = parse_to_r(&v, Some(F)) {
            let mut out = vec![0u8; v.len()];
            encode_video(sent, &x.head, x.data, F, &mut out).unwrap();
            assert_eq!(out, v);
            parsed[1] += 1;
        }
        let mut g = group_bytes(4, v4([239, 255, 3, 4]), 1300);
        let at = usize::try_from(rng.next() % 100).unwrap();
        g[at] ^= 1 << (rng.next() % 8);
        if let Ok(x) = GroupFrame::parse(&g) {
            assert_eq!(*x.encode().unwrap(), g);
            parsed[2] += 1;
        }
    }
    assert!(parsed.iter().all(|&n| n > 3000), "{parsed:?}");
}

#[test]
fn the_frame_of_a_video_before_its_fragment_size() {
    use wfss_wire::media::{VideoHead, encode_video, peek_video};
    let h = VideoHead {
        config: 2,
        flags: 0x08,
        frame: 77,
        fragment: 1,
        len: 3000,
        capture: 5,
    };
    let mut pt = vec![0u8; 1200 - 32];
    encode_video(9, &h, &[1u8; 1010], 1010, &mut pt).unwrap();
    assert_eq!(peek_video(&pt), Some((77, 0x08)));
    pt[0] = 2;
    assert_eq!(peek_video(&pt), None);
    assert_eq!(peek_video(&pt[..5]), None);
}
