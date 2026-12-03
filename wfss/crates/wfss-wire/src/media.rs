// The datagrams of the media channel (part 4 of the specification,
// sections 23 to 27): the unicast header of 16 bytes and the header of the
// group of 20 bytes, in clear; the encrypted part in clear, that is the 6
// common bytes (type, reserved, sending instant), the body of the type and
// the zero bytes up to the fixed size; and the content of the frame GROUP
// of the control channel (section 27.3).
//
// The parsers apply every rule of a datagram on its own: the fixed bytes,
// the types and their direction, the reserved bytes and the padding, the
// limits of the fields (sections 24.1, 25.3, 25.4, 27.3, 27.4 and 23.5).
// What depends on the session (the sizes D, A and Dg, the epochs of the
// audio, the configurations, the frames already seen) is the protocol
// core's: the caller says which fragment size the datagram carries, and an
// AUDIO is returned with its epoch whatever its size, because the epoch
// comes first.
//
// No allocation, no panic. GROUP holds two keys: it is read in place and
// written into a `Zeroizing` array.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The datagrams of the media channel (sections 23 to 27).

use zeroize::Zeroizing;

use crate::WireError;
use crate::codec::{Reader, Writer};

/// The fixed bytes of a unicast header.
pub const UNICAST_MAGIC: [u8; 4] = [0xA5, 0x20, 0x00, 0x00];
/// The fixed bytes of the header of a datagram of the group.
pub const GROUP_MAGIC: [u8; 4] = [0xA5, 0x30, 0x00, 0x00];
/// Bytes of the unicast header.
pub const UNICAST_HEADER_LEN: usize = 16;
/// Bytes of the header of a datagram of the group.
pub const GROUP_HEADER_LEN: usize = 20;
/// The common bytes at the head of the encrypted part.
pub const COMMON_LEN: usize = 6;
/// Bytes of an AEAD tag.
pub const TAG_LEN: usize = 16;
/// Slots of the tags of the group.
pub const SLOTS: usize = 16;
/// Bytes of the tag of a slot.
pub const SLOT_TAG_LEN: usize = 8;
/// Bytes of the 16 tags of the slots.
pub const SLOT_TAGS_LEN: usize = SLOTS * SLOT_TAG_LEN;
/// Bytes of every datagram towards T.
pub const TO_T_LEN: usize = 256;
/// Bytes in clear of a datagram towards T: 256 - 16 - 16.
pub const TO_T_PLAIN: usize = TO_T_LEN - UNICAST_HEADER_LEN - TAG_LEN;
/// Bytes of the body of VIDEO before the fragment.
pub const VIDEO_BODY_LEN: usize = 20;
/// Bytes of the body of AUDIO before the Opus frame.
pub const AUDIO_BODY_LEN: usize = 18;
/// Fragments of a frame at most.
pub const FRAGMENTS_MAX: u32 = 8192;
/// Entries of a NACK at most.
pub const NACK_ENTRIES_MAX: usize = 27;
/// A NACK count: up to the end of what was already sent.
pub const NACK_TO_END: u16 = 0xFFFF;
/// Bytes of REPORT.
pub const REPORT_LEN: usize = 26;
/// Bytes of RECOVER.
pub const RECOVER_LEN: usize = 6;
/// Bytes of GROUP.
pub const GROUP_LEN: usize = 100;
/// The smallest datagram (sections 8.6, 27.3).
pub const DATAGRAM_MIN: u16 = 576;
/// The largest datagram.
pub const DATAGRAM_MAX: u16 = 1400;
/// Counters at or above this are never used (2^60).
pub const COUNTER_LIMIT: u64 = 1 << 60;

/// The types of the encrypted part (section 23.4).
pub mod kind {
    /// VIDEO, T to R.
    pub const VIDEO: u8 = 1;
    /// AUDIO, T to R.
    pub const AUDIO: u8 = 2;
    /// PROBE, T to R.
    pub const PROBE: u8 = 3;
    /// REPORT, R to T.
    pub const REPORT: u8 = 4;
    /// NACK, R to T.
    pub const NACK: u8 = 5;
    /// RECOVER, R to T.
    pub const RECOVER: u8 = 6;
    /// PUNCH, R to T.
    pub const PUNCH: u8 = 7;
}

