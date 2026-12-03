// Builders of valid video frames for the tests and the fuzz drivers
// (feature `fuzz-api`, and the tests of the crate): parameter sets written
// field by field, with the emulation prevention bytes, and frames made of
// them and of slices whose bytes come from a seed. Never in a build of the
// library: T sends what its encoder makes.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Builders of valid frames (tests and fuzz drivers only).

use crate::video::{H264, H265, level_264, level_265};

/// The bits of a NAL unit, written with the emulation prevention bytes.
pub struct Writer<'a> {
    out: &'a mut [u8],
    len: usize,
    acc: u32,
    n: u32,
    zeros: usize,
    full: bool,
}

impl<'a> Writer<'a> {
    /// A writer into `out`.
    pub fn new(out: &'a mut [u8]) -> Self {
        Self {
            out,
            len: 0,
            acc: 0,
            n: 0,
            zeros: 0,
            full: false,
        }
    }

    fn push(&mut self, b: u8) {
        match self.out.get_mut(self.len) {
            Some(x) => {
                *x = b;
                self.len += 1;
            }
            None => self.full = true,
        }
    }

    /// A byte of the NAL unit: `03` first after two zero bytes if it is up
    /// to 3.
    fn byte(&mut self, b: u8) {
        if self.zeros >= 2 && b <= 3 {
            self.push(3);
            self.zeros = 0;
        }
        self.push(b);
        self.zeros = if b == 0 { self.zeros + 1 } else { 0 };
    }

    /// `n` bits of `v`, up to 32.
    pub fn bits(&mut self, v: u32, n: u32) {
        for i in (0..n).rev() {
            self.acc = (self.acc << 1) | ((v >> i) & 1);
            self.n += 1;
            if self.n == 8 {
                let b = u8::try_from(self.acc & 0xFF).unwrap_or(0);
                self.byte(b);
                self.acc = 0;
                self.n = 0;
            }
        }
    }

    /// One bit.
    pub fn bit(&mut self, b: bool) {
        self.bits(u32::from(b), 1);
    }

    /// ue(v).
    pub fn ue(&mut self, v: u32) {
        let x = u64::from(v) + 1;
        let len = 64 - x.leading_zeros();
        self.bits(0, len - 1);
        for i in (0..len).rev() {
            self.bits(u32::from((x >> i) & 1 == 1), 1);
        }
    }

    /// se(v).
    pub fn se(&mut self, v: i64) {
        let k = if v > 0 { 2 * v - 1 } else { -2 * v };
        self.ue(u32::try_from(k).unwrap_or(u32::MAX - 1));
    }

    /// `rbsp_trailing_bits`; the length of the unit, 0 if it did not fit.
    #[must_use]
    pub fn finish(mut self) -> usize {
        self.bit(true);
        while self.n != 0 {
            self.bit(false);
        }
        if self.full { 0 } else { self.len }
    }
}

/// An H.264 SPS, field by field (7.3.2.1.1), without VUI.
#[derive(Clone, Copy, Debug)]
pub struct Sps264 {
    /// `profile_idc`.
    pub profile: u8,
    /// The byte of the constraint flags.
    pub constraints: u8,
    /// `level_idc`.
    pub level: u8,
    /// `seq_parameter_set_id`.
    pub id: u32,
    /// `chroma_format_idc` (written for the profiles that carry it).
    pub chroma: u32,
    /// `bit_depth_luma_minus8` and chroma (the same).
    pub depth: u32,
    /// With scaling lists (the same).
    pub scaling: bool,
    /// `pic_order_cnt_type`.
    pub poc_type: u32,
    /// `max_num_ref_frames`.
    pub refs: u32,
    /// `frame_mbs_only_flag`.
    pub frames_only: bool,
    /// The sizes after the cropping: even, and the height a multiple of 4
    /// for field macroblocks.
    pub width: u16,
    /// Height.
    pub height: u16,
    /// Macroblocks more than needed at the right.
    pub pad_mbs: u32,
    /// Rows of macroblocks (pairs with fields) more than needed at the
    /// bottom.
    pub pad_rows: u32,
}

impl Sps264 {
    /// Main, level as R wants it, for these sizes and fps.
    #[must_use]
    pub fn main(width: u16, height: u16, fps: u16) -> Self {
        let (w, h) = (
            u32::from(width).div_ceil(16),
            u32::from(height).div_ceil(16),
        );
        Self {
            profile: 77,
            constraints: 0,
            level: level_264(w, h, fps),
            id: 0,
            chroma: 1,
            depth: 0,
            scaling: false,
            poc_type: 0,
            refs: 1,
            frames_only: true,
            width,
            height,
            pad_mbs: 0,
            pad_rows: 0,
        }
    }

