// The checks before the decoder (section 24.5 of the specification,
// section 24.6): the NAL units of a video frame in Annex B, their headers and
// types, and the parameter sets of a keyframe, read by the core and not by
// the decoder: the profile (H.264 Constrained Baseline, Main or High; H.265
// Main, Main tier), 8 bits and 4:2:0, the sizes against CONFIG, and the
// level against the sizes and the fps. The rest of a parameter set and
// every slice go to the decoder unread: these checks reduce what reaches
// it, they cannot exclude a bug in the decoding of a legal stream, and the
// isolation of part 6 contains that case.
//
// A frame is a byte string: a keyframe is the descriptor of 6 bytes (read by
// the media machine), then the parameter sets, each after `00 00 00 01`,
// then the access unit; any other frame is the access unit alone. The access
// unit is in Annex B: every NAL unit after a start code of 3 or 4 bytes, no
// other zero byte between them, no NAL unit empty or ending with a zero
// byte, no forbidden sequence inside one (H.264 7.4.1, H.265 7.4.2).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The checks of a video frame before the decoder (24.5 and 24.6).

/// The codec numbers of CONFIG.
pub const H264: u8 = 1;
/// H.265.
pub const H265: u8 = 2;

/// Why a frame does not go to the decoder: the session closes (BYE 4). The
/// reason only serves the caller and the tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    /// Not Annex B as section 24.6 writes it: a start code, a zero byte, a
    /// forbidden sequence, an empty NAL unit.
    AnnexB,
    /// A NAL header out of its rules: the forbidden bit, `nal_ref_idc`, the
    /// layer, the temporal id.
    Header,
    /// A NAL type not allowed, or not where it may be.
    Kind,
    /// The parameter sets of a keyframe not the ones required, in their
    /// order, each after `00 00 00 01`.
    Order,
    /// A parameter set that does not parse, or a field out of its range.
    Syntax,
    /// A profile, tier, chroma format or bit depth not allowed.
    Profile,
    /// Sizes not those of CONFIG, or a coded size too far from them.
    Size,
    /// A level not valid, or above what the sizes and the fps need.
    Level,
    /// A parameter set that names one that is not the one before it.
    Ids,
    /// A frame not what its flags say: a keyframe that is not a random
    /// access picture, a droppable frame that is a reference, slices of
    /// different types, no slice.
    Frame,
}

/// What CONFIG says of the stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Expect {
    /// 1 H.264, 2 H.265.
    pub codec: u8,
    /// The width of the pictures.
    pub width: u16,
    /// Their height.
    pub height: u16,
    /// The nominal fps.
    pub fps: u16,
}

/// What a keyframe sets for the frames after it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InForce {
    /// H.265: `sps_max_sub_layers_minus1`, the highest temporal id; 0 for
    /// H.264.
    pub top_layer: u8,
}

// ---------------------------------------------------------------- Annex B

/// The NAL units of an access unit in Annex B, in order: each item is the
/// length of its start code (3 or 4) and the NAL unit, header included.
/// After an error it yields nothing more.
pub struct Nals<'a> {
    data: &'a [u8],
    pos: usize,
    done: bool,
}

impl<'a> Nals<'a> {
    /// The NAL units of `data`, which starts with a start code.
    #[must_use]
    pub fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            done: data.is_empty(),
        }
    }

    fn step(&mut self) -> Result<(usize, &'a [u8]), Refused> {
        let rest = self.data.get(self.pos..).ok_or(Refused::AnnexB)?;
        let sc = match rest {
            [0, 0, 1, ..] => 3,
            [0, 0, 0, 1, ..] => 4,
            _ => return Err(Refused::AnnexB),
        };
        let start = self.pos + sc;
        let body = self.data.get(start..).ok_or(Refused::AnnexB)?;
        // The next start code: the NAL unit ends before it, or before the
        // zero byte of a start code of 4 bytes.
        let mut end = self.data.len();
        let mut k = 0;
        while k + 2 < body.len() {
            if body.get(k..k + 3) == Some(&[0, 0, 1][..]) {
                end = if k > 0 && body.get(k - 1) == Some(&0) {
                    start + k - 1
                } else {
                    start + k
                };
                break;
            }
            k += 1;
        }
        let nal = self.data.get(start..end).ok_or(Refused::AnnexB)?;
        valid_nal(nal)?;
        // The next start code begins at `end`.
        self.pos = end;
        if self.pos >= self.data.len() {
            self.done = true;
        }
        Ok((sc, nal))
    }
}

impl<'a> Iterator for Nals<'a> {
    type Item = Result<(usize, &'a [u8]), Refused>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.done {
            return None;
        }
        let r = self.step();
        if r.is_err() {
            self.done = true;
        }
        Some(r)
    }
}

