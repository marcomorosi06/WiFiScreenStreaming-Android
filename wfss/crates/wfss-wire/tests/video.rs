// Tests of the checks before the decoder (section 24.5 of the
// specification, section 24.6): real streams of x264 and x265 pass, with the
// fields that ffmpeg reads in them (tests/data/video); every rule of Annex
// B, of the NAL headers and types and of their places; the profiles, the
// sizes, the levels and the ids of the parameter sets; the parameter sets
// of the builders read back field by field.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    clippy::many_single_char_names,
    clippy::cloned_ref_to_slice_refs,
    missing_docs,
    reason = "test code"
)]

use wfss_wire::video::{
    Expect, H264, H265, Head265, InForce, Nals, Pps264, Pps265, Refused, Sps264, Sps265, Vps265,
    check_frame, check_keyframe, level_264, level_265,
};
use wfss_wire::video_build::{self as b, Ps265, Shape, Writer};

/// The frames of a fixture: the flag byte and the frame.
fn fixture(bytes: &[u8]) -> Vec<(u8, Vec<u8>)> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let flag = bytes[at];
        let len = usize::try_from(u32::from_be_bytes(
            bytes[at + 1..at + 5].try_into().unwrap(),
        ))
        .unwrap();
        out.push((flag, bytes[at + 5..at + 5 + len].to_vec()));
        at += 5 + len;
    }
    out
}

/// Every frame of a stream through the checks, as R does.
fn run(e: Expect, frames: &[(u8, Vec<u8>)]) -> Result<usize, (usize, Refused)> {
    let mut force = None;
    for (i, (flag, f)) in frames.iter().enumerate() {
        if *flag == b'k' {
            force = Some(check_keyframe(&e, &f[6..]).map_err(|x| (i, x))?);
        } else {
            check_frame(&e, force.as_ref().unwrap(), *flag == b'd', f).map_err(|x| (i, x))?;
        }
    }
    Ok(frames.len())
}

fn e264(width: u16, height: u16) -> Expect {
    Expect {
        codec: H264,
        width,
        height,
        fps: 30,
    }
}

fn e265(width: u16, height: u16) -> Expect {
    Expect {
        codec: H265,
        ..e264(width, height)
    }
}

/// The NAL units of a keyframe after its descriptor.
fn nals(au: &[u8]) -> Vec<&[u8]> {
    Nals::new(au).map(|x| x.unwrap().1).collect()
}

#[test]
fn real_streams_of_x264_and_x265_pass_with_the_fields_that_ffmpeg_reads() {
    let cases: [(&[u8], Expect, &str); 5] = [
        (
            include_bytes!("data/video/x264_cb_64x64.bin"),
            e264(64, 64),
            "knnnnnknnnnn",
        ),
        (
            include_bytes!("data/video/x264_high_64x64_b_slices_cqm.bin"),
            e264(64, 64),
            "kndndnkndndn",
        ),
        (
            include_bytes!("data/video/x264_main_96x72.bin"),
            e264(96, 72),
            "knnnnnknnnnn",
        ),
        (
            include_bytes!("data/video/x265_main_64x64_b_slices.bin"),
            e265(64, 64),
            "kndnndkndndn",
        ),
        (
            include_bytes!("data/video/x265_main_100x70.bin"),
            e265(100, 70),
            "knnnnnknnnnn",
        ),
    ];
    for (bytes, e, flags) in &cases {
        let frames = fixture(bytes);
        // The descriptor, which the media machine checks against CONFIG.
        let d = &frames[0].1;
        assert_eq!(d[0], e.codec);
        assert_eq!(u16::from_be_bytes([d[2], d[3]]), e.width);
        assert_eq!(u16::from_be_bytes([d[4], d[5]]), e.height);
        let got: String = frames.iter().map(|f| char::from(f.0)).collect();
        assert_eq!(&got, flags);
        assert_eq!(run(*e, &frames), Ok(12));
    }
    // The fields, as `ffmpeg -bsf:v trace_headers` printed them.
    let f = fixture(cases[0].0);
    let ps = nals(&f[0].1[6..]);
    let s = Sps264::parse(ps[0]).unwrap();
    assert_eq!((s.profile, s.constraints & 0x40, s.level), (66, 0x40, 10));
    assert_eq!((s.width_mbs, s.height_mbs, s.refs), (4, 4, 1));
    let f = fixture(cases[1].0);
    let s = Sps264::parse(nals(&f[0].1[6..])[0]).unwrap();
    assert_eq!((s.profile, s.level, s.refs, s.chroma), (100, 10, 4, 1));
    let f = fixture(cases[2].0);
    let s = Sps264::parse(nals(&f[0].1[6..])[0]).unwrap();
    assert_eq!((s.profile, s.width_mbs, s.height_mbs), (77, 6, 5));
    assert_eq!((s.width, s.height), (96, 72), "80 lines cropped by 4 x 2");
    let f = fixture(cases[4].0);
    let ps = nals(&f[0].1[6..]);
    let v = Vps265::parse(ps[0]).unwrap();
    let s = Sps265::parse(ps[1]).unwrap();
    let p = Pps265::parse(ps[2]).unwrap();
    assert_eq!((v.id, v.subs, v.ptl.profile, v.ptl.level), (0, 0, 1, 30));
    assert_eq!(
        (s.ptl.profile, s.ptl.level, s.subs, s.min_cb),
        (1, 30, 0, 8)
    );
    assert_eq!(
        (s.coded_width, s.coded_height, s.width, s.height),
        (104, 72, 100, 70)
    );
    assert_eq!((p.id, p.sps), (0, 0));
    // x265 makes the second keyframe a CRA (open GOP): a random access
    // picture too.
    let f = fixture(cases[3].0);
    let kinds: Vec<u8> = nals(&f[6].1[6..])
        .iter()
        .map(|n| Head265::parse(n).unwrap().kind)
        .collect();
    assert_eq!(kinds[..3], [32, 33, 34]);
    assert!(kinds[3..].iter().all(|&k| k == 21), "{kinds:?}");
    // The same stream against another CONFIG: refused.
    assert_eq!(
        run(e264(64, 48), &fixture(cases[0].0)),
        Err((0, Refused::Size))
    );
    assert_eq!(
        run(e265(64, 64), &fixture(cases[0].0)),
        Err((0, Refused::Order))
    );
}