    /// The NAL unit; its length, 0 if it did not fit in `out`.
    pub fn write(&self, out: &mut [u8]) -> usize {
        let mut w = Writer::new(out);
        w.bits(0x67, 8);
        w.bits(u32::from(self.profile), 8);
        w.bits(u32::from(self.constraints), 8);
        w.bits(u32::from(self.level), 8);
        w.ue(self.id);
        if [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135].contains(&self.profile) {
            w.ue(self.chroma);
            if self.chroma == 3 {
                w.bit(false);
            }
            w.ue(self.depth);
            w.ue(self.depth);
            w.bit(false);
            w.bit(self.scaling);
            if self.scaling {
                for i in 0..8 {
                    w.bit(true);
                    // One delta of +1, then zeros: the scale grows by one
                    // and stays.
                    let size = if i < 6 { 16 } else { 64 };
                    w.se(1);
                    for _ in 1..size {
                        w.se(0);
                    }
                }
            }
        }
        w.ue(0);
        w.ue(self.poc_type);
        match self.poc_type {
            0 => w.ue(2),
            1 => {
                w.bit(false);
                w.se(-3);
                w.se(5);
                w.ue(2);
                w.se(1);
                w.se(-1);
            }
            _ => {}
        }
        w.ue(self.refs);
        w.bit(false);
        let fields = if self.frames_only { 1 } else { 2 };
        let wm = u32::from(self.width).div_ceil(16) + self.pad_mbs;
        let rows = 16 * fields;
        let hm = u32::from(self.height).div_ceil(rows) * fields + self.pad_rows * fields;
        w.ue(wm - 1);
        w.ue(hm / fields - 1);
        w.bit(self.frames_only);
        if !self.frames_only {
            w.bit(false);
        }
        w.bit(true);
        let right = (16 * wm - u32::from(self.width)) / 2;
        let bottom = (16 * hm - u32::from(self.height)) / (2 * fields);
        w.bit(right != 0 || bottom != 0);
        if right != 0 || bottom != 0 {
            w.ue(0);
            w.ue(right);
            w.ue(0);
            w.ue(bottom);
        }
        w.bit(false);
        w.finish()
    }
}

/// An H.264 PPS (7.3.2.2), with no slice groups unless asked.
#[must_use]
pub fn pps264(out: &mut [u8], id: u32, sps: u32, groups: u32) -> usize {
    let mut w = Writer::new(out);
    w.bits(0x68, 8);
    w.ue(id);
    w.ue(sps);
    w.bit(false);
    w.bit(false);
    w.ue(groups);
    if groups > 0 {
        // slice_group_map_type 0 with a run of one for each group.
        w.ue(0);
        for _ in 0..=groups {
            w.ue(0);
        }
    }
    w.ue(0);
    w.ue(0);
    w.bit(false);
    w.bits(0, 2);
    w.se(0);
    w.se(0);
    w.se(0);
    w.bit(true);
    w.bit(false);
    w.bit(false);
    w.finish()
}

/// The `profile_tier_level` of H.265 (7.3.3).
#[derive(Clone, Copy, Debug)]
pub struct Ptl265 {
    /// `general_profile_space`.
    pub space: u32,
    /// `general_tier_flag`.
    pub tier: bool,
    /// `general_profile_idc`.
    pub profile: u32,
    /// `general_level_idc`.
    pub level: u8,
    /// `sub_layer_level_idc` of each sub-layer, if present.
    pub sub_levels: [Option<u8>; 7],
}

impl Ptl265 {
    fn write(&self, w: &mut Writer<'_>, subs: u8) {
        w.bits(self.space, 2);
        w.bit(self.tier);
        w.bits(self.profile, 5);
        for j in 0..32 {
            w.bit(j == self.profile || (self.profile == 1 && j == 2));
        }
        w.bit(true);
        w.bit(false);
        w.bit(false);
        w.bit(true);
        w.bits(0, 32);
        w.bits(0, 11);
        w.bit(false);
        w.bits(u32::from(self.level), 8);
        let n = usize::from(subs);
        for l in self.sub_levels.iter().take(n) {
            w.bit(false);
            w.bit(l.is_some());
        }
        if n > 0 {
            for _ in n..8 {
                w.bits(0, 2);
            }
        }
        for l in self.sub_levels.iter().take(n).flatten() {
            w.bits(u32::from(*l), 8);
        }
    }
}