/// The flags of VIDEO (section 24.1).
pub mod flags {
    /// A keyframe.
    pub const KEYFRAME: u8 = 0x01;
    /// A droppable frame.
    pub const DROPPABLE: u8 = 0x04;
    /// A retransmission.
    pub const RETRANSMISSION: u8 = 0x08;
    /// Every flag.
    pub const ALL: u8 = KEYFRAME | DROPPABLE | RETRANSMISSION;
}

/// The unicast header, in clear (section 23.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UnicastHeader {
    /// The media index of the receiver.
    pub index: u32,
    /// The counter, the nonce.
    pub counter: u64,
}

impl UnicastHeader {
    /// The header at the head of a datagram: its fixed bytes checked.
    pub fn parse(dg: &[u8]) -> Result<Self, WireError> {
        let mut r = Reader::new(dg);
        if r.arr::<4>()? != UNICAST_MAGIC {
            return Err(WireError::Header);
        }
        Ok(Self {
            index: r.u32()?,
            counter: r.u64()?,
        })
    }

    /// The 16 bytes.
    #[must_use]
    pub fn encode(&self) -> [u8; UNICAST_HEADER_LEN] {
        let mut out = [0u8; UNICAST_HEADER_LEN];
        let mut w = Writer::new(&mut out);
        w.bytes(&UNICAST_MAGIC);
        w.u32(self.index);
        w.u64(self.counter);
        out
    }
}

/// The header of a datagram of the group, in clear (section 27.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroupHeader {
    /// The id of the group.
    pub group: u32,
    /// The epoch of the key.
    pub epoch: u32,
    /// The counter of the group, the nonce.
    pub counter: u64,
}

impl GroupHeader {
    /// The header at the head of a datagram: its fixed bytes checked.
    pub fn parse(dg: &[u8]) -> Result<Self, WireError> {
        let mut r = Reader::new(dg);
        if r.arr::<4>()? != GROUP_MAGIC {
            return Err(WireError::Header);
        }
        Ok(Self {
            group: r.u32()?,
            epoch: r.u32()?,
            counter: r.u64()?,
        })
    }

    /// The 20 bytes.
    #[must_use]
    pub fn encode(&self) -> [u8; GROUP_HEADER_LEN] {
        let mut out = [0u8; GROUP_HEADER_LEN];
        let mut w = Writer::new(&mut out);
        w.bytes(&GROUP_MAGIC);
        w.u32(self.group);
        w.u32(self.epoch);
        w.u64(self.counter);
        out
    }
}

/// The fields of the body of VIDEO (section 24.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VideoHead {
    /// The configuration number.
    pub config: u8,
    /// The flags.
    pub flags: u8,
    /// The frame number.
    pub frame: u32,
    /// The index of the fragment.
    pub fragment: u16,
    /// The length L of the whole frame.
    pub len: u32,
    /// The capture instant, us, with the origin of the session.
    pub capture: u64,
}

impl VideoHead {
    /// The number of fragments of the frame with fragments of `frag`
    /// bytes: ceil(L / frag).
    #[must_use]
    pub fn fragments(&self, frag: usize) -> u32 {
        let f = u32::try_from(frag).unwrap_or(u32::MAX).max(1);
        self.len.div_ceil(f)
    }

    /// The bytes of the frame that fragment `fragment` carries.
    fn carried(&self, frag: usize) -> Result<usize, WireError> {
        let len = usize::try_from(self.len).map_err(|_| WireError::Range)?;
        let from = usize::from(self.fragment)
            .checked_mul(frag)
            .ok_or(WireError::Range)?;
        let rest = len.checked_sub(from).ok_or(WireError::Range)?;
        Ok(rest.min(frag))
    }

    /// The rules of a fragment on its own (section 24.1): the flags, L from
    /// 1 to `L_max` = frag x 8192, the index below the number of fragments.
    pub fn check(&self, frag: usize) -> Result<(), WireError> {
        if self.flags & !flags::ALL != 0 {
            return Err(WireError::Reserved);
        }
        if self.flags & flags::KEYFRAME != 0 && self.flags & flags::DROPPABLE != 0 {
            return Err(WireError::Range);
        }
        let f = u32::try_from(frag).map_err(|_| WireError::Range)?;
        let max = f.checked_mul(FRAGMENTS_MAX).ok_or(WireError::Range)?;
        if frag == 0 || self.len == 0 || self.len > max {
            return Err(WireError::Range);
        }
        if u32::from(self.fragment) >= self.fragments(frag) {
            return Err(WireError::Range);
        }
        Ok(())
    }
}