/// An access unit of `nals`, each after `00 00 00 01`.
fn au(nals: &[&[u8]]) -> Vec<u8> {
    let mut v = Vec::new();
    for n in nals {
        v.extend_from_slice(&[0, 0, 0, 1]);
        v.extend_from_slice(n);
    }
    v
}

fn sps264(s: &b::Sps264) -> Vec<u8> {
    let mut buf = [0u8; 1024];
    let n = s.write(&mut buf);
    assert!(n > 0);
    buf[..n].to_vec()
}

fn pps264(id: u32, sps: u32, groups: u32) -> Vec<u8> {
    let mut buf = [0u8; 256];
    let n = b::pps264(&mut buf, id, sps, groups);
    buf[..n].to_vec()
}

fn slice(codec: u8, kind: u8, r: u8, len: usize) -> Vec<u8> {
    let mut buf = vec![0u8; len + 2];
    let n = b::slice(&mut buf, codec, kind, r, 7, len);
    buf.truncate(n);
    buf
}

/// An H.264 keyframe after its descriptor, with these parameter sets.
fn key264(s: &b::Sps264, pps: &[u8], slices: &[Vec<u8>]) -> Vec<u8> {
    let sps = sps264(s);
    let mut v: Vec<&[u8]> = vec![&sps, pps];
    v.extend(slices.iter().map(Vec::as_slice));
    au(&v)
}

fn ps265(p: &Ps265) -> [Vec<u8>; 3] {
    let mut buf = [0u8; 1024];
    let n = p.vps(&mut buf);
    let v = buf[..n].to_vec();
    let n = p.sps(&mut buf);
    let s = buf[..n].to_vec();
    let n = p.pps(&mut buf);
    [v, s, buf[..n].to_vec()]
}

fn key265(p: &Ps265, slices: &[Vec<u8>]) -> Vec<u8> {
    let ps = ps265(p);
    let mut v: Vec<&[u8]> = ps.iter().map(Vec::as_slice).collect();
    v.extend(slices.iter().map(Vec::as_slice));
    au(&v)
}

#[test]
fn annex_b_start_codes_zero_bytes_and_emulation() {
    let e = e264(1280, 720);
    let f = InForce { top_layer: 0 };
    let s = slice(H264, 1, 2, 40);
    let ok = |x: &[u8]| check_frame(&e, &f, false, x);
    // 4 or 3 bytes of start code.
    assert_eq!(ok(&au(&[&s, &s])), Ok(()));
    let mut three = vec![0, 0, 1];
    three.extend_from_slice(&s);
    three.extend_from_slice(&[0, 0, 1]);
    three.extend_from_slice(&s);
    assert_eq!(ok(&three), Ok(()));
    // Not starting with a start code; a zero more before one; a zero at
    // the end; an empty unit.
    assert_eq!(ok(&s), Err(Refused::AnnexB));
    let mut five = vec![0, 0, 0, 0, 1];
    five.extend_from_slice(&s);
    assert_eq!(ok(&five), Err(Refused::AnnexB));
    let mut tail = au(&[&s]);
    tail.push(0);
    assert_eq!(ok(&tail), Err(Refused::AnnexB));
    let mut between = au(&[&s]);
    between.extend_from_slice(&[0, 0, 0, 0, 1]);
    between.extend_from_slice(&s);
    assert_eq!(ok(&between), Err(Refused::AnnexB));
    assert_eq!(ok(&[0, 0, 0, 1]), Err(Refused::AnnexB));
    assert_eq!(ok(&[0, 0, 0, 1, 0, 0, 1, 0x41, 9]), Err(Refused::AnnexB));
    assert_eq!(ok(&[]), Err(Refused::Frame));
    // Inside a unit: 00 00 00 and 00 00 02 never, 00 00 03 only before a
    // byte up to 3 or at the end.
    for (inner, want) in [
        (&[0x41, 9, 0, 0, 0, 9][..], Err(Refused::AnnexB)),
        (&[0x41, 9, 0, 0, 2, 9][..], Err(Refused::AnnexB)),
        (&[0x41, 9, 0, 0, 3, 4, 9][..], Err(Refused::AnnexB)),
        (&[0x41, 9, 0, 0, 3, 0, 9][..], Ok(())),
        (&[0x41, 9, 0, 0, 3, 3, 9][..], Ok(())),
        (&[0x41, 9, 0, 0, 3][..], Ok(())),
        (&[0x41, 9, 0, 0, 3, 0, 0, 3, 1][..], Ok(())),
    ] {
        assert_eq!(ok(&au(&[inner])), want, "{inner:?}");
    }
}