/// The parameter sets of an H.265 stream, field by field.
#[derive(Clone, Copy, Debug)]
pub struct Ps265 {
    /// VPS id.
    pub vps_id: u8,
    /// `vps_max_sub_layers_minus1`.
    pub vps_subs: u8,
    /// The profile, tier and level of the VPS.
    pub vps_ptl: Ptl265,
    /// The VPS that the SPS names.
    pub sps_vps: u8,
    /// `sps_max_sub_layers_minus1`.
    pub subs: u8,
    /// The profile, tier and level of the SPS.
    pub ptl: Ptl265,
    /// SPS id.
    pub sps_id: u32,
    /// `chroma_format_idc`.
    pub chroma: u32,
    /// `bit_depth_luma_minus8` and chroma.
    pub depth: u32,
    /// The sizes in the conformance window, even.
    pub width: u16,
    /// Height.
    pub height: u16,
    /// `log2_min_luma_coding_block_size_minus3`.
    pub min_cb: u32,
    /// Minimum coding blocks more than needed at the right.
    pub pad_cbs: u32,
    /// The same at the bottom.
    pub pad_rows: u32,
    /// Luma samples added to the coded width (not a multiple of the
    /// coding block unless it is one).
    pub coded_extra: u32,
    /// `sps_max_dec_pic_buffering_minus1` of each sub-layer.
    pub dpb: u32,
    /// The PPS id.
    pub pps_id: u32,
    /// The SPS that the PPS names.
    pub pps_sps: u32,
}

impl Ps265 {
    /// Main, Main tier, level as R wants it, for these sizes and fps.
    #[must_use]
    pub fn main(width: u16, height: u16, fps: u16) -> Self {
        let (w, h) = (
            u32::from(width).div_ceil(8) * 8,
            u32::from(height).div_ceil(8) * 8,
        );
        let ptl = Ptl265 {
            space: 0,
            tier: false,
            profile: 1,
            level: level_265(w, h, fps),
            sub_levels: [None; 7],
        };
        Self {
            vps_id: 0,
            vps_subs: 0,
            vps_ptl: ptl,
            sps_vps: 0,
            subs: 0,
            ptl,
            sps_id: 0,
            chroma: 1,
            depth: 0,
            width,
            height,
            min_cb: 0,
            pad_cbs: 0,
            pad_rows: 0,
            coded_extra: 0,
            dpb: 4,
            pps_id: 0,
            pps_sps: 0,
        }
    }

    /// The VPS (7.3.2.1), whole.
    pub fn vps(&self, out: &mut [u8]) -> usize {
        let mut w = Writer::new(out);
        w.bits(0x4001, 16);
        w.bits(u32::from(self.vps_id), 4);
        w.bit(true);
        w.bit(true);
        w.bits(0, 6);
        w.bits(u32::from(self.vps_subs), 3);
        w.bit(true);
        w.bits(0xFFFF, 16);
        self.vps_ptl.write(&mut w, self.vps_subs);
        w.bit(true);
        for _ in 0..=self.vps_subs {
            w.ue(4);
            w.ue(0);
            w.ue(0);
        }
        w.bits(0, 6);
        w.ue(0);
        w.bit(false);
        w.bit(false);
        w.finish()
    }

    /// The coded sizes: the conformance window plus the padding, in
    /// minimum coding blocks.
    #[must_use]
    pub fn coded(&self) -> (u32, u32) {
        let cb = 8u32 << self.min_cb;
        (
            (u32::from(self.width).div_ceil(cb) + self.pad_cbs) * cb + self.coded_extra,
            (u32::from(self.height).div_ceil(cb) + self.pad_rows) * cb,
        )
    }

    /// The SPS (7.3.2.2), whole, without VUI.
    pub fn sps(&self, out: &mut [u8]) -> usize {
        let mut w = Writer::new(out);
        w.bits(0x4201, 16);
        w.bits(u32::from(self.sps_vps), 4);
        w.bits(u32::from(self.subs), 3);
        w.bit(true);
        self.ptl.write(&mut w, self.subs);
        w.ue(self.sps_id);
        w.ue(self.chroma);
        if self.chroma == 3 {
            w.bit(false);
        }
        let (cw, ch) = self.coded();
        w.ue(cw);
        w.ue(ch);
        let right = (cw - u32::from(self.width)) / 2;
        let bottom = (ch - u32::from(self.height)) / 2;
        w.bit(right != 0 || bottom != 0);
        if right != 0 || bottom != 0 {
            w.ue(0);
            w.ue(right);
            w.ue(0);
            w.ue(bottom);
        }
        w.ue(self.depth);
        w.ue(self.depth);
        w.ue(4);
        w.bit(true);
        for _ in 0..=self.subs {
            w.ue(self.dpb);
            w.ue(0);
            w.ue(0);
        }
        w.ue(self.min_cb);
        w.ue(3 - self.min_cb);
        w.ue(0);
        w.ue(3);
        w.ue(0);
        w.ue(0);
        // scaling lists, AMP, SAO, PCM, short-term sets, long-term, TMVP,
        // strong intra smoothing, VUI, extensions: none.
        w.bit(false);
        w.bit(false);
        w.bit(false);
        w.bit(false);
        w.ue(0);
        w.bit(false);
        w.bit(false);
        w.bit(false);
        w.bit(false);
        w.bit(false);
        w.finish()
    }

