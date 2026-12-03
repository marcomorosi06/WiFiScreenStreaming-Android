// The values of the encoder of T (section 26 of the specification): the
// sizes come
// from a list of T, the native size of the monitors shared (brought down to
// even, if it fits in 8192 per side and 36,000,000 pixels) and the scale
// steps from 10% to 100% every 5%, each side brought down to a multiple of
// 16, never below 16; the maxima of the admitted viewers only choose the
// largest element that fits all of them, and if none fits, the maxima
// themselves brought down to a multiple of 16. The fps are integers from 1
// to the maximum of T, the video bitrate goes in steps of 50 kbit/s from
// 100 kbit/s to the maximum of T. No number chosen by a viewer reaches the
// encoder: the minimum of the maxima can be odd (1279 x 719), which H.264
// and H.265 in 4:2:0 refuse.
//
// Before the decoder (24.5 and 24.6): the level that T gives its
// encoder, the lowest that holds the coded sizes at the fps of CONFIG, the
// most that R accepts; and the frame as T sends it, from the access unit
// that the encoder wrote: SEI, delimiters, ends of sequence and of stream
// and filler removed, the parameter sets only in a keyframe, after its
// descriptor, each once and in order.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The values of the encoder of T.

use alloc::vec::Vec;

use wfss_wire::ctl::Config;
use wfss_wire::video::{self, H264, H265, Head264, Head265};

use crate::Error;
use crate::consts::{
    BITRATE_MIN_BPS, BITRATE_STEP_BPS, FPS_MAX, PIXELS_MAX, SCALE_MIN_PERCENT, SCALE_STEP_PERCENT,
    SIDE_ALIGN, SIDE_MAX, SIDE_MIN,
};

/// A size, width and height.
pub type Size = (u16, u16);

fn even(x: u16) -> u16 {
    x - x % 2
}

fn down16(x: u32) -> u16 {
    let x = u16::try_from(x.min(u32::from(SIDE_MAX))).unwrap_or(SIDE_MAX);
    if x < SIDE_MIN {
        SIDE_MIN
    } else {
        x - x % SIDE_ALIGN
    }
}

fn area(s: Size) -> u32 {
    u32::from(s.0) * u32::from(s.1)
}

/// The list of T for this native size: the native size (even) if it fits
/// in 8192 per side and 36,000,000 pixels, then the scale steps.
#[must_use]
pub fn list(native: Size) -> Vec<Size> {
    let mut out = Vec::new();
    let n = (even(native.0), even(native.1));
    if n.0 >= SIDE_MIN
        && n.1 >= SIDE_MIN
        && n.0 <= SIDE_MAX
        && n.1 <= SIDE_MAX
        && area(n) <= PIXELS_MAX
    {
        out.push(n);
    }
    let mut s = SCALE_MIN_PERCENT;
    while s <= 100 {
        let w = down16(u32::from(native.0) * s / 100);
        let h = down16(u32::from(native.1) * s / 100);
        if area((w, h)) <= PIXELS_MAX {
            out.push((w, h));
        }
        s += SCALE_STEP_PERCENT;
    }
    out
}

/// The size of the encoder: the largest element of the list of T that
/// fits the maxima of every admitted viewer (the larger width between two
/// of the same area), else the smallest maxima brought down to a multiple
/// of 16, never below 16.
#[must_use]
pub fn size(native: Size, maxima: &[Size]) -> Size {
    let mw = maxima.iter().map(|m| m.0).min().unwrap_or(SIDE_MAX);
    let mh = maxima.iter().map(|m| m.1).min().unwrap_or(SIDE_MAX);
    list(native)
        .into_iter()
        .filter(|d| d.0 <= mw && d.1 <= mh)
        .max_by_key(|d| (area(*d), d.0))
        .unwrap_or_else(|| (down16(u32::from(mw)), down16(u32::from(mh))))
}