#[test]
fn the_emulation_prevention_bytes_are_skipped_in_a_parameter_set() {
    // profile 0, constraints 0, then level 1 after 00 00 03: without the
    // skip the level would read 3.
    let mut w = [0u8; 64];
    let mut x = Writer::new(&mut w);
    x.bits(0x67, 8);
    x.bits(0, 16);
    x.bits(1, 8);
    x.ue(0);
    for v in [0, 0, 2, 1] {
        x.ue(v);
    }
    x.bit(false);
    x.ue(79);
    x.ue(44);
    x.bit(true);
    x.bit(true);
    x.bit(false);
    x.bit(false);
    let n = x.finish();
    assert_eq!(&w[..5], &[0x67, 0, 0, 3, 1]);
    let s = Sps264::parse(&w[..n]).unwrap();
    assert_eq!((s.profile, s.constraints, s.level), (0, 0, 1));
    assert_eq!((s.width_mbs, s.height_mbs), (80, 45));
    assert_eq!(
        check_keyframe(&e264(1280, 720), &key264_raw(&w[..n])),
        Err(Refused::Profile)
    );
}

fn key264_raw(sps: &[u8]) -> Vec<u8> {
    au(&[sps, &pps264(0, 0, 0), &slice(H264, 5, 3, 30)])
}

#[test]
fn h264_the_types_and_their_places() {
    let e = e264(1280, 720);
    let s = b::Sps264::main(1280, 720, 30);
    let pps = pps264(0, 0, 0);
    let idr = slice(H264, 5, 3, 50);
    let p = slice(H264, 1, 2, 50);
    let key = |slices: &[Vec<u8>]| check_keyframe(&e, &key264(&s, &pps, slices));
    assert_eq!(key(&[idr.clone()]), Ok(InForce { top_layer: 0 }));
    assert_eq!(
        key(&[idr.clone(), idr.clone(), idr.clone()]),
        Ok(InForce { top_layer: 0 })
    );
    // A keyframe is IDR, all its slices; no slice at all is no frame.
    assert_eq!(key(&[p.clone()]), Err(Refused::Frame));
    assert_eq!(key(&[idr.clone(), p.clone()]), Err(Refused::Frame));
    assert_eq!(key(&[]), Err(Refused::Frame));
    // SEI, delimiter, end of sequence and stream, filler, data
    // partitions, SVC and MVC: closed, anywhere.
    for kind in [2, 3, 4, 6, 9, 10, 11, 12, 13, 14, 15, 19, 20, 21] {
        let x = slice(H264, kind, 0, 10);
        assert_eq!(key(&[idr.clone(), x.clone()]), Err(Refused::Kind), "{kind}");
        let f = InForce { top_layer: 0 };
        assert_eq!(
            check_frame(&e, &f, false, &au(&[&p, &x])),
            Err(Refused::Kind),
            "{kind}"
        );
    }
    // Parameter sets only at the head of a keyframe, in order, each after
    // 00 00 00 01, once each.
    let f = InForce { top_layer: 0 };
    let sps = sps264(&s);
    assert_eq!(
        check_frame(&e, &f, false, &au(&[&sps, &p])),
        Err(Refused::Kind)
    );
    assert_eq!(key(&[idr.clone(), pps.clone()]), Err(Refused::Kind));
    assert_eq!(
        check_keyframe(&e, &au(&[&pps, &sps, &idr])),
        Err(Refused::Order)
    );
    assert_eq!(
        check_keyframe(&e, &au(&[&sps, &sps, &idr])),
        Err(Refused::Order)
    );
    assert_eq!(check_keyframe(&e, &au(&[&sps, &idr])), Err(Refused::Order));
    assert_eq!(check_keyframe(&e, &au(&[&idr])), Err(Refused::Order));
    assert_eq!(
        check_keyframe(&e, &au(&[&sps])),
        Err(Refused::Order),
        "cut short"
    );
    assert_eq!(check_keyframe(&e, &[]), Err(Refused::Order));
    let mut three = vec![0, 0, 1];
    three.extend_from_slice(&sps);
    three.extend_from_slice(&au(&[&pps, &idr]));
    assert_eq!(check_keyframe(&e, &three), Err(Refused::Order));
    // Other frames: slices of one type; IDR allowed; a droppable frame is
    // not a reference.
    let ok = |d: bool, x: &[&[u8]]| check_frame(&e, &f, d, &au(x));
    assert_eq!(ok(false, &[&p, &p]), Ok(()));
    assert_eq!(ok(false, &[&idr]), Ok(()));
    assert_eq!(ok(false, &[&p, &idr]), Err(Refused::Frame));
    let n = slice(H264, 1, 0, 30);
    assert_eq!(ok(true, &[&n, &n]), Ok(()));
    assert_eq!(ok(true, &[&n, &p]), Err(Refused::Frame));
    assert_eq!(ok(true, &[&idr]), Err(Refused::Frame));
    // Headers: the forbidden bit; IDR and parameter sets are references.
    let mut bad = p.clone();
    bad[0] |= 0x80;
    assert_eq!(ok(false, &[&bad]), Err(Refused::Header));
    assert_eq!(ok(false, &[&slice(H264, 5, 0, 30)]), Err(Refused::Header));
    let mut sps0 = sps.clone();
    sps0[0] &= 0x1F;
    assert_eq!(
        check_keyframe(&e, &au(&[&sps0, &pps, &idr])),
        Err(Refused::Header)
    );
    let mut pps0 = pps.clone();
    pps0[0] &= 0x1F;
    assert_eq!(
        check_keyframe(&e, &au(&[&sps, &pps0, &idr])),
        Err(Refused::Header)
    );
    // A codec that is none of the two.
    let other = Expect { codec: 3, ..e };
    assert_eq!(
        check_keyframe(&other, &key264(&s, &pps, &[idr])),
        Err(Refused::Kind)
    );
    assert_eq!(
        check_frame(&other, &f, false, &au(&[&p])),
        Err(Refused::Kind)
    );
}