/// H.264 7.4.1 and H.265 7.4.2: not empty, not ending with a zero byte, no
/// `00 00 00`, `00 00 01` or `00 00 02` inside, and `00 00 03` only before
/// a byte up to 3 or at the end.
fn valid_nal(nal: &[u8]) -> Result<(), Refused> {
    if nal.last().is_none_or(|&b| b == 0) {
        return Err(Refused::AnnexB);
    }
    let mut zeros = 0usize;
    for (k, &b) in nal.iter().enumerate() {
        if zeros >= 2 {
            if b <= 2 {
                return Err(Refused::AnnexB);
            }
            if b == 3 {
                // An emulation prevention byte: what follows is data.
                if nal.get(k + 1).is_some_and(|&n| n > 3) {
                    return Err(Refused::AnnexB);
                }
                zeros = 0;
                continue;
            }
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
    }
    Ok(())
}

// ------------------------------------------------------------- bit reader

/// The bits of the RBSP of a NAL unit, the emulation prevention bytes
/// skipped (`00 00 03` reads `00 00`).
struct Bits<'a> {
    src: &'a [u8],
    at: usize,
    zeros: usize,
    byte: u8,
    left: u8,
}

impl<'a> Bits<'a> {
    fn new(src: &'a [u8]) -> Self {
        Self {
            src,
            at: 0,
            zeros: 0,
            byte: 0,
            left: 0,
        }
    }

    fn next_byte(&mut self) -> Result<u8, Refused> {
        let mut b = *self.src.get(self.at).ok_or(Refused::Syntax)?;
        self.at += 1;
        if self.zeros >= 2 && b == 3 {
            b = *self.src.get(self.at).ok_or(Refused::Syntax)?;
            self.at += 1;
            self.zeros = 0;
        }
        self.zeros = if b == 0 { self.zeros + 1 } else { 0 };
        Ok(b)
    }

    fn bit(&mut self) -> Result<u32, Refused> {
        if self.left == 0 {
            self.byte = self.next_byte()?;
            self.left = 8;
        }
        self.left -= 1;
        Ok(u32::from((self.byte >> self.left) & 1))
    }

    fn flag(&mut self) -> Result<bool, Refused> {
        Ok(self.bit()? == 1)
    }

    /// `n` bits, up to 32.
    fn bits(&mut self, n: u32) -> Result<u32, Refused> {
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 1) | self.bit()?;
        }
        Ok(v)
    }

    fn u8(&mut self) -> Result<u8, Refused> {
        u8::try_from(self.bits(8)?).map_err(|_| Refused::Syntax)
    }

    fn skip(&mut self, n: u32) -> Result<(), Refused> {
        for _ in 0..n {
            self.bit()?;
        }
        Ok(())
    }

    /// ue(v), at most 2^32 - 2.
    fn ue(&mut self) -> Result<u32, Refused> {
        let mut lz = 0u32;
        while self.bit()? == 0 {
            lz += 1;
            if lz > 31 {
                return Err(Refused::Syntax);
            }
        }
        let rest = self.bits(lz)?;
        // 2^lz - 1 + rest, with lz up to 31: at most 2^32 - 2.
        let base = (1u64 << lz) - 1;
        u32::try_from(base + u64::from(rest)).map_err(|_| Refused::Syntax)
    }

    /// ue(v) within `0..=max`.
    fn ue_max(&mut self, max: u32) -> Result<u32, Refused> {
        let v = self.ue()?;
        if v > max {
            return Err(Refused::Syntax);
        }
        Ok(v)
    }

    /// se(v).
    fn se(&mut self) -> Result<i64, Refused> {
        let k = i64::from(self.ue()?);
        Ok(if k % 2 == 1 { (k + 1) / 2 } else { -(k / 2) })
    }

    /// se(v) within `min..=max`.
    fn se_in(&mut self, min: i64, max: i64) -> Result<i64, Refused> {
        let v = self.se()?;
        if v < min || v > max {
            return Err(Refused::Syntax);
        }
        Ok(v)
    }
}

// ------------------------------------------------------------ NAL headers

/// The header of an H.264 NAL unit (7.3.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head264 {
    /// `nal_ref_idc`, 0 to 3.
    pub ref_idc: u8,
    /// `nal_unit_type`.
    pub kind: u8,
}

impl Head264 {
    /// The first byte of `nal`, its forbidden bit zero.
    ///
    /// # Errors
    ///
    /// [`Refused::Header`] for an empty unit or the forbidden bit set.
    pub fn parse(nal: &[u8]) -> Result<Self, Refused> {
        let b = *nal.first().ok_or(Refused::Header)?;
        if b & 0x80 != 0 {
            return Err(Refused::Header);
        }
        Ok(Self {
            ref_idc: (b >> 5) & 3,
            kind: b & 0x1F,
        })
    }
}