/// A VIDEO in clear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Video<'a> {
    /// Its fields.
    pub head: VideoHead,
    /// The bytes of the frame it carries.
    pub data: &'a [u8],
}

/// An AUDIO in clear (section 25.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Audio<'a> {
    /// The epoch of the audio parameters.
    pub epoch: u8,
    /// The position of the first sample.
    pub position: u64,
    /// The capture instant, us.
    pub capture: u64,
    /// The Opus frame: every byte after the body.
    pub opus: &'a [u8],
}

/// A datagram towards R, in clear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToR<'a> {
    /// VIDEO.
    Video(Video<'a>),
    /// AUDIO.
    Audio(Audio<'a>),
    /// PROBE.
    Probe,
}

/// The common bytes: the type and the sending instant.
fn common(r: &mut Reader<'_>) -> Result<(u8, u32), WireError> {
    let t = r.u8()?;
    r.zeros(1)?;
    Ok((t, r.u32()?))
}

/// The frame number and the flags of a VIDEO in clear, before its fragment
/// size is known (a viewer in the group reads a fragment with the size of
/// the frame it belongs to, section 27.8); `None` for another type. Nothing
/// is checked: `parse_to_r` does it.
#[must_use]
pub fn peek_video(pt: &[u8]) -> Option<(u32, u8)> {
    let mut r = Reader::new(pt);
    let (t, _) = common(&mut r).ok()?;
    if t != kind::VIDEO {
        return None;
    }
    let _config = r.u8().ok()?;
    let fl = r.u8().ok()?;
    let frame = r.u32().ok()?;
    Some((frame, fl))
}

/// Parse the encrypted part, in clear, of a datagram towards R. `frag` is
/// the fragment size if the datagram has the size of a video datagram (F,
/// or Fg for a viewer in the group, also in a unicast retransmission whose
/// field is longer and ends with zero bytes), `None` for a size of an
/// audio datagram. Returns the sending instant and the content; an AUDIO is
/// returned whatever its size, for the caller to look at its epoch first.
pub fn parse_to_r(pt: &[u8], frag: Option<usize>) -> Result<(u32, ToR<'_>), WireError> {
    let mut r = Reader::new(pt);
    let (t, sent) = common(&mut r)?;
    match t {
        kind::VIDEO => {
            let frag = frag.ok_or(WireError::Length)?;
            let head = VideoHead {
                config: r.u8()?,
                flags: r.u8()?,
                frame: r.u32()?,
                fragment: r.u16()?,
                len: r.u32()?,
                capture: r.u64()?,
            };
            let field = pt
                .len()
                .checked_sub(COMMON_LEN + VIDEO_BODY_LEN)
                .ok_or(WireError::Length)?;
            if field < frag {
                return Err(WireError::Length);
            }
            head.check(frag)?;
            let n = head.carried(frag)?;
            let data = r.slice(n)?;
            r.zeros(field - n)?;
            r.end()?;
            Ok((sent, ToR::Video(Video { head, data })))
        }
        kind::AUDIO => {
            let epoch = r.u8()?;
            r.zeros(1)?;
            let position = r.u64()?;
            let capture = r.u64()?;
            let opus = r.slice(pt.len().saturating_sub(COMMON_LEN + AUDIO_BODY_LEN))?;
            r.end()?;
            Ok((
                sent,
                ToR::Audio(Audio {
                    epoch,
                    position,
                    capture,
                    opus,
                }),
            ))
        }
        kind::PROBE => {
            if frag.is_none() {
                return Err(WireError::Length);
            }
            r.zeros(pt.len().saturating_sub(COMMON_LEN))?;
            Ok((sent, ToR::Probe))
        }
        _ => Err(WireError::Header),
    }
}

/// Write a VIDEO in clear into `out`, the whole encrypted part of a
/// datagram whose fragment field is `out.len() - 26` bytes; `frag` is the
/// fragment size in use (F, or Fg in the group), `data` the bytes of the
/// frame of this fragment.
pub fn encode_video(
    sent: u32,
    head: &VideoHead,
    data: &[u8],
    frag: usize,
    out: &mut [u8],
) -> Result<(), WireError> {
    head.check(frag)?;
    if data.len() != head.carried(frag)? {
        return Err(WireError::Length);
    }
    let field = out
        .len()
        .checked_sub(COMMON_LEN + VIDEO_BODY_LEN)
        .ok_or(WireError::Length)?;
    if field < frag {
        return Err(WireError::Length);
    }
    let mut w = Writer::new(out);
    w.u8(kind::VIDEO);
    w.u8(0);
    w.u32(sent);
    w.u8(head.config);
    w.u8(head.flags);
    w.u32(head.frame);
    w.u16(head.fragment);
    w.u32(head.len);
    w.u64(head.capture);
    w.bytes(data);
    w.zeros(field - data.len());
    if w.done() {
        Ok(())
    } else {
        Err(WireError::Length)
    }
}

/// Write an AUDIO in clear into `out`: the Opus frame fills the rest.
pub fn encode_audio(sent: u32, a: &Audio<'_>, out: &mut [u8]) -> Result<(), WireError> {
    if a.opus.len() != out.len().saturating_sub(COMMON_LEN + AUDIO_BODY_LEN) {
        return Err(WireError::Length);
    }
    let mut w = Writer::new(out);
    w.u8(kind::AUDIO);
    w.u8(0);
    w.u32(sent);
    w.u8(a.epoch);
    w.u8(0);
    w.u64(a.position);
    w.u64(a.capture);
    w.bytes(a.opus);
    if w.done() {
        Ok(())
    } else {
        Err(WireError::Length)
    }
}

/// Write a PROBE in clear into `out`.
pub fn encode_probe(sent: u32, out: &mut [u8]) -> Result<(), WireError> {
    let n = out.len().checked_sub(COMMON_LEN).ok_or(WireError::Length)?;
    let mut w = Writer::new(out);
    w.u8(kind::PROBE);
    w.u8(0);
    w.u32(sent);
    w.zeros(n);
    if w.done() {
        Ok(())
    } else {
        Err(WireError::Length)
    }
}

/// REPORT, 26 bytes (section 25.2): every value is allowed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The highest counter received, low 32 bits.
    pub highest: u32,
    /// Datagrams received in the interval.
    pub received: u16,
    /// Datagrams lost in the interval.
    pub lost: u16,
    /// Bytes received in the interval.
    pub bytes: u32,
    /// The length of the interval, ms.
    pub interval: u16,
    /// The queueing delay, units of 100 us.
    pub queue: u16,
    /// The echo of the sending instant of the last datagram received.
    pub echo: u32,
    /// The time between that arrival and this REPORT, units of 100 us.
    pub held: u16,
    /// The number of the last complete frame.
    pub last_frame: u32,
}