#[test]
fn h264_profiles_chroma_depth_and_slice_groups() {
    let e = e264(1280, 720);
    let base = b::Sps264::main(1280, 720, 30);
    let pps = pps264(0, 0, 0);
    let idr = slice(H264, 5, 3, 50);
    let k = |s: b::Sps264| check_keyframe(&e, &key264(&s, &pps, &[idr.clone()]));
    assert_eq!(k(base).map(|_| ()), Ok(()));
    // Constrained Baseline is 66 with constraint_set1_flag.
    assert_eq!(
        k(b::Sps264 {
            profile: 66,
            constraints: 0x40,
            ..base
        })
        .map(|_| ()),
        Ok(())
    );
    assert_eq!(
        k(b::Sps264 {
            profile: 66,
            constraints: 0x80,
            ..base
        }),
        Err(Refused::Profile)
    );
    assert_eq!(
        k(b::Sps264 {
            profile: 100,
            ..base
        })
        .map(|_| ()),
        Ok(())
    );
    assert_eq!(
        k(b::Sps264 {
            profile: 100,
            scaling: true,
            ..base
        })
        .map(|_| ()),
        Ok(())
    );
    for p in [88, 110, 122, 244, 44, 118, 128] {
        assert_eq!(
            k(b::Sps264 { profile: p, ..base }),
            Err(Refused::Profile),
            "{p}"
        );
    }
    for c in [0, 2, 3] {
        assert_eq!(
            k(b::Sps264 {
                profile: 100,
                chroma: c,
                ..base
            }),
            Err(Refused::Profile)
        );
    }
    assert_eq!(
        k(b::Sps264 {
            profile: 100,
            depth: 2,
            ..base
        }),
        Err(Refused::Profile)
    );
    assert_eq!(
        k(b::Sps264 {
            constraints: 0x01,
            ..base
        }),
        Err(Refused::Syntax)
    );
    // Slice groups (FMO) are in none of the profiles allowed.
    let fmo = pps264(0, 0, 1);
    assert_eq!(
        check_keyframe(&e, &key264(&base, &fmo, &[idr.clone()])),
        Err(Refused::Profile)
    );
    // The PPS names the SPS before it.
    let other = pps264(0, 1, 0);
    assert_eq!(
        check_keyframe(&e, &key264(&base, &other, &[idr.clone()])),
        Err(Refused::Ids)
    );
    let s5 = b::Sps264 { id: 5, ..base };
    assert_eq!(
        check_keyframe(&e, &key264(&s5, &pps264(9, 5, 0), &[idr])).map(|_| ()),
        Ok(())
    );
}

#[test]
fn h264_sizes_and_levels() {
    let pps = pps264(0, 0, 0);
    let idr = slice(H264, 5, 3, 50);
    let k = |e: Expect, s: b::Sps264| check_keyframe(&e, &key264(&s, &pps, &[idr.clone()]));
    // 1080 lines: 68 rows cropped by 8 lines; also as fields.
    let s = b::Sps264::main(1920, 1080, 30);
    assert_eq!(k(e264(1920, 1080), s).map(|_| ()), Ok(()));
    assert_eq!(
        k(
            e264(1920, 1080),
            b::Sps264 {
                frames_only: false,
                ..s
            }
        )
        .map(|_| ()),
        Ok(())
    );
    assert_eq!(k(e264(1920, 1088), s), Err(Refused::Size));
    assert_eq!(k(e264(1904, 1080), s), Err(Refused::Size));
    // A coded size a macroblock beyond, cropped to CONFIG, at the right or
    // at the bottom: too far; with fields two rows of macroblocks are one
    // row of pairs, and less than that passes.
    let pad = b::Sps264 { pad_mbs: 1, ..s };
    assert_eq!(k(e264(1920, 1080), pad), Err(Refused::Size));
    let pad = b::Sps264 { pad_rows: 1, ..s };
    assert_eq!(k(e264(1920, 1080), pad), Err(Refused::Size));
    let fields = b::Sps264 {
        frames_only: false,
        ..b::Sps264::main(1920, 1072, 30)
    };
    assert_eq!(
        k(e264(1920, 1072), fields).map(|_| ()),
        Ok(()),
        "16 lines of slack"
    );
    assert_eq!(
        k(
            e264(1920, 1072),
            b::Sps264 {
                pad_rows: 1,
                ..fields
            }
        ),
        Err(Refused::Size)
    );
    // The levels: the lowest that holds the sizes at the fps.
    for (w, h, fps, want) in [
        (64, 64, 30, 10),
        (176, 144, 15, 10),
        (176, 144, 30, 11),
        (640, 480, 30, 30),
        (1280, 720, 30, 31),
        (1280, 720, 60, 32),
        (1366, 768, 30, 32),
        (1920, 1080, 30, 40),
        (1920, 1080, 60, 42),
        (2560, 1440, 30, 50),
        (3840, 2160, 30, 51),
        (3840, 2160, 60, 52),
        (8192, 4320, 30, 60),
        (8192, 4320, 144, 62),
        // A side within the square root of 8 MaxFS: 512 macroblocks wide
        // need 32768, level 5.1, at any rate.
        (8192, 16, 1, 51),
        (16, 8192, 1, 51),
    ] {
        let (wm, hm) = (u32::from(w).div_ceil(16), u32::from(h).div_ceil(16));
        assert_eq!(level_264(wm, hm, fps), want, "{w}x{h}@{fps}");
        let e = Expect { fps, ..e264(w, h) };
        let s = b::Sps264::main(w, h, fps);
        assert_eq!(k(e, s).map(|_| ()), Ok(()), "{w}x{h}@{fps}");
        if want < 62 {
            // One level above: refused; any one below: allowed.
            let up = [
                10, 11, 12, 13, 20, 21, 22, 30, 31, 32, 40, 41, 42, 50, 51, 52, 60, 61, 62,
            ]
            .into_iter()
            .find(|&l| l > want)
            .unwrap();
            assert_eq!(
                k(e, b::Sps264 { level: up, ..s }),
                Err(Refused::Level),
                "{w}x{h}"
            );
            assert_eq!(k(e, b::Sps264 { level: 10, ..s }).map(|_| ()), Ok(()));
        }
    }
    // Level 1b: 11 with constraint_set3_flag in 66 and 77, 9 in 100; it is
    // above level 1, which is what 64 x 64 at 30 fps needs.
    let e = e264(64, 64);
    let s = b::Sps264::main(64, 64, 30);
    assert_eq!(
        k(
            e,
            b::Sps264 {
                level: 11,
                constraints: 0x10,
                ..s
            }
        ),
        Err(Refused::Level)
    );
    assert_eq!(
        k(
            Expect { fps: 120, ..e },
            b::Sps264 {
                level: 11,
                constraints: 0x10,
                ..s
            }
        )
        .map(|_| ()),
        Ok(())
    );
    assert_eq!(k(e, b::Sps264 { level: 9, ..s }), Err(Refused::Level));
    assert_eq!(
        k(
            Expect { fps: 120, ..e },
            b::Sps264 {
                profile: 100,
                level: 9,
                ..s
            }
        )
        .map(|_| ()),
        Ok(())
    );
    for bad in [0, 14, 23, 33, 43, 53, 63, 255] {
        assert_eq!(
            k(e, b::Sps264 { level: bad, ..s }),
            Err(Refused::Level),
            "{bad}"
        );
    }
}