/// The header of an H.265 NAL unit (7.3.1.2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head265 {
    /// `nal_unit_type`.
    pub kind: u8,
    /// `nuh_layer_id`.
    pub layer: u8,
    /// `TemporalId`, `nuh_temporal_id_plus1 - 1`.
    pub tid: u8,
}

impl Head265 {
    /// The first two bytes of `nal`: the forbidden bit zero and
    /// `nuh_temporal_id_plus1` not zero.
    ///
    /// # Errors
    ///
    /// [`Refused::Header`] otherwise.
    pub fn parse(nal: &[u8]) -> Result<Self, Refused> {
        let (Some(&a), Some(&b)) = (nal.first(), nal.get(1)) else {
            return Err(Refused::Header);
        };
        // nuh_temporal_id_plus1, the low 3 bits, not zero.
        if a & 0x80 != 0 || b.trailing_zeros() >= 3 {
            return Err(Refused::Header);
        }
        Ok(Self {
            kind: (a >> 1) & 0x3F,
            layer: ((a & 1) << 5) | (b >> 3),
            tid: (b & 7) - 1,
        })
    }
}

// ------------------------------------------------------- H.264 parameters

/// The profiles of H.264 whose SPS carries `chroma_format_idc` (7.3.2.1.1).
const HIGH_PROFILES: [u8; 13] = [100, 110, 122, 244, 44, 83, 86, 118, 128, 138, 139, 134, 135];

/// The fields of an H.264 SPS that the core reads (7.3.2.1.1), up to
/// `vui_parameters_present_flag`; the VUI goes to the decoder unread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sps264 {
    /// `profile_idc`.
    pub profile: u8,
    /// The byte of `constraint_set0_flag` to `reserved_zero_2bits`.
    pub constraints: u8,
    /// `level_idc`.
    pub level: u8,
    /// `seq_parameter_set_id`.
    pub id: u32,
    /// `chroma_format_idc` (1 when the profile does not carry it).
    pub chroma: u32,
    /// `bit_depth_luma_minus8`.
    pub depth_luma: u32,
    /// `bit_depth_chroma_minus8`.
    pub depth_chroma: u32,
    /// `max_num_ref_frames`.
    pub refs: u32,
    /// `PicWidthInMbs`.
    pub width_mbs: u32,
    /// `FrameHeightInMbs`.
    pub height_mbs: u32,
    /// `frame_mbs_only_flag`.
    pub frames_only: bool,
    /// The width after the cropping.
    pub width: u64,
    /// The height after the cropping.
    pub height: u64,
}

impl Sps264 {
    /// The SPS in `nal` (header included), each field within its range.
    ///
    /// # Errors
    ///
    /// [`Refused::Syntax`] for a unit that ends too early or a field out of
    /// its range.
    pub fn parse(nal: &[u8]) -> Result<Self, Refused> {
        let mut r = Bits::new(nal.get(1..).ok_or(Refused::Syntax)?);
        let profile = r.u8()?;
        let constraints = r.u8()?;
        let level = r.u8()?;
        let id = r.ue_max(31)?;
        let (mut chroma, mut depth_luma, mut depth_chroma) = (1, 0, 0);
        if HIGH_PROFILES.contains(&profile) {
            chroma = r.ue_max(3)?;
            if chroma == 3 {
                r.skip(1)?;
            }
            depth_luma = r.ue_max(6)?;
            depth_chroma = r.ue_max(6)?;
            r.skip(1)?;
            if r.flag()? {
                let lists = if chroma == 3 { 12 } else { 8 };
                for i in 0..lists {
                    if r.flag()? {
                        scaling_list(&mut r, if i < 6 { 16 } else { 64 })?;
                    }
                }
            }
        }
        r.ue_max(12)?;
        match r.ue_max(2)? {
            0 => {
                r.ue_max(12)?;
            }
            1 => {
                r.skip(1)?;
                r.se_in(-(1 << 31) + 1, (1 << 31) - 1)?;
                r.se_in(-(1 << 31) + 1, (1 << 31) - 1)?;
                for _ in 0..r.ue_max(255)? {
                    r.se_in(-(1 << 31) + 1, (1 << 31) - 1)?;
                }
            }
            _ => {}
        }
        let refs = r.ue_max(16)?;
        r.skip(1)?;
        let width_mbs = r.ue()?.saturating_add(1);
        let map_units = r.ue()?.saturating_add(1);
        let frames_only = r.flag()?;
        if !frames_only {
            r.skip(1)?;
        }
        r.skip(1)?;
        let crop = if r.flag()? {
            [r.ue()?, r.ue()?, r.ue()?, r.ue()?]
        } else {
            [0; 4]
        };
        r.skip(1)?;
        let fields = if frames_only { 1 } else { 2 };
        let height_mbs = map_units.saturating_mul(fields);
        // 7.4.2.1.1: CropUnitX and CropUnitY.
        let (cx, cy) = match chroma {
            1 => (2, 2 * u64::from(fields)),
            2 => (2, u64::from(fields)),
            _ => (1, u64::from(fields)),
        };
        let [left, right, top, bottom] = crop.map(u64::from);
        let coded_w = 16 * u64::from(width_mbs);
        let coded_h = 16 * u64::from(height_mbs);
        let cut_w = cx * (left + right);
        let cut_h = cy * (top + bottom);
        if cut_w >= coded_w || cut_h >= coded_h {
            return Err(Refused::Syntax);
        }
        Ok(Self {
            profile,
            constraints,
            level,
            id,
            chroma,
            depth_luma,
            depth_chroma,
            refs,
            width_mbs,
            height_mbs,
            frames_only,
            width: coded_w - cut_w,
            height: coded_h - cut_h,
        })
    }