/// An entry of NACK (section 25.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NackEntry {
    /// The frame number.
    pub frame: u32,
    /// The first missing fragment.
    pub first: u16,
    /// How many fragments, from 1; `NACK_TO_END` up to the end.
    pub count: u16,
}

impl NackEntry {
    /// Sections 25.3 and 25.4: the first fragment below 8192, and the count
    /// `NACK_TO_END` or from 1 with first + count at most 8192.
    pub fn check(&self) -> Result<(), WireError> {
        let first = u32::from(self.first);
        if first >= FRAGMENTS_MAX {
            return Err(WireError::Range);
        }
        if self.count == NACK_TO_END {
            return Ok(());
        }
        if self.count == 0 || first + u32::from(self.count) > FRAGMENTS_MAX {
            return Err(WireError::Range);
        }
        Ok(())
    }
}

/// NACK: 1 to 27 entries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Nack {
    entries: [NackEntry; NACK_ENTRIES_MAX],
    len: usize,
}

impl Nack {
    /// A NACK with these entries: 1 to 27, each within its limits.
    pub fn new(entries: &[NackEntry]) -> Result<Self, WireError> {
        if entries.is_empty() || entries.len() > NACK_ENTRIES_MAX {
            return Err(WireError::Range);
        }
        let mut out = [NackEntry::default(); NACK_ENTRIES_MAX];
        for (o, e) in out.iter_mut().zip(entries) {
            e.check()?;
            *o = *e;
        }
        Ok(Self {
            entries: out,
            len: entries.len(),
        })
    }

    /// The entries.
    #[must_use]
    pub fn entries(&self) -> &[NackEntry] {
        self.entries.get(..self.len).unwrap_or(&[])
    }
}

/// RECOVER, 6 bytes (section 25.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recover {
    /// The configuration.
    pub config: u8,
    /// The reason, 1 to 3 (sections 25.3 and 25.4).
    pub reason: u8,
    /// The last good frame.
    pub last_good: u32,
}