#[test]
fn h264_fields_out_of_range_and_short_units() {
    let s = b::Sps264::main(1280, 720, 30);
    let full = sps264(&s);
    for n in 1..full.len() - 1 {
        assert_eq!(Sps264::parse(&full[..n]), Err(Refused::Syntax), "{n}");
    }
    assert_eq!(
        Sps264::parse(&sps264(&b::Sps264 { id: 32, ..s })),
        Err(Refused::Syntax)
    );
    assert_eq!(
        Sps264::parse(&sps264(&b::Sps264 { poc_type: 3, ..s })),
        Err(Refused::Syntax)
    );
    assert_eq!(
        Sps264::parse(&sps264(&b::Sps264 { refs: 17, ..s })),
        Err(Refused::Syntax)
    );
    assert!(
        Sps264::parse(&sps264(&b::Sps264 {
            refs: 16,
            poc_type: 1,
            ..s
        }))
        .is_ok()
    );
    assert_eq!(Pps264::parse(&pps264(256, 0, 0)), Err(Refused::Syntax));
    assert_eq!(Pps264::parse(&pps264(0, 32, 0)), Err(Refused::Syntax));
    // A ue(v) of 32 leading zeros.
    let mut w = [0u8; 16];
    w[0] = 0x67;
    w[1..4].copy_from_slice(&[77, 0, 31]);
    w[4..9].copy_from_slice(&[0, 0, 0, 0, 0x80]);
    assert_eq!(Sps264::parse(&w[..9]), Err(Refused::Syntax));
    // A cropping that takes the whole picture.
    let mut buf = [0u8; 64];
    let mut x = Writer::new(&mut buf);
    x.bits(0x67, 8);
    x.bits(77, 8);
    x.bits(0, 8);
    x.bits(31, 8);
    x.ue(0);
    for v in [0, 0, 2, 1] {
        x.ue(v);
    }
    x.bit(false);
    x.ue(0);
    x.ue(0);
    x.bit(true);
    x.bit(true);
    x.bit(true);
    for v in [0, 8, 0, 0] {
        x.ue(v);
    }
    x.bit(false);
    let n = x.finish();
    assert_eq!(Sps264::parse(&buf[..n]), Err(Refused::Syntax));
}