    /// The profiles of 24.5: Constrained Baseline (66 with
    /// `constraint_set1_flag`), Main (77), High (100); 4:2:0 and 8 bits.
    fn allowed(&self) -> Result<(), Refused> {
        if self.constraints & 3 != 0 {
            return Err(Refused::Syntax);
        }
        let ok = match self.profile {
            66 => self.constraints & 0x40 != 0,
            77 => true,
            100 => self.chroma == 1 && self.depth_luma == 0 && self.depth_chroma == 0,
            _ => false,
        };
        if ok { Ok(()) } else { Err(Refused::Profile) }
    }

    /// The sizes of CONFIG, the coded ones within one macroblock of them
    /// (two rows of field macroblocks), and the level.
    fn fits(&self, e: Expect) -> Result<(), Refused> {
        let coded_w = 16 * u64::from(self.width_mbs);
        let coded_h = 16 * u64::from(self.height_mbs);
        let rows = if self.frames_only { 16 } else { 32 };
        if self.width != u64::from(e.width)
            || self.height != u64::from(e.height)
            || coded_w - self.width >= 16
            || coded_h - self.height >= rows
        {
            return Err(Refused::Size);
        }
        let have = level_index_264(self.profile, self.constraints, self.level)?;
        let need = needed_264(self.width_mbs, self.height_mbs, e.fps);
        if have > need {
            return Err(Refused::Level);
        }
        Ok(())
    }
}

/// 7.3.2.1.1.1: a scaling list, read and discarded.
fn scaling_list(r: &mut Bits<'_>, size: u32) -> Result<(), Refused> {
    let (mut last, mut next) = (8i64, 8i64);
    for _ in 0..size {
        if next != 0 {
            let delta = r.se_in(-128, 127)?;
            next = (last + delta + 256) % 256;
        }
        if next != 0 {
            last = next;
        }
    }
    Ok(())
}

/// The fields of an H.264 PPS that the core reads (7.3.2.2), up to
/// `num_slice_groups_minus1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pps264 {
    /// `pic_parameter_set_id`.
    pub id: u32,
    /// `seq_parameter_set_id`.
    pub sps: u32,
    /// `num_slice_groups_minus1`: slice groups (FMO) are in none of the
    /// profiles allowed, so it must be 0.
    pub groups: u32,
}

impl Pps264 {
    /// The PPS in `nal` (header included).
    ///
    /// # Errors
    ///
    /// [`Refused::Syntax`] for a unit that ends too early or a field out of
    /// its range.
    pub fn parse(nal: &[u8]) -> Result<Self, Refused> {
        let mut r = Bits::new(nal.get(1..).ok_or(Refused::Syntax)?);
        let id = r.ue_max(255)?;
        let sps = r.ue_max(31)?;
        r.skip(2)?;
        let groups = r.ue_max(7)?;
        Ok(Self { id, sps, groups })
    }
}

// ------------------------------------------------------- H.265 parameters

/// The general part of `profile_tier_level` (7.3.3), and the levels of the
/// sub-layers that carry one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ptl {
    /// `general_profile_space`.
    pub space: u8,
    /// `general_tier_flag`.
    pub tier: bool,
    /// `general_profile_idc`.
    pub profile: u8,
    /// `general_level_idc`.
    pub level: u8,
    /// `sub_layer_level_idc`, where present.
    pub sub_levels: [Option<u8>; 7],
}