    /// The PPS (7.3.2.3), whole.
    pub fn pps(&self, out: &mut [u8]) -> usize {
        let mut w = Writer::new(out);
        w.bits(0x4401, 16);
        w.ue(self.pps_id);
        w.ue(self.pps_sps);
        w.bit(false);
        w.bit(false);
        w.bits(0, 3);
        w.bit(false);
        w.bit(false);
        w.ue(0);
        w.ue(0);
        w.se(0);
        w.bit(false);
        w.bit(false);
        w.bit(false);
        w.se(0);
        w.se(0);
        for _ in 0..10 {
            w.bit(false);
        }
        w.ue(0);
        w.bit(false);
        w.bit(false);
        w.finish()
    }
}

/// The byte `i` of the payload of a slice made from `seed`: never zero, so
/// a slice needs no emulation prevention byte.
#[must_use]
pub fn payload_byte(seed: u64, i: usize) -> u8 {
    let x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(
        u64::try_from(i)
            .unwrap_or(0)
            .wrapping_mul(0xBF58_476D_1CE4_E5B9),
    );
    u8::try_from((x >> 56) % 255).unwrap_or(0) + 1
}

/// A slice NAL unit: its header (H.264: `nal_ref_idc` and type; H.265:
/// type and temporal id), then `len` bytes from `seed`. Its length, 0 if it
/// did not fit.
pub fn slice(out: &mut [u8], codec: u8, kind: u8, ref_or_tid: u8, seed: u64, len: usize) -> usize {
    let (head, n) = if codec == H265 {
        ([kind << 1, ref_or_tid + 1], 2)
    } else {
        ([(ref_or_tid << 5) | kind, 0], 1)
    };
    let need = n + len;
    let Some(o) = out.get_mut(..need) else {
        return 0;
    };
    let (h, p) = o.split_at_mut(n);
    let Some(head) = head.get(..n) else {
        return 0;
    };
    h.copy_from_slice(head);
    for (i, b) in p.iter_mut().enumerate() {
        *b = payload_byte(seed, i);
    }
    need
}

/// The CONFIG side of a frame to build.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    /// 1 H.264, 2 H.265.
    pub codec: u8,
    /// Width, even.
    pub width: u16,
    /// Height, even.
    pub height: u16,
    /// fps.
    pub fps: u16,
    /// Rotation, for the descriptor.
    pub rotation: u8,
}

fn put(out: &mut [u8], at: &mut usize, b: &[u8]) -> Option<()> {
    out.get_mut(*at..*at + b.len())?.copy_from_slice(b);
    *at += b.len();
    Some(())
}

/// A whole frame of `total` bytes, as T sends it: for a keyframe the
/// descriptor, the parameter sets (Main, the level R wants) and one random
/// access slice; otherwise one slice (not a reference when droppable). The
/// slice takes the bytes left, from `seed`. `None` if `total` is too small
/// or `out` too short.
pub fn frame(
    out: &mut [u8],
    s: &Shape,
    keyframe: bool,
    droppable: bool,
    seed: u64,
    total: usize,
) -> Option<usize> {
    let mut at = 0;
    let sc = [0u8, 0, 0, 1];
    if keyframe {
        let [w0, w1] = s.width.to_be_bytes();
        let [h0, h1] = s.height.to_be_bytes();
        put(out, &mut at, &[s.codec, s.rotation, w0, w1, h0, h1])?;
        let mut ps = [0u8; 256];
        if s.codec == H265 {
            let p = Ps265::main(s.width, s.height, s.fps);
            for k in 0..3 {
                let n = match k {
                    0 => p.vps(&mut ps),
                    1 => p.sps(&mut ps),
                    _ => p.pps(&mut ps),
                };
                put(out, &mut at, &sc)?;
                put(out, &mut at, ps.get(..n)?)?;
            }
        } else {
            let n = Sps264::main(s.width, s.height, s.fps).write(&mut ps);
            put(out, &mut at, &sc)?;
            put(out, &mut at, ps.get(..n)?)?;
            let n = pps264(&mut ps, 0, 0, 0);
            put(out, &mut at, &sc)?;
            put(out, &mut at, ps.get(..n)?)?;
        }
    }
    put(out, &mut at, &sc)?;
    let head = if s.codec == H265 { 2 } else { 1 };
    let len = total.checked_sub(at + head)?;
    let (kind, r) = match (s.codec, keyframe, droppable) {
        (H264, true, _) => (5, 3),
        (H264, false, true) => (1, 0),
        (H264, false, false) => (1, 2),
        (_, true, _) => (19, 0),
        (_, false, true) => (0, 0),
        (_, false, false) => (1, 0),
    };
    let n = slice(out.get_mut(at..)?, s.codec, kind, r, seed, len);
    if n == 0 {
        return None;
    }
    Some(at + n)
}