/// The fps of the encoder: an integer from 1 to the maximum of T (which is
/// at most 144).
#[must_use]
pub fn fps(asked: u16, max_t: u16) -> u16 {
    asked.clamp(1, max_t.clamp(1, FPS_MAX))
}

/// The video bitrate: steps of 50 kbit/s from 100 kbit/s to the maximum of
/// T, bit/s.
#[must_use]
pub fn bitrate(asked: u64, max_t: u64) -> u64 {
    let r = asked.clamp(BITRATE_MIN_BPS, max_t.max(BITRATE_MIN_BPS));
    r - r % BITRATE_STEP_BPS
}

/// The level for the encoder of T (section 24.6): H.264 counts the
/// macroblocks of the coded picture, H.265 its luma samples, with the sides
/// rounded up to `min_cb`, the minimum coding block of the encoder (8 to
/// 64). The fps are those of CONFIG.
#[must_use]
pub fn level(c: &Config, min_cb: u16) -> u8 {
    if c.codec == H265 {
        let cb = u32::from(min_cb.clamp(8, 64));
        let up = |x: u16| u32::from(x).div_ceil(cb) * cb;
        video::level_265(up(c.width), up(c.height), c.fps)
    } else {
        let mbs = |x: u16| u32::from(x).div_ceil(16);
        video::level_264(mbs(c.width), mbs(c.height), c.fps)
    }
}

/// The NAL types that T removes (24.5): H.264 SEI, delimiter, end of
/// sequence and of stream, filler; H.265 the same and the suffix SEI.
fn removed(codec: u8, kind: u8) -> bool {
    if codec == H265 {
        matches!(kind, 35..=40)
    } else {
        matches!(kind, 6 | 9..=12)
    }
}

/// The frame that T sends for the access unit `encoded` that its encoder
/// wrote in Annex B (24.5 and 24.6). A keyframe gets the descriptor of
/// `c` and the parameter sets of its codec in order (H.264 SPS, PPS; H.265
/// VPS, SPS, PPS), each once: the same set twice is kept once. The slices
/// follow, each after `00 00 00 01`; what the checks do not allow is left
/// for them, which refuse it.
///
/// # Errors
///
/// [`Error::State`] for a stream not in Annex B, a codec that is none of
/// the two, a parameter set in a frame that is not a keyframe, two
/// different sets of one kind, or a keyframe without one of them.
pub fn prepare(c: &Config, keyframe: bool, encoded: &[u8]) -> Result<Vec<u8>, Error> {
    let kinds: &[u8] = match c.codec {
        H264 => &[7, 8],
        H265 => &[32, 33, 34],
        _ => return Err(Error::State),
    };
    let mut sets: [Option<&[u8]>; 3] = [None; 3];
    let mut slices = Vec::new();
    for item in video::Nals::new(encoded) {
        let (_, nal) = item.map_err(|_| Error::State)?;
        let kind = if c.codec == H265 {
            Head265::parse(nal).map_err(|_| Error::State)?.kind
        } else {
            Head264::parse(nal).map_err(|_| Error::State)?.kind
        };
        if let Some(i) = kinds.iter().position(|&k| k == kind) {
            let slot = sets.get_mut(i).ok_or(Error::State)?;
            if !keyframe || slot.is_some_and(|p| p != nal) {
                return Err(Error::State);
            }
            *slot = Some(nal);
        } else if !removed(c.codec, kind) {
            slices.push(nal);
        }
    }
    let mut out = Vec::with_capacity(encoded.len() + 16);
    if keyframe {
        out.extend_from_slice(&[c.codec, c.rotation]);
        out.extend_from_slice(&c.width.to_be_bytes());
        out.extend_from_slice(&c.height.to_be_bytes());
        for p in sets.iter().take(kinds.len()) {
            out.extend_from_slice(&[0, 0, 0, 1]);
            out.extend_from_slice(p.ok_or(Error::State)?);
        }
    }
    for s in slices {
        out.extend_from_slice(&[0, 0, 0, 1]);
        out.extend_from_slice(s);
    }
    Ok(out)
}