fn ptl(r: &mut Bits<'_>, subs: u8) -> Result<Ptl, Refused> {
    let space = u8::try_from(r.bits(2)?).map_err(|_| Refused::Syntax)?;
    let tier = r.flag()?;
    let profile = u8::try_from(r.bits(5)?).map_err(|_| Refused::Syntax)?;
    // Compatibility flags, source flags, constraints and the last bit.
    r.skip(32 + 4 + 43 + 1)?;
    let level = r.u8()?;
    let n = usize::from(subs);
    let mut present = [(false, false); 7];
    for p in present.iter_mut().take(n) {
        *p = (r.flag()?, r.flag()?);
    }
    if n > 0 {
        for _ in n..8 {
            if r.bits(2)? != 0 {
                return Err(Refused::Syntax);
            }
        }
    }
    let mut sub_levels = [None; 7];
    for (p, l) in present.iter().zip(sub_levels.iter_mut()).take(n) {
        if p.0 {
            r.skip(88)?;
        }
        if p.1 {
            *l = Some(r.u8()?);
        }
    }
    Ok(Ptl {
        space,
        tier,
        profile,
        level,
        sub_levels,
    })
}

impl Ptl {
    /// Main profile, Main tier (section 24.6).
    fn allowed(&self) -> Result<(), Refused> {
        if self.space == 0 && !self.tier && self.profile == 1 {
            Ok(())
        } else {
            Err(Refused::Profile)
        }
    }

    /// A valid level, not above `need`; the levels of the sub-layers valid
    /// and not above it.
    fn level_within(&self, need: usize) -> Result<(), Refused> {
        let have = level_index_265(self.level)?;
        if have > need {
            return Err(Refused::Level);
        }
        for l in self.sub_levels.iter().flatten() {
            if level_index_265(*l)? > have {
                return Err(Refused::Level);
            }
        }
        Ok(())
    }
}

/// The fields of an H.265 VPS that the core reads (7.3.2.1), up to its
/// `profile_tier_level`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vps265 {
    /// `vps_video_parameter_set_id`.
    pub id: u8,
    /// `vps_max_sub_layers_minus1`.
    pub subs: u8,
    /// Its profile, tier and level.
    pub ptl: Ptl,
}

impl Vps265 {
    /// The VPS in `nal` (header included): one layer, the base layer
    /// internal and available, the 16 reserved bits all ones.
    ///
    /// # Errors
    ///
    /// [`Refused::Syntax`] for a unit that ends too early or a field out of
    /// its range.
    pub fn parse(nal: &[u8]) -> Result<Self, Refused> {
        let mut r = Bits::new(nal.get(2..).ok_or(Refused::Syntax)?);
        let id = u8::try_from(r.bits(4)?).map_err(|_| Refused::Syntax)?;
        let internal = r.flag()?;
        let available = r.flag()?;
        let layers = r.bits(6)?;
        let subs = u8::try_from(r.bits(3)?).map_err(|_| Refused::Syntax)?;
        r.skip(1)?;
        let reserved = r.bits(16)?;
        if !internal || !available || layers != 0 || subs > 6 || reserved != 0xFFFF {
            return Err(Refused::Syntax);
        }
        let ptl = ptl(&mut r, subs)?;
        Ok(Self { id, subs, ptl })
    }
}

/// The fields of an H.265 SPS that the core reads (7.3.2.2), up to
/// `log2_diff_max_min_luma_coding_block_size`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Sps265 {
    /// `sps_video_parameter_set_id`.
    pub vps: u8,
    /// `sps_max_sub_layers_minus1`.
    pub subs: u8,
    /// Its profile, tier and level.
    pub ptl: Ptl,
    /// `sps_seq_parameter_set_id`.
    pub id: u32,
    /// `chroma_format_idc`.
    pub chroma: u32,
    /// `pic_width_in_luma_samples`.
    pub coded_width: u32,
    /// `pic_height_in_luma_samples`.
    pub coded_height: u32,
    /// The width inside the conformance window.
    pub width: u64,
    /// The height inside it.
    pub height: u64,
    /// `bit_depth_luma_minus8`.
    pub depth_luma: u32,
    /// `bit_depth_chroma_minus8`.
    pub depth_chroma: u32,
    /// `MinCbSizeY`.
    pub min_cb: u32,
}