#[test]
fn h265_the_types_their_places_and_the_temporal_ids() {
    let e = e265(1280, 720);
    let p = Ps265::main(1280, 720, 30);
    let idr = slice(H265, 19, 0, 40);
    let key = |p: &Ps265, s: &[Vec<u8>]| check_keyframe(&e, &key265(p, s));
    assert_eq!(key(&p, &[idr.clone()]), Ok(InForce { top_layer: 0 }));
    for k in 16..=21 {
        assert!(key(&p, &[slice(H265, k, 0, 40)]).is_ok(), "{k}");
    }
    assert_eq!(key(&p, &[slice(H265, 1, 0, 40)]), Err(Refused::Frame));
    assert_eq!(
        key(&p, &[idr.clone(), slice(H265, 21, 0, 40)]),
        Err(Refused::Frame)
    );
    // Reserved, SEI, delimiters, end of sequence and of stream, filler,
    // unspecified: closed.
    for kind in [
        10, 11, 12, 13, 14, 15, 22, 23, 24, 31, 35, 36, 37, 38, 39, 40, 41, 47, 48, 63,
    ] {
        assert_eq!(
            key(&p, &[idr.clone(), slice(H265, kind, 0, 10)]),
            Err(Refused::Kind)
        );
    }
    // The parameter sets: VPS, SPS, PPS, at the head only.
    let [v, s, pp] = ps265(&p);
    for order in [[&s, &v, &pp], [&v, &pp, &s], [&v, &s, &s]] {
        let mut x: Vec<&[u8]> = order.iter().map(|y| y.as_slice()).collect();
        x.push(&idr);
        assert_eq!(check_keyframe(&e, &au(&x)), Err(Refused::Order));
    }
    assert_eq!(key(&p, &[idr.clone(), pp.clone()]), Err(Refused::Kind));
    assert_eq!(
        check_keyframe(&e, &au(&[&v, &s])),
        Err(Refused::Order),
        "cut short"
    );
    let f1 = InForce { top_layer: 1 };
    let f0 = InForce { top_layer: 0 };
    let other = |f: &InForce, d: bool, x: &[&[u8]]| check_frame(&e, f, d, &au(x));
    assert_eq!(
        other(&f0, false, &[&s, &slice(H265, 1, 0, 9)]),
        Err(Refused::Kind)
    );
    // Layer 0 only; temporal ids within the SPS, 0 for random access, not
    // 0 for TSA and STSA; nuh_temporal_id_plus1 0 never.
    let mut layer = slice(H265, 1, 0, 9);
    layer[1] |= 0x08;
    assert_eq!(other(&f0, false, &[&layer]), Err(Refused::Header));
    assert_eq!(
        other(&f0, false, &[&slice(H265, 1, 1, 9)]),
        Err(Refused::Header)
    );
    assert_eq!(other(&f1, false, &[&slice(H265, 1, 1, 9)]), Ok(()));
    assert_eq!(
        other(&f1, false, &[&slice(H265, 19, 1, 9)]),
        Err(Refused::Header)
    );
    assert_eq!(
        other(&f1, false, &[&slice(H265, 3, 0, 9)]),
        Err(Refused::Header)
    );
    assert_eq!(other(&f1, false, &[&slice(H265, 3, 1, 9)]), Ok(()));
    let mut zero = slice(H265, 1, 0, 9);
    zero[1] &= 0xF8;
    assert_eq!(other(&f0, false, &[&zero]), Err(Refused::Header));
    let mut forbidden = slice(H265, 1, 0, 9);
    forbidden[0] |= 0x80;
    assert_eq!(other(&f0, false, &[&forbidden]), Err(Refused::Header));
    let mut vps1 = v.clone();
    vps1[1] = 0x02;
    let x = au(&[&vps1, &s, &pp, &idr]);
    assert_eq!(check_keyframe(&e, &x), Err(Refused::Header));
    // One type per frame; droppable: an even type up to 8 of the top
    // sub-layer.
    assert_eq!(
        other(&f0, false, &[&slice(H265, 1, 0, 9), &slice(H265, 0, 0, 9)]),
        Err(Refused::Frame)
    );
    for k in [0, 2, 4, 6, 8] {
        let t = u8::from((2..=5).contains(&k));
        let f = InForce { top_layer: t };
        assert_eq!(other(&f, true, &[&slice(H265, k, t, 9)]), Ok(()), "{k}");
    }
    for k in [1, 3, 5, 7, 9, 19] {
        let t = u8::from((2..=5).contains(&k));
        let f = InForce { top_layer: t };
        assert_eq!(
            other(&f, true, &[&slice(H265, k, t, 9)]),
            Err(Refused::Frame),
            "{k}"
        );
    }
    assert_eq!(
        other(&f1, true, &[&slice(H265, 0, 0, 9)]),
        Err(Refused::Frame)
    );
    assert_eq!(other(&f1, true, &[&slice(H265, 0, 1, 9)]), Ok(()));
    // Sub-layers: the SPS sets the top one, within those of the VPS.
    let mut two = p;
    two.vps_subs = 2;
    two.subs = 2;
    assert_eq!(key(&two, &[idr.clone()]), Ok(InForce { top_layer: 2 }));
    let mut more = two;
    more.vps_subs = 1;
    assert_eq!(key(&more, &[idr]), Err(Refused::Syntax));
}

#[test]
fn h265_profile_tier_chroma_depth_ids() {
    let e = e265(1280, 720);
    let p = Ps265::main(1280, 720, 30);
    let idr = slice(H265, 19, 0, 40);
    let key = |p: &Ps265| check_keyframe(&e, &key265(p, &[idr.clone()]));
    assert!(key(&p).is_ok());
    let mut q = p;
    q.ptl.profile = 2;
    assert_eq!(key(&q), Err(Refused::Profile));
    let mut q = p;
    q.vps_ptl.profile = 2;
    assert_eq!(key(&q), Err(Refused::Profile));
    let mut q = p;
    q.ptl.tier = true;
    assert_eq!(key(&q), Err(Refused::Profile));
    let mut q = p;
    q.ptl.space = 1;
    assert_eq!(key(&q), Err(Refused::Profile));
    for c in [0, 2, 3] {
        let mut q = p;
        q.chroma = c;
        assert_eq!(key(&q), Err(Refused::Profile), "{c}");
    }
    let mut q = p;
    q.depth = 2;
    assert_eq!(key(&q), Err(Refused::Profile));
    let mut q = p;
    q.sps_vps = 1;
    assert_eq!(key(&q), Err(Refused::Ids));
    let mut q = p;
    q.pps_sps = 1;
    assert_eq!(key(&q), Err(Refused::Ids));
    let mut q = p;
    q.vps_id = 3;
    q.sps_vps = 3;
    q.sps_id = 7;
    q.pps_sps = 7;
    q.pps_id = 40;
    assert!(key(&q).is_ok());
    let mut q = p;
    q.sps_id = 16;
    q.pps_sps = 16;
    assert_eq!(key(&q), Err(Refused::Syntax));
    let mut q = p;
    q.pps_id = 64;
    assert_eq!(key(&q), Err(Refused::Syntax));
}

