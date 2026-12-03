// Tests of the values of the encoder of T (section 26 of the
// specification): the sizes over the natives and the sides of two viewers,
// the minimum of the maxima that never reaches the encoder, the fps and the
// steps of the bitrate; the level for the
// encoder and the frame of T made from what the encoder wrote (24.5,
// section 24.6).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::many_single_char_names,
    clippy::too_many_lines,
    missing_docs,
    reason = "test code"
)]

use wfss_core::encoder::{bitrate, fps, level, list, prepare, size};
use wfss_wire::ctl::Config;
use wfss_wire::video::{Expect, InForce, check_frame, check_keyframe};
use wfss_wire::video_build::{self as b, Ps265, Sps264};

const SIDES: [u16; 10] = [16, 17, 640, 719, 1079, 1279, 1280, 1919, 1920, 8192];
const NATIVES: [(u16, u16); 6] = [
    (1920, 1080),
    (2560, 1440),
    (1366, 768),
    (3840, 2160),
    (1279, 719),
    (5120, 2880),
];

fn area(s: (u16, u16)) -> u32 {
    u32::from(s.0) * u32::from(s.1)
}

#[test]
fn the_sizes_over_the_natives_and_the_maxima() {
    for n in NATIVES {
        let l = list(n);
        for w1 in SIDES {
            for h1 in SIDES {
                for w2 in SIDES {
                    for h2 in SIDES {
                        let m = [(w1, h1), (w2, h2)];
                        let d = size(n, &m);
                        let (mw, mh) = (w1.min(w2), h1.min(h2));
                        // Even, 16 at least, within every maximum,
                        // an element of the list of T or the maxima
                        // brought down to 16.
                        assert!(
                            d.0.is_multiple_of(2) && d.1.is_multiple_of(2),
                            "{n:?} {m:?} {d:?}"
                        );
                        assert!(d.0 >= 16 && d.1 >= 16);
                        assert!(d.0 <= mw && d.1 <= mh, "{n:?} {m:?} {d:?}");
                        let fallback = (mw - mw % 16, mh - mh % 16);
                        assert!(l.contains(&d) || d == fallback);
                        // The largest of the list that fits.
                        let best = l
                            .iter()
                            .filter(|x| x.0 <= mw && x.1 <= mh)
                            .map(|&x| area(x))
                            .max();
                        if let Some(b) = best {
                            assert_eq!(area(d), b, "{n:?} {m:?} {d:?}");
                        } else {
                            assert_eq!(d, fallback);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn the_minimum_of_the_maxima_does_not_reach_the_encoder() {
    // 1279 x 719 is odd: H.264 and H.265 in 4:2:0 refuse it.
    let d = size((1920, 1080), &[(1279, 719), (1920, 1080)]);
    assert_ne!(d, (1279, 719));
    assert_eq!((d.0 % 16, d.1 % 16), (0, 0));
    assert!(d.0 <= 1279 && d.1 <= 719);
    // 65% of 1920 x 1080 is 1248 x 702, 1248 x 688 in multiples of 16;
    // 70% is 1344 wide, too much.
    assert_eq!(d, (1248, 688));
    // The native size first, when it fits.
    assert_eq!(size((1920, 1080), &[(1920, 1080)]), (1920, 1080));
    assert_eq!(size((1366, 768), &[]), (1366, 768));
    // An odd native size is brought down to even.
    assert_eq!(size((1279, 719), &[(8192, 8192)]), (1278, 718));
    // Above 36,000,000 pixels the native size is not in the list.
    assert!(!list((8192, 8192)).contains(&(8192, 8192)));
}

#[test]
fn the_fps_and_the_bitrate() {
    assert_eq!(fps(0, 60), 1);
    assert_eq!(fps(30, 60), 30);
    assert_eq!(fps(200, 60), 60);
    assert_eq!(fps(200, 300), 144);
    assert_eq!(bitrate(0, 10_000_000), 100_000);
    assert_eq!(bitrate(1_234_567, 10_000_000), 1_200_000);
    assert_eq!(bitrate(50_000_000, 10_025_000), 10_000_000);
    assert_eq!(bitrate(5_000_000, 50_000), 100_000);
}

fn config(codec: u8, width: u16, height: u16, fps: u16) -> Config {
    Config {
        configuration: 1,
        codec,
        width,
        height,
        rotation: 2,
        fps,
    }
}

fn expect(c: &Config) -> Expect {
    Expect {
        codec: c.codec,
        width: c.width,
        height: c.height,
        fps: c.fps,
    }
}

/// An access unit as an encoder writes it: each NAL unit after a start code
/// of 4 bytes, or of 3 for the odd ones.
fn written(nals: &[&[u8]]) -> Vec<u8> {
    let mut v = Vec::new();
    for (i, n) in nals.iter().enumerate() {
        if i % 2 == 1 {
            v.extend_from_slice(&[0, 0, 1]);
        } else {
            v.extend_from_slice(&[0, 0, 0, 1]);
        }
        v.extend_from_slice(n);
    }
    v
}

fn nal(f: impl Fn(&mut [u8]) -> usize) -> Vec<u8> {
    let mut buf = [0u8; 512];
    let n = f(&mut buf);
    buf[..n].to_vec()
}

#[test]
fn the_level_for_the_encoder_is_what_r_accepts() {
    for (w, h, f, l264, l265) in [
        (1280, 720, 30, 31, 93),
        (1920, 1080, 30, 40, 120),
        (1920, 1080, 60, 42, 123),
        (1366, 768, 30, 32, 120),
        (3840, 2160, 30, 51, 150),
    ] {
        assert_eq!(level(&config(1, w, h, f), 8), l264, "{w}x{h}");
        assert_eq!(level(&config(2, w, h, f), 8), l265, "{w}x{h}");
        // What the builders write with that level passes the checks of R.
        let c = config(1, w, h, f);
        let mut s = Sps264::main(w, h, f);
        s.level = level(&c, 8);
        let k = prepare(
            &c,
            true,
            &written(&[
                &nal(|o| s.write(o)),
                &nal(|o| b::pps264(o, 0, 0, 0)),
                &nal(|o| b::slice(o, 1, 5, 3, 1, 50)),
            ]),
        )
        .unwrap();
        assert!(check_keyframe(&expect(&c), &k[6..]).is_ok());
    }
    // H.265 counts the coded samples: with a coding block of 64, 2056 x
    // 1080 is coded 2112 x 1088, above the 2,228,224 samples of level 4.1.
    assert_eq!(level(&config(2, 1920, 1080, 60), 64), 123);
    assert_eq!(level(&config(2, 2056, 1080, 60), 8), 123);
    assert_eq!(level(&config(2, 2056, 1080, 60), 64), 150);
}

#[test]
fn the_frame_of_t_from_what_the_encoder_wrote() {
    let c = config(1, 1280, 720, 30);
    let sps = nal(|o| Sps264::main(1280, 720, 30).write(o));
    let pps = nal(|o| b::pps264(o, 0, 0, 0));
    let idr = nal(|o| b::slice(o, 1, 5, 3, 4, 200));
    let p = nal(|o| b::slice(o, 1, 1, 2, 5, 200));
    let aud: &[u8] = &[0x09, 0xF0];
    let sei: &[u8] = &[0x06, 0x05, 0x02, 0x11, 0x22, 0x80];
    // Delimiter, SEI, the sets twice, two slices: the delimiter and the
    // SEI go, the sets once, after the descriptor.
    let k = prepare(
        &c,
        true,
        &written(&[aud, &sps, &pps, sei, &sps, &idr, &idr]),
    )
    .unwrap();
    assert_eq!(&k[..6], &[1, 2, 0x05, 0x00, 0x02, 0xD0]);
    let mut want = k[..6].to_vec();
    for n in [&sps, &pps, &idr, &idr] {
        want.extend_from_slice(&[0, 0, 0, 1]);
        want.extend_from_slice(n);
    }
    assert_eq!(k, want);
    let e = expect(&c);
    let f = check_keyframe(&e, &k[6..]).unwrap();
    let q = prepare(&c, false, &written(&[aud, &p, sei, &p])).unwrap();
    assert_eq!(check_frame(&e, &f, false, &q), Ok(()));
    // Sets out of a keyframe, two different sets of a kind, a set missing,
    // not Annex B, another codec: no frame.
    assert!(prepare(&c, false, &written(&[&sps, &p])).is_err());
    let other = nal(|o| {
        Sps264 {
            id: 1,
            ..Sps264::main(1280, 720, 30)
        }
        .write(o)
    });
    assert!(prepare(&c, true, &written(&[&sps, &other, &pps, &idr])).is_err());
    assert!(prepare(&c, true, &written(&[&sps, &idr])).is_err());
    assert!(prepare(&c, true, &idr).is_err());
    assert!(prepare(&config(3, 1280, 720, 30), true, &written(&[&idr])).is_err());
    // What the checks do not allow stays, and they refuse it.
    let sps_ext: &[u8] = &[0x0D, 0x80];
    let q = prepare(&c, false, &written(&[&p, sps_ext])).unwrap();
    assert!(check_frame(&e, &f, false, &q).is_err());
    // H.265: VPS, SPS, PPS in order whatever the order written; the SEI of
    // both kinds, the delimiter and the end of sequence go.
    let c = config(2, 1280, 720, 30);
    let ps = Ps265::main(1280, 720, 30);
    let (v, s, pp) = (nal(|o| ps.vps(o)), nal(|o| ps.sps(o)), nal(|o| ps.pps(o)));
    let cra = nal(|o| b::slice(o, 2, 21, 0, 6, 100));
    let tr = nal(|o| b::slice(o, 2, 1, 0, 6, 100));
    let k = prepare(
        &c,
        true,
        &written(&[
            &[0x46, 0x01, 0x50],
            &pp,
            &s,
            &v,
            &[0x4E, 0x01, 0x05, 0x80],
            &cra,
            &[0x50, 0x01, 0x80],
        ]),
    )
    .unwrap();
    let e = expect(&c);
    assert_eq!(check_keyframe(&e, &k[6..]), Ok(InForce { top_layer: 0 }));
    let q = prepare(&c, false, &written(&[&tr, &[0x48, 0x01]])).unwrap();
    assert_eq!(
        check_frame(&e, &InForce { top_layer: 0 }, false, &q),
        Ok(())
    );
}