impl Sps265 {
    /// The SPS in `nal` (header included), each field within its range.
    ///
    /// # Errors
    ///
    /// [`Refused::Syntax`] for a unit that ends too early or a field out of
    /// its range.
    pub fn parse(nal: &[u8]) -> Result<Self, Refused> {
        let mut r = Bits::new(nal.get(2..).ok_or(Refused::Syntax)?);
        let vps = u8::try_from(r.bits(4)?).map_err(|_| Refused::Syntax)?;
        let subs = u8::try_from(r.bits(3)?).map_err(|_| Refused::Syntax)?;
        if subs > 6 {
            return Err(Refused::Syntax);
        }
        r.skip(1)?;
        let ptl = ptl(&mut r, subs)?;
        let id = r.ue_max(15)?;
        let chroma = r.ue_max(3)?;
        if chroma == 3 {
            r.skip(1)?;
        }
        let coded_width = r.ue()?;
        let coded_height = r.ue()?;
        let window = if r.flag()? {
            [r.ue()?, r.ue()?, r.ue()?, r.ue()?]
        } else {
            [0; 4]
        };
        let depth_luma = r.ue_max(8)?;
        let depth_chroma = r.ue_max(8)?;
        r.ue_max(12)?;
        let all = r.flag()?;
        let first = if all { 0 } else { subs };
        for _ in first..=subs {
            let dpb = r.ue_max(15)?;
            r.ue_max(dpb)?;
            r.ue()?;
        }
        let log2_min = r.ue_max(3)? + 3;
        let diff = r.ue_max(3)?;
        if log2_min + diff > 6 || coded_width == 0 || coded_height == 0 {
            return Err(Refused::Syntax);
        }
        let min_cb = 1u32 << log2_min;
        if coded_width % min_cb != 0 || coded_height % min_cb != 0 {
            return Err(Refused::Syntax);
        }
        // Table 6-1: SubWidthC and SubHeightC.
        let (sw, sh) = match chroma {
            1 => (2u64, 2u64),
            2 => (2, 1),
            _ => (1, 1),
        };
        let [left, right, top, bottom] = window.map(u64::from);
        let cut_w = sw * (left + right);
        let cut_h = sh * (top + bottom);
        if cut_w >= u64::from(coded_width) || cut_h >= u64::from(coded_height) {
            return Err(Refused::Syntax);
        }
        Ok(Self {
            vps,
            subs,
            ptl,
            id,
            chroma,
            coded_width,
            coded_height,
            width: u64::from(coded_width) - cut_w,
            height: u64::from(coded_height) - cut_h,
            depth_luma,
            depth_chroma,
            min_cb,
        })
    }

    /// Main (with its tier), 4:2:0, 8 bits.
    fn allowed(&self) -> Result<(), Refused> {
        self.ptl.allowed()?;
        if self.chroma == 1 && self.depth_luma == 0 && self.depth_chroma == 0 {
            Ok(())
        } else {
            Err(Refused::Profile)
        }
    }

    /// The sizes of CONFIG, the coded ones within one minimum coding block
    /// of them, and the level.
    fn fits(&self, e: Expect) -> Result<usize, Refused> {
        if self.width != u64::from(e.width)
            || self.height != u64::from(e.height)
            || u64::from(self.coded_width) - self.width >= u64::from(self.min_cb)
            || u64::from(self.coded_height) - self.height >= u64::from(self.min_cb)
        {
            return Err(Refused::Size);
        }
        let need = needed_265(self.coded_width, self.coded_height, e.fps);
        self.ptl.level_within(need)?;
        Ok(need)
    }
}

/// The fields of an H.265 PPS that the core reads (7.3.2.3): its id and
/// that of its SPS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pps265 {
    /// `pps_pic_parameter_set_id`.
    pub id: u32,
    /// `pps_seq_parameter_set_id`.
    pub sps: u32,
}

impl Pps265 {
    /// The PPS in `nal` (header included).
    ///
    /// # Errors
    ///
    /// [`Refused::Syntax`] for a unit that ends too early or a field out of
    /// its range.
    pub fn parse(nal: &[u8]) -> Result<Self, Refused> {
        let mut r = Bits::new(nal.get(2..).ok_or(Refused::Syntax)?);
        let id = r.ue_max(63)?;
        let sps = r.ue_max(15)?;
        Ok(Self { id, sps })
    }
}

// ------------------------------------------------------------------ levels

/// H.264 Table A-1: `level_idc`, level 1b, `MaxMBPS`, `MaxFS`, in order.
const LEVELS_264: [(u8, bool, u64, u64); 20] = [
    (10, false, 1485, 99),
    (11, true, 1485, 99),
    (11, false, 3000, 396),
    (12, false, 6000, 396),
    (13, false, 11_880, 396),
    (20, false, 11_880, 396),
    (21, false, 19_800, 792),
    (22, false, 20_250, 1620),
    (30, false, 40_500, 1620),
    (31, false, 108_000, 3600),
    (32, false, 216_000, 5120),
    (40, false, 245_760, 8192),
    (41, false, 245_760, 8192),
    (42, false, 522_240, 8704),
    (50, false, 589_824, 22_080),
    (51, false, 983_040, 36_864),
    (52, false, 2_073_600, 36_864),
    (60, false, 4_177_920, 139_264),
    (61, false, 8_355_840, 139_264),
    (62, false, 16_711_680, 139_264),
];