#[test]
fn h265_sizes_and_levels() {
    let idr = slice(H265, 19, 0, 40);
    let key = |e: Expect, p: &Ps265| check_keyframe(&e, &key265(p, &[idr.clone()]));
    let p = Ps265::main(1366, 768, 30);
    assert_eq!(p.coded(), (1368, 768));
    assert!(key(e265(1366, 768), &p).is_ok());
    assert_eq!(key(e265(1368, 768), &p), Err(Refused::Size));
    let mut pad = p;
    pad.pad_cbs = 1;
    assert_eq!(key(e265(1366, 768), &pad), Err(Refused::Size));
    let mut pad = p;
    pad.pad_rows = 1;
    assert_eq!(key(e265(1366, 768), &pad), Err(Refused::Size));
    // Coded sizes multiples of the minimum coding block; a decoded picture
    // buffer of at most 16.
    let mut odd = p;
    odd.coded_extra = 4;
    assert_eq!(key(e265(1366, 768), &odd), Err(Refused::Syntax));
    let mut dpb = p;
    dpb.dpb = 15;
    assert!(key(e265(1366, 768), &dpb).is_ok());
    dpb.dpb = 16;
    assert_eq!(key(e265(1366, 768), &dpb), Err(Refused::Syntax));
    let mut cb16 = Ps265::main(1366, 768, 30);
    cb16.min_cb = 1;
    assert_eq!(cb16.coded(), (1376, 768));
    assert!(key(e265(1366, 768), &cb16).is_ok());
    for (w, h, fps, want) in [
        (64, 64, 30, 30),
        (416, 240, 30, 60),
        (640, 360, 30, 63),
        (640, 480, 30, 90),
        (1280, 720, 30, 93),
        (1920, 1080, 30, 120),
        (1920, 1080, 60, 123),
        (3840, 2160, 30, 150),
        (3840, 2160, 60, 153),
        (3840, 2160, 120, 156),
        (8192, 4320, 30, 180),
        (8192, 4320, 144, 186),
        // 8192 samples wide need 8,388,608 in MaxLumaPs: level 5.
        (8192, 16, 1, 150),
        (16, 8192, 1, 150),
    ] {
        let p = Ps265::main(w, h, fps);
        let (cw, ch) = p.coded();
        assert_eq!(level_265(cw, ch, fps), want, "{w}x{h}@{fps}");
        let e = Expect { fps, ..e265(w, h) };
        assert!(key(e, &p).is_ok(), "{w}x{h}@{fps}");
        if want < 186 {
            let levels = [30, 60, 63, 90, 93, 120, 123, 150, 153, 156, 180, 183, 186];
            let up = levels.into_iter().find(|&l| l > want).unwrap();
            let mut q = p;
            q.ptl.level = up;
            assert_eq!(key(e, &q), Err(Refused::Level), "{w}x{h}@{fps}");
            let mut q = p;
            q.vps_ptl.level = up;
            assert_eq!(key(e, &q), Err(Refused::Level), "{w}x{h}@{fps}");
            let mut q = p;
            q.ptl.level = 30;
            q.vps_ptl.level = 30;
            assert!(key(e, &q).is_ok());
        }
    }
    let e = e265(1920, 1080);
    let mut q = Ps265::main(1920, 1080, 30);
    for bad in [0, 31, 120 + 1, 255] {
        q.ptl.level = bad;
        assert_eq!(key(e, &q), Err(Refused::Level), "{bad}");
    }
    // The levels of the sub-layers: valid, and not above the general one.
    let mut s = Ps265::main(1920, 1080, 30);
    s.subs = 2;
    s.vps_subs = 2;
    s.ptl.sub_levels = [Some(90), Some(120), None, None, None, None, None];
    assert!(key(e, &s).is_ok());
    s.ptl.sub_levels[1] = Some(123);
    assert_eq!(key(e, &s), Err(Refused::Level));
    s.ptl.sub_levels[1] = Some(91);
    assert_eq!(key(e, &s), Err(Refused::Level));
}