/// The reasons of RECOVER.
pub mod reason {
    /// Frames lost.
    pub const LOST: u8 = 1;
    /// The decoder in error or restarted.
    pub const DECODER: u8 = 2;
    /// The first keyframe did not arrive.
    pub const FIRST: u8 = 3;
}

/// A datagram towards T, in clear.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToT {
    /// REPORT.
    Report(Report),
    /// NACK.
    Nack(Nack),
    /// RECOVER.
    Recover(Recover),
    /// PUNCH.
    Punch,
}

/// Parse the encrypted part, in clear, of a datagram towards T. Returns
/// the sending instant and the content.
pub fn parse_to_t(pt: &[u8; TO_T_PLAIN]) -> Result<(u32, ToT), WireError> {
    let mut r = Reader::new(pt);
    let (t, sent) = common(&mut r)?;
    let body = match t {
        kind::REPORT => ToT::Report(Report {
            highest: r.u32()?,
            received: r.u16()?,
            lost: r.u16()?,
            bytes: r.u32()?,
            interval: r.u16()?,
            queue: r.u16()?,
            echo: r.u32()?,
            held: r.u16()?,
            last_frame: r.u32()?,
        }),
        kind::NACK => {
            let k = usize::from(r.u8()?);
            if k == 0 || k > NACK_ENTRIES_MAX {
                return Err(WireError::Range);
            }
            let mut entries = [NackEntry::default(); NACK_ENTRIES_MAX];
            for e in entries.iter_mut().take(k) {
                *e = NackEntry {
                    frame: r.u32()?,
                    first: r.u16()?,
                    count: r.u16()?,
                };
                e.check()?;
            }
            ToT::Nack(Nack { entries, len: k })
        }
        kind::RECOVER => {
            let rec = Recover {
                config: r.u8()?,
                reason: r.u8()?,
                last_good: r.u32()?,
            };
            if !(reason::LOST..=reason::FIRST).contains(&rec.reason) {
                return Err(WireError::Range);
            }
            ToT::Recover(rec)
        }
        kind::PUNCH => ToT::Punch,
        _ => return Err(WireError::Header),
    };
    // The rest is zero.
    let used = match &body {
        ToT::Report(_) => REPORT_LEN,
        ToT::Nack(n) => 1 + 8 * n.len,
        ToT::Recover(_) => RECOVER_LEN,
        ToT::Punch => 0,
    };
    r.zeros(TO_T_PLAIN - COMMON_LEN - used)?;
    r.end()?;
    Ok((sent, body))
}

/// Write a datagram towards T in clear.
pub fn encode_to_t(sent: u32, body: &ToT) -> Result<[u8; TO_T_PLAIN], WireError> {
    let mut out = [0u8; TO_T_PLAIN];
    let mut w = Writer::new(&mut out);
    let t = match body {
        ToT::Report(_) => kind::REPORT,
        ToT::Nack(_) => kind::NACK,
        ToT::Recover(_) => kind::RECOVER,
        ToT::Punch => kind::PUNCH,
    };
    w.u8(t);
    w.u8(0);
    w.u32(sent);
    let used = match body {
        ToT::Report(p) => {
            w.u32(p.highest);
            w.u16(p.received);
            w.u16(p.lost);
            w.u32(p.bytes);
            w.u16(p.interval);
            w.u16(p.queue);
            w.u32(p.echo);
            w.u16(p.held);
            w.u32(p.last_frame);
            REPORT_LEN
        }
        ToT::Nack(n) => {
            w.u8(u8::try_from(n.len).map_err(|_| WireError::Range)?);
            for e in n.entries() {
                e.check()?;
                w.u32(e.frame);
                w.u16(e.first);
                w.u16(e.count);
            }
            1 + 8 * n.len
        }
        ToT::Recover(c) => {
            if !(reason::LOST..=reason::FIRST).contains(&c.reason) {
                return Err(WireError::Range);
            }
            w.u8(c.config);
            w.u8(c.reason);
            w.u32(c.last_good);
            RECOVER_LEN
        }
        ToT::Punch => 0,
    };
    w.zeros(TO_T_PLAIN - COMMON_LEN - used);
    if w.done() {
        Ok(out)
    } else {
        Err(WireError::Length)
    }
}