/// H.265 Tables A.8 and A.9: `general_level_idc`, `MaxLumaPs`, `MaxLumaSr`,
/// in order.
const LEVELS_265: [(u8, u64, u64); 13] = [
    (30, 36_864, 552_960),
    (60, 122_880, 3_686_400),
    (63, 245_760, 7_372_800),
    (90, 552_960, 16_588_800),
    (93, 983_040, 33_177_600),
    (120, 2_228_224, 66_846_720),
    (123, 2_228_224, 133_693_440),
    (150, 8_912_896, 267_386_880),
    (153, 8_912_896, 534_773_760),
    (156, 8_912_896, 1_069_547_520),
    (180, 35_651_584, 1_069_547_520),
    (183, 35_651_584, 2_139_095_040),
    (186, 35_651_584, 4_278_190_080),
];

/// The place of a level of H.264 in Table A-1: level 1b is `level_idc` 11
/// with `constraint_set3_flag` in the profiles 66 and 77, 9 in the others.
fn level_index_264(profile: u8, constraints: u8, idc: u8) -> Result<usize, Refused> {
    let low = matches!(profile, 66 | 77);
    let one_b = (low && idc == 11 && constraints & 0x10 != 0) || (!low && idc == 9);
    if one_b {
        return Ok(1);
    }
    LEVELS_264
        .iter()
        .position(|&(l, b, _, _)| l == idc && !b)
        .ok_or(Refused::Level)
}

fn level_index_265(idc: u8) -> Result<usize, Refused> {
    LEVELS_265
        .iter()
        .position(|&(l, _, _)| l == idc)
        .ok_or(Refused::Level)
}

/// The place of the lowest level of H.264 that holds a picture of these
/// macroblocks at `fps` (A.3.1: `MaxFS`, `MaxMBPS`, and each side within
/// the square root of 8 `MaxFS`); the highest if none does.
fn needed_264(width_mbs: u32, height_mbs: u32, fps: u16) -> usize {
    let (w, h) = (u64::from(width_mbs), u64::from(height_mbs));
    let fs = w * h;
    let rate = fs * u64::from(fps.max(1));
    LEVELS_264
        .iter()
        .position(|&(_, one_b, mbps, max_fs)| {
            !one_b && fs <= max_fs && rate <= mbps && w * w <= 8 * max_fs && h * h <= 8 * max_fs
        })
        .unwrap_or(LEVELS_264.len() - 1)
}

/// The same for H.265 (A.4.1: `MaxLumaPs`, `MaxLumaSr`, and each side within
/// the square root of 8 `MaxLumaPs`), with the coded sizes.
fn needed_265(width: u32, height: u32, fps: u16) -> usize {
    let (w, h) = (u64::from(width), u64::from(height));
    let ps = w * h;
    let rate = ps * u64::from(fps.max(1));
    LEVELS_265
        .iter()
        .position(|&(_, max_ps, max_sr)| {
            ps <= max_ps && rate <= max_sr && w * w <= 8 * max_ps && h * h <= 8 * max_ps
        })
        .unwrap_or(LEVELS_265.len() - 1)
}

/// The `level_idc` that T gives the encoder for H.264: the lowest level that
/// holds pictures of these macroblocks (`PicWidthInMbs`, `FrameHeightInMbs`)
/// at `fps`, the most that R accepts (section 24.6).
#[must_use]
pub fn level_264(width_mbs: u32, height_mbs: u32, fps: u16) -> u8 {
    LEVELS_264
        .get(needed_264(width_mbs, height_mbs, fps))
        .map_or(62, |l| l.0)
}

/// The `general_level_idc` for H.265, with the coded luma sizes.
#[must_use]
pub fn level_265(width: u32, height: u32, fps: u16) -> u8 {
    LEVELS_265
        .get(needed_265(width, height, fps))
        .map_or(186, |l| l.0)
}

// ------------------------------------------------------------- the frame

/// The next NAL unit of a keyframe, which must be a parameter set after
/// `00 00 00 01`.
fn parameter_set<'a>(it: &mut Nals<'a>) -> Result<&'a [u8], Refused> {
    match it.next() {
        Some(Ok((4, nal))) => Ok(nal),
        Some(Ok(_)) | None => Err(Refused::Order),
        Some(Err(e)) => Err(e),
    }
}

/// A keyframe after its descriptor: the parameter sets of the codec of
/// CONFIG, each once and in order (H.264 SPS and PPS; H.265 VPS, SPS and
/// PPS), then a random access picture (H.264 IDR; H.265 types 16 to 21),
/// all its slices of one type.
///
/// # Errors
///
/// The first check that fails.
pub fn check_keyframe(e: &Expect, au: &[u8]) -> Result<InForce, Refused> {
    match e.codec {
        H264 => key_264(*e, au),
        H265 => key_265(*e, au),
        _ => Err(Refused::Kind),
    }
}