#[test]
fn h265_fields_out_of_range_and_short_units() {
    let p = Ps265::main(1280, 720, 30);
    let [v, s, pp] = ps265(&p);
    // Cut short: refused until the fields that the core reads are all
    // there (the rest goes to the decoder unread).
    let first = (2..=s.len())
        .find(|&n| Sps265::parse(&s[..n]).is_ok())
        .unwrap();
    assert!(first > 20 && first < s.len());
    for n in 2..first {
        assert_eq!(Sps265::parse(&s[..n]), Err(Refused::Syntax), "{n}");
    }
    let first = (2..=v.len())
        .find(|&n| Vps265::parse(&v[..n]).is_ok())
        .unwrap();
    assert!(first > 15);
    for n in 2..first {
        assert_eq!(Vps265::parse(&v[..n]), Err(Refused::Syntax), "{n}");
    }
    assert_eq!(Pps265::parse(&pp[..2]), Err(Refused::Syntax));
    // The VPS: one layer, the base layer flags, the reserved bits, at most
    // 7 sub-layers; written by hand.
    let vps = |internal: bool, layers: u32, subs: u32, reserved: u32| {
        let mut buf = [0u8; 128];
        let mut w = Writer::new(&mut buf);
        w.bits(0x4001, 16);
        w.bits(0, 4);
        w.bit(internal);
        w.bit(true);
        w.bits(layers, 6);
        w.bits(subs, 3);
        w.bit(true);
        w.bits(reserved, 16);
        for _ in 0..3 {
            w.bits(0, 32);
        }
        let n = w.finish();
        Vps265::parse(&buf[..n]).map(|_| ())
    };
    assert_eq!(vps(false, 0, 0, 0xFFFF), Err(Refused::Syntax));
    assert_eq!(vps(true, 1, 0, 0xFFFF), Err(Refused::Syntax));
    assert_eq!(vps(true, 0, 7, 0xFFFF), Err(Refused::Syntax));
    assert_eq!(vps(true, 0, 0, 0xFFFE), Err(Refused::Syntax));
    assert_eq!(vps(true, 0, 0, 0xFFFF), Ok(()));
}

/// A tiny generator of numbers for the round trips.
struct Lcg(u64);

impl Lcg {
    fn below(&mut self, n: u64) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (self.0 >> 33) % n
    }
}

#[test]
fn the_parameter_sets_of_the_builders_read_back_field_by_field() {
    let mut g = Lcg(5);
    for _ in 0..3000 {
        let w = u16::try_from(16 + 2 * g.below(4088)).unwrap();
        let h = u16::try_from(16 + 2 * g.below(4088)).unwrap();
        let fps = u16::try_from(1 + g.below(144)).unwrap();
        let mut s = b::Sps264::main(w, h, fps);
        s.profile = [66, 77, 100][usize::try_from(g.below(3)).unwrap()];
        s.constraints = if s.profile == 66 { 0x40 } else { 0 };
        s.id = u32::try_from(g.below(32)).unwrap();
        s.poc_type = u32::try_from(g.below(3)).unwrap();
        s.refs = u32::try_from(g.below(17)).unwrap();
        s.scaling = s.profile == 100 && g.below(2) == 1;
        s.frames_only = h % 4 != 0 || g.below(4) != 0;
        let r = Sps264::parse(&sps264(&s)).unwrap();
        assert_eq!(
            (r.profile, r.level, r.id, r.refs),
            (s.profile, s.level, s.id, s.refs)
        );
        assert_eq!((r.width, r.height), (u64::from(w), u64::from(h)));
        assert_eq!(r.frames_only, s.frames_only);
        let e = Expect {
            codec: H264,
            width: w,
            height: h,
            fps,
        };
        let key = au(&[&sps264(&s), &pps264(1, s.id, 0), &slice(H264, 5, 3, 20)]);
        assert_eq!(check_keyframe(&e, &key).map(|_| ()), Ok(()), "{s:?}");
        let mut p = Ps265::main(w, h, fps);
        p.min_cb = u32::try_from(g.below(4)).unwrap();
        p.subs = u8::try_from(g.below(7)).unwrap();
        p.vps_subs = p.subs;
        p.sps_id = u32::try_from(g.below(16)).unwrap();
        p.pps_sps = p.sps_id;
        p.pps_id = u32::try_from(g.below(64)).unwrap();
        let (cw, ch) = p.coded();
        p.ptl.level = level_265(cw, ch, fps);
        p.vps_ptl.level = p.ptl.level;
        let [vv, ss, pp] = ps265(&p);
        let rs = Sps265::parse(&ss).unwrap();
        assert_eq!(
            (rs.id, rs.subs, rs.min_cb),
            (p.sps_id, p.subs, 8 << p.min_cb)
        );
        assert_eq!((rs.width, rs.height), (u64::from(w), u64::from(h)));
        assert_eq!((rs.coded_width, rs.coded_height), (cw, ch));
        assert_eq!(Vps265::parse(&vv).unwrap().subs, p.subs);
        assert_eq!(Pps265::parse(&pp).unwrap().id, p.pps_id);
        let e = Expect { codec: H265, ..e };
        let key = au(&[&vv, &ss, &pp, &slice(H265, 20, 0, 20)]);
        assert_eq!(
            check_keyframe(&e, &key),
            Ok(InForce { top_layer: p.subs }),
            "{p:?}"
        );
    }
}

#[test]
fn the_frames_of_the_builder_pass() {
    for codec in [H264, H265] {
        let s = Shape {
            codec,
            width: 1280,
            height: 720,
            fps: 30,
            rotation: 1,
        };
        let e = Expect {
            codec,
            width: 1280,
            height: 720,
            fps: 30,
        };
        let mut buf = vec![0u8; 4000];
        let n = b::frame(&mut buf, &s, true, false, 9, 3000).unwrap();
        assert_eq!(n, 3000);
        assert_eq!(&buf[..6], &[codec, 1, 0x05, 0x00, 0x02, 0xD0]);
        let f = check_keyframe(&e, &buf[6..n]).unwrap();
        for d in [false, true] {
            let n = b::frame(&mut buf, &s, false, d, 3, 500).unwrap();
            assert_eq!(n, 500);
            assert_eq!(check_frame(&e, &f, d, &buf[..n]), Ok(()));
        }
        assert!(b::frame(&mut buf, &s, true, false, 1, 20).is_none());
    }
}