/// The address of a group (section 27.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GroupAddr {
    /// IPv4, from 239.255.0.0 to 239.255.254.255.
    V4([u8; 4]),
    /// IPv6, `ff12::` with the low 32 bits from `8000:0000` to `ffff:ffff`.
    V6([u8; 16]),
}

impl GroupAddr {
    /// The rules of section 27.4.
    pub fn check(&self) -> Result<(), WireError> {
        let ok = match self {
            Self::V4([a, b, c, _]) => *a == 239 && *b == 255 && *c != 255,
            Self::V6(x) => {
                let (head, low) = x.split_at(12);
                head.first() == Some(&0xFF)
                    && head.get(1) == Some(&0x12)
                    && head.get(2..).is_some_and(|m| m.iter().all(|&b| b == 0))
                    && low.first().is_some_and(|&b| b & 0x80 != 0)
            }
        };
        if ok { Ok(()) } else { Err(WireError::Range) }
    }
}

/// The content of GROUP, 100 bytes (section 27.3), read in place.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct GroupFrame<'a> {
    /// The id of the group, never 0.
    pub group: u32,
    /// The epoch of the key.
    pub epoch: u32,
    /// The next counter of the group, below 2^60.
    pub next: u64,
    /// The key of the group.
    pub key: &'a [u8; 32],
    /// The key of the tags of this viewer.
    pub tag_key: &'a [u8; 32],
    /// The slot of its tag, 0 to 15.
    pub slot: u8,
    /// The address of the group.
    pub addr: GroupAddr,
    /// Dg: the size of the video datagrams of the group, 576 to 1400 (the
    /// receiver also holds it to its own D).
    pub dg: u16,
}

impl<'a> GroupFrame<'a> {
    /// Parse and check GROUP.
    pub fn parse(b: &'a [u8; GROUP_LEN]) -> Result<Self, WireError> {
        let mut r = Reader::new(b);
        let group = r.u32()?;
        let epoch = r.u32()?;
        let next = r.u64()?;
        let key = r.arr_ref::<32>()?;
        let tag_key = r.arr_ref::<32>()?;
        let slot = r.u8()?;
        let family = r.u8()?;
        let raw = r.arr::<16>()?;
        let dg = r.u16()?;
        r.end()?;
        let addr = match family {
            4 => {
                let (zero, v4) = raw.split_at(12);
                if zero.iter().any(|&x| x != 0) {
                    return Err(WireError::Reserved);
                }
                GroupAddr::V4(v4.try_into().map_err(|_| WireError::Length)?)
            }
            6 => GroupAddr::V6(raw),
            _ => return Err(WireError::Range),
        };
        let g = Self {
            group,
            epoch,
            next,
            key,
            tag_key,
            slot,
            addr,
            dg,
        };
        g.check()?;
        Ok(g)
    }

    fn check(&self) -> Result<(), WireError> {
        if self.group == 0
            || self.next >= COUNTER_LIMIT
            || usize::from(self.slot) >= SLOTS
            || !(DATAGRAM_MIN..=DATAGRAM_MAX).contains(&self.dg)
        {
            return Err(WireError::Range);
        }
        self.addr.check()
    }

    /// The 100 bytes, in an array that erases itself.
    pub fn encode(&self) -> Result<Zeroizing<[u8; GROUP_LEN]>, WireError> {
        self.check()?;
        let mut out = Zeroizing::new([0u8; GROUP_LEN]);
        let mut w = Writer::new(out.as_mut_slice());
        w.u32(self.group);
        w.u32(self.epoch);
        w.u64(self.next);
        w.bytes(self.key);
        w.bytes(self.tag_key);
        w.u8(self.slot);
        match self.addr {
            GroupAddr::V4(a) => {
                w.u8(4);
                w.zeros(12);
                w.bytes(&a);
            }
            GroupAddr::V6(a) => {
                w.u8(6);
                w.bytes(&a);
            }
        }
        w.u16(self.dg);
        if w.done() {
            Ok(out)
        } else {
            Err(WireError::Length)
        }
    }
}

/// The keys are not shown.
impl core::fmt::Debug for GroupFrame<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("GroupFrame")
            .field("group", &self.group)
            .field("epoch", &self.epoch)
            .field("next", &self.next)
            .field("slot", &self.slot)
            .field("addr", &self.addr)
            .field("dg", &self.dg)
            .finish_non_exhaustive()
    }
}