/// Any other frame, after a keyframe that set `f`: slices only, of one type
/// (H.264 1 or 5; H.265 0 to 9 or 16 to 21); a droppable frame is not a
/// reference.
///
/// # Errors
///
/// The first check that fails.
pub fn check_frame(e: &Expect, f: &InForce, droppable: bool, au: &[u8]) -> Result<(), Refused> {
    match e.codec {
        H264 => slices_264(Nals::new(au), false, droppable),
        H265 => slices_265(Nals::new(au), f.top_layer, false, droppable),
        _ => Err(Refused::Kind),
    }
}

fn key_264(e: Expect, au: &[u8]) -> Result<InForce, Refused> {
    let mut it = Nals::new(au);
    let sps = parameter_set(&mut it)?;
    let h = Head264::parse(sps)?;
    if h.kind != 7 {
        return Err(Refused::Order);
    }
    if h.ref_idc == 0 {
        return Err(Refused::Header);
    }
    let s = Sps264::parse(sps)?;
    s.allowed()?;
    s.fits(e)?;
    let pps = parameter_set(&mut it)?;
    let h = Head264::parse(pps)?;
    if h.kind != 8 {
        return Err(Refused::Order);
    }
    if h.ref_idc == 0 {
        return Err(Refused::Header);
    }
    let p = Pps264::parse(pps)?;
    if p.groups != 0 {
        return Err(Refused::Profile);
    }
    if p.sps != s.id {
        return Err(Refused::Ids);
    }
    slices_264(it, true, false)?;
    Ok(InForce { top_layer: 0 })
}

fn slices_264(it: Nals<'_>, key: bool, droppable: bool) -> Result<(), Refused> {
    let mut kind = None;
    for item in it {
        let (_, nal) = item?;
        let h = Head264::parse(nal)?;
        match h.kind {
            1 | 5 => {}
            _ => return Err(Refused::Kind),
        }
        // IDR slices are references (7.4.1).
        if h.kind == 5 && h.ref_idc == 0 {
            return Err(Refused::Header);
        }
        if kind.is_some_and(|k| k != h.kind)
            || (key && h.kind != 5)
            || (droppable && h.ref_idc != 0)
        {
            return Err(Refused::Frame);
        }
        kind = Some(h.kind);
    }
    if kind.is_none() {
        return Err(Refused::Frame);
    }
    Ok(())
}

fn key_265(e: Expect, au: &[u8]) -> Result<InForce, Refused> {
    let mut it = Nals::new(au);
    let vps = parameter_set(&mut it)?;
    ps_head_265(vps, 32)?;
    let v = Vps265::parse(vps)?;
    v.ptl.allowed()?;
    let sps = parameter_set(&mut it)?;
    ps_head_265(sps, 33)?;
    let s = Sps265::parse(sps)?;
    s.allowed()?;
    let need = s.fits(e)?;
    v.ptl.level_within(need)?;
    if s.vps != v.id {
        return Err(Refused::Ids);
    }
    if s.subs > v.subs {
        return Err(Refused::Syntax);
    }
    let pps = parameter_set(&mut it)?;
    ps_head_265(pps, 34)?;
    let p = Pps265::parse(pps)?;
    if p.sps != s.id {
        return Err(Refused::Ids);
    }
    slices_265(it, s.subs, true, false)?;
    Ok(InForce { top_layer: s.subs })
}

/// The header of a parameter set of H.265: the type expected, layer 0,
/// temporal id 0.
fn ps_head_265(nal: &[u8], want: u8) -> Result<(), Refused> {
    let h = Head265::parse(nal)?;
    if h.kind != want {
        return Err(Refused::Order);
    }
    if h.layer != 0 || h.tid != 0 {
        return Err(Refused::Header);
    }
    Ok(())
}

fn slices_265(it: Nals<'_>, top: u8, key: bool, droppable: bool) -> Result<(), Refused> {
    let mut kind = None;
    for item in it {
        let (_, nal) = item?;
        let h = Head265::parse(nal)?;
        let irap = (16..=21).contains(&h.kind);
        if !(h.kind <= 9 || irap) {
            return Err(Refused::Kind);
        }
        // 7.4.2.2: one layer; the temporal id within the SPS, 0 for a
        // random access picture, not 0 for TSA and STSA.
        if h.layer != 0
            || h.tid > top
            || (irap && h.tid != 0)
            || ((2..=5).contains(&h.kind) && h.tid == 0)
        {
            return Err(Refused::Header);
        }
        // A droppable frame: a sub-layer non-reference picture (an even
        // type up to 8) of the highest sub-layer, used by no later frame.
        let not_ref = h.kind <= 8 && h.kind % 2 == 0 && h.tid == top;
        if kind.is_some_and(|k| k != h.kind) || (key && !irap) || (droppable && !not_ref) {
            return Err(Refused::Frame);
        }
        kind = Some(h.kind);
    }
    if kind.is_none() {
        return Err(Refused::Frame);
    }
    Ok(())
}
