// The records of the control channel in clear (part 3 of the
// specification, sections 18 and 19): 240 bytes of frames `type u8, length
// u8, content`, then PADDING. The parser applies every static rule of 19.1
// and 19.2 (types and directions, lengths, padding, duplicates, order and
// precedence, the record with BYE) and the limits of the fields of part 3
// (19.3 to 19.8, section 19). The frames of parts 4 and 5 (GROUP, the
// commands, the grant) are checked for their type, direction and length
// here; their contents are checked with those parts. The rules across
// records (the echo, the reserves, the rekey in consecutive records, what
// may come before VIEW_STATE 1) are the protocol core's.
//
// No allocation: `parse` validates the whole record in a first pass and
// returns an iterator over frames that borrow from the plaintext; the
// writer fills a `Zeroizing` array, because a record may carry an entry
// key, the keys of a group or typed text.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The records of the control channel in clear (sections 18 and 19).

use zeroize::Zeroizing;

use crate::WireError;
use crate::codec::{Reader, Writer};
use crate::hs::{AUDIO_BITRATES, AUDIO_OVERHEAD};

/// Bytes in clear of a record.
pub const PLAIN_LEN: usize = 240;
/// Bytes of a piece of the rekey, but the last (section 22).
pub const REKEY_PIECE: usize = 220;
/// Pieces of each message of the rekey.
pub const REKEY_PIECES: u8 = 6;
/// Bytes of the last piece of the message of R.
pub const REKEY_LAST_R: usize = 164;
/// Bytes of the last piece of the message of T.
pub const REKEY_LAST_T: usize = 68;
/// Most bytes of text in a TEXT piece.
pub const TEXT_PIECE_MAX: usize = 220;
/// The highest state of `CONTROL_STATE` (section 29.2).
pub const CONTROL_STATE_MAX: u8 = 9;
/// A multicast = bitrate x duration / 8000 + this.
pub const A_GROUP_OVERHEAD: u32 = 188;
/// The highest reason of BYE.
pub const BYE_MAX: u8 = 8;

/// The sender of a record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    /// R to T.
    R,
    /// T to R.
    T,
}

/// The types of the frames (section 19.3).
pub mod ty {
    /// Zeros to the end of the record.
    pub const PADDING: u8 = 0x00;
    /// The first command (`MOUSE_ABS`).
    pub const COMMAND_FIRST: u8 = 0x01;
    /// TEXT, the command split in pieces.
    pub const TEXT: u8 = 0x06;
    /// The last command (`VIDEO_WANTED`).
    pub const COMMAND_LAST: u8 = 0x08;
    /// CONFIG.
    pub const CONFIG: u8 = 0x21;
    /// STATE.
    pub const STATE: u8 = 0x22;
    /// PREFS.
    pub const PREFS: u8 = 0x23;
    /// CLOCK.
    pub const CLOCK: u8 = 0x24;
    /// `AUDIO_PARAMS`.
    pub const AUDIO_PARAMS: u8 = 0x25;
    /// `AUDIO_ACK`.
    pub const AUDIO_ACK: u8 = 0x26;
    /// `REKEY_PART`.
    pub const REKEY_PART: u8 = 0x27;
    /// `VIEW_STATE`.
    pub const VIEW_STATE: u8 = 0x28;
    /// GROUP.
    pub const GROUP: u8 = 0x29;
    /// `GROUP_ACK`.
    pub const GROUP_ACK: u8 = 0x2A;
    /// PATH.
    pub const PATH: u8 = 0x2B;
    /// `ENTRY_KEY`.
    pub const ENTRY_KEY: u8 = 0x2C;
    /// `ENTRY_KEY_ACK`.
    pub const ENTRY_KEY_ACK: u8 = 0x2D;
    /// FORGET.
    pub const FORGET: u8 = 0x2E;
    /// BYE.
    pub const BYE: u8 = 0x2F;
    /// `CONTROL_REQUEST`.
    pub const CONTROL_REQUEST: u8 = 0x30;
    /// `CONTROL_STATE`.
    pub const CONTROL_STATE: u8 = 0x31;
    /// `CONTROL_RELEASE`.
    pub const CONTROL_RELEASE: u8 = 0x32;
    /// `CONTROL_ACK`.
    pub const CONTROL_ACK: u8 = 0x33;
    /// PING.
    pub const PING: u8 = 0x34;
    /// PONG.
    pub const PONG: u8 = 0x35;
}

/// The order of the frames of T (section 19.2).
const ORDER_T: [u8; 13] = [
    ty::CONTROL_STATE,
    ty::PING,
    ty::REKEY_PART,
    ty::ENTRY_KEY_ACK,
    ty::VIEW_STATE,
    ty::PATH,
    ty::GROUP,
    ty::CONFIG,
    ty::AUDIO_PARAMS,
    ty::ENTRY_KEY,
    ty::PREFS,
    ty::STATE,
    ty::CLOCK,
];

/// The order of the frames of R, before the commands.
const ORDER_R: [u8; 10] = [
    ty::CONTROL_ACK,
    ty::PONG,
    ty::REKEY_PART,
    ty::ENTRY_KEY_ACK,
    ty::AUDIO_ACK,
    ty::GROUP_ACK,
    ty::CONTROL_RELEASE,
    ty::CONTROL_REQUEST,
    ty::ENTRY_KEY,
    ty::PREFS,
];

/// The types of a sender in their order (section 19.2), without the
/// commands, which come after them in the order in which R produced them.
#[must_use]
pub fn order(dir: Dir) -> &'static [u8] {
    match dir {
        Dir::T => &ORDER_T,
        Dir::R => &ORDER_R,
    }
}

/// The rank of a type in the order of its sender: the commands share the
/// last rank, after every other frame of R. `None`: not a type of that
/// sender in a record without BYE.
#[must_use]
pub fn rank(dir: Dir, t: u8) -> Option<usize> {
    match dir {
        Dir::T => ORDER_T.iter().position(|&x| x == t),
        Dir::R if (ty::COMMAND_FIRST..=ty::COMMAND_LAST).contains(&t) => Some(ORDER_R.len()),
        Dir::R => ORDER_R.iter().position(|&x| x == t),
    }
}

/// CONFIG (section 19.4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    /// The number of the configuration.
    pub configuration: u8,
    /// 1 H.264, 2 H.265.
    pub codec: u8,
    /// Width, 16 to 8192.
    pub width: u16,
    /// Height, 16 to 8192.
    pub height: u16,
    /// Rotation, 0 to 3.
    pub rotation: u8,
    /// Nominal fps.
    pub fps: u16,
}

/// STATE (section 19.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct State {
    /// Video bitrate, bit/s.
    pub video_bitrate: u32,
    /// fps.
    pub fps: u16,
    /// Scale in percent, 10 to 100.
    pub scale: u8,
    /// Bit 0 starved, bit 1 paused, bit 2 slows the group down.
    pub flags: u8,
    /// Width.
    pub width: u16,
    /// Height.
    pub height: u16,
    /// Estimate of the bandwidth towards this viewer, bit/s.
    pub bandwidth: u32,
    /// Audio bitrate, bit/s.
    pub audio_bitrate: u32,
    /// Loss towards this viewer, per thousand.
    pub loss: u16,
    /// Round trip towards this viewer, units of 100 us.
    pub rtt: u16,
}

/// One request of PREFS (section 19.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Request {
    /// 0 none, 1 automatic, 2 fixed.
    pub mode: u8,
    /// The fixed value (mode 2).
    pub fixed: u32,
    /// The minimum (mode 1).
    pub min: u32,
    /// The maximum (mode 1), 0 for no ceiling.
    pub max: u32,
}

/// PREFS (section 19.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefs {
    /// 0 none, 1 reading, 2 frame rate, 3 smooth.
    pub profile: u8,
    /// Scale.
    pub scale: Request,
    /// fps.
    pub fps: Request,
    /// Bitrate.
    pub bitrate: Request,
    /// Audio bitrate: 0 none, otherwise one of the six of section 8.7.
    pub audio_bitrate: u32,
}

/// `AUDIO_PARAMS` (section 19.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioParams {
    /// The epoch.
    pub epoch: u8,
    /// Channels, 1 or 2.
    pub channels: u8,
    /// Frame duration, 10 or 20 ms.
    pub frame_ms: u8,
    /// Bitrate, one of the six of section 8.7.
    pub bitrate: u32,
    /// A.
    pub a: u16,
    /// A multicast.
    pub a_group: u16,
}

/// A frame of a record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame<'a> {
    /// A command `01` to `08` of part 5: its type and content.
    Command {
        /// The type.
        ty: u8,
        /// The content.
        body: &'a [u8],
    },
    /// CONFIG.
    Config(Config),
    /// STATE.
    State(State),
    /// PREFS.
    Prefs(Prefs),
    /// CLOCK: the video capture instant (us) and the audio sample position.
    Clock {
        /// Video capture instant, us, with the origin of the session.
        video: u64,
        /// Audio sample position, with the origin of the session.
        audio: u64,
    },
    /// `AUDIO_PARAMS`.
    AudioParams(AudioParams),
    /// `AUDIO_ACK`: the epoch accepted.
    AudioAck(u8),
    /// `REKEY_PART`.
    RekeyPart {
        /// 1 from R, 2 from T.
        phase: u8,
        /// The piece, from 0.
        piece: u8,
        /// The pieces, 6.
        pieces: u8,
        /// The bytes of the message.
        data: &'a [u8],
    },
    /// `VIEW_STATE`: 0 waiting, 1 granted, 2 refused.
    ViewState(u8),
    /// GROUP, 100 bytes of part 4.
    Group(&'a [u8; 100]),
    /// `GROUP_ACK`.
    GroupAck {
        /// The group.
        group: u32,
        /// The epoch.
        epoch: u32,
    },
    /// PATH: 0 unicast, 1 multicast.
    Path(u8),
    /// `ENTRY_KEY`: the key, never shown by `Debug`.
    EntryKey(KeyBytes<'a>),
    /// `ENTRY_KEY_ACK`: the first 8 bytes of SHA-256 of the key.
    EntryKeyAck([u8; 8]),
    /// FORGET.
    Forget,
    /// BYE: the reason, 0 to 8.
    Bye(u8),
    /// `CONTROL_REQUEST` of part 5.
    ControlRequest,
    /// `CONTROL_STATE` of part 5.
    ControlState {
        /// The state.
        state: u8,
        /// The epoch.
        epoch: u16,
    },
    /// `CONTROL_RELEASE` of part 5.
    ControlRelease,
    /// `CONTROL_ACK` of part 5: the epoch seen.
    ControlAck(u16),
    /// PING.
    Ping([u8; 4]),
    /// PONG.
    Pong([u8; 4]),
}

/// The sender of each type, with the length of its content (`None`: the
/// length is checked by the type itself).
fn shape(t: u8) -> Option<(Option<Dir>, Option<usize>)> {
    let both = None;
    Some(match t {
        0x01 | 0x02 | 0x04 => (Some(Dir::R), Some(4)),
        0x03 => (Some(Dir::R), Some(2)),
        0x05 => (Some(Dir::R), Some(3)),
        ty::TEXT => (Some(Dir::R), None),
        0x07 | ty::CONTROL_REQUEST | ty::CONTROL_RELEASE => (Some(Dir::R), Some(0)),
        0x08 | ty::AUDIO_ACK => (Some(Dir::R), Some(1)),
        ty::CONFIG => (Some(Dir::T), Some(9)),
        ty::STATE => (Some(Dir::T), Some(24)),
        ty::PREFS => (both, Some(44)),
        ty::CLOCK => (Some(Dir::T), Some(16)),
        ty::AUDIO_PARAMS => (Some(Dir::T), Some(12)),
        ty::VIEW_STATE | ty::PATH => (Some(Dir::T), Some(1)),
        ty::BYE => (both, Some(1)),
        ty::REKEY_PART => (both, None),
        ty::GROUP => (Some(Dir::T), Some(100)),
        ty::GROUP_ACK => (Some(Dir::R), Some(8)),
        ty::ENTRY_KEY => (both, Some(32)),
        ty::ENTRY_KEY_ACK => (both, Some(8)),
        ty::FORGET => (both, Some(0)),
        ty::CONTROL_STATE => (Some(Dir::T), Some(3)),
        ty::CONTROL_ACK => (Some(Dir::R), Some(2)),
        ty::PING => (Some(Dir::T), Some(4)),
        ty::PONG => (Some(Dir::R), Some(4)),
        _ => return None,
    })
}

fn request(r: &mut Reader<'_>) -> Result<Request, WireError> {
    let q = Request {
        mode: r.u8()?,
        fixed: r.u32()?,
        min: r.u32()?,
        max: r.u32()?,
    };
    let ok = match q.mode {
        0 => q.fixed == 0 && q.min == 0 && q.max == 0,
        1 => q.fixed == 0 && (q.max == 0 || q.min <= q.max),
        2 => q.min == 0 && q.max == 0,
        _ => false,
    };
    if ok { Ok(q) } else { Err(WireError::Range) }
}

fn check(ok: bool) -> Result<(), WireError> {
    if ok { Ok(()) } else { Err(WireError::Range) }
}

fn config(r: &mut Reader<'_>) -> Result<Config, WireError> {
    let c = Config {
        configuration: r.u8()?,
        codec: r.u8()?,
        width: r.u16()?,
        height: r.u16()?,
        rotation: r.u8()?,
        fps: r.u16()?,
    };
    let side = |x: u16| (16..=8192).contains(&x);
    let pixels = u32::from(c.width) * u32::from(c.height);
    check(
        matches!(c.codec, 1 | 2)
            && side(c.width)
            && side(c.height)
            && pixels <= 36_000_000
            && c.rotation <= 3,
    )?;
    Ok(c)
}

fn state(r: &mut Reader<'_>) -> Result<State, WireError> {
    let s = State {
        video_bitrate: r.u32()?,
        fps: r.u16()?,
        scale: r.u8()?,
        flags: r.u8()?,
        width: r.u16()?,
        height: r.u16()?,
        bandwidth: r.u32()?,
        audio_bitrate: r.u32()?,
        loss: r.u16()?,
        rtt: r.u16()?,
    };
    check((10..=100).contains(&s.scale) && s.flags & 0xF8 == 0 && s.loss <= 1000)?;
    Ok(s)
}

fn prefs(r: &mut Reader<'_>) -> Result<Prefs, WireError> {
    let p = Prefs {
        profile: r.u8()?,
        scale: request(r)?,
        fps: request(r)?,
        bitrate: request(r)?,
        audio_bitrate: r.u32()?,
    };
    check(p.profile <= 3 && (p.audio_bitrate == 0 || AUDIO_BITRATES.contains(&p.audio_bitrate)))?;
    Ok(p)
}

fn audio_params(r: &mut Reader<'_>) -> Result<AudioParams, WireError> {
    let epoch = r.u8()?;
    let channels = r.u8()?;
    let frame_ms = r.u8()?;
    r.zeros(1)?;
    let a = AudioParams {
        epoch,
        channels,
        frame_ms,
        bitrate: r.u32()?,
        a: r.u16()?,
        a_group: r.u16()?,
    };
    // A and A multicast exact (section 19.5): with the allowed bitrates and
    // durations bitrate x duration is a multiple of 8000.
    let product = a.bitrate.checked_mul(u32::from(a.frame_ms));
    let q = product.filter(|x| x.is_multiple_of(8000)).map(|x| x / 8000);
    let unicast = q.and_then(|q| u16::try_from(q + AUDIO_OVERHEAD).ok());
    let group = q.and_then(|q| u16::try_from(q + A_GROUP_OVERHEAD).ok());
    check(
        matches!(a.channels, 1 | 2)
            && matches!(a.frame_ms, 10 | 20)
            && AUDIO_BITRATES.contains(&a.bitrate)
            && unicast == Some(a.a)
            && group == Some(a.a_group),
    )?;
    Ok(a)
}

fn rekey_part<'a>(dir: Dir, body: &'a [u8], r: &mut Reader<'a>) -> Result<Frame<'a>, WireError> {
    // 3 + n bytes, n from 1 to 220; each piece has its canonical n.
    if !(4..=3 + REKEY_PIECE).contains(&body.len()) {
        return Err(WireError::Length);
    }
    let phase = r.u8()?;
    let piece = r.u8()?;
    let pieces = r.u8()?;
    let data = r.slice(body.len() - 3)?;
    let (want_phase, last) = match dir {
        Dir::R => (1, REKEY_LAST_R),
        Dir::T => (2, REKEY_LAST_T),
    };
    let n = if piece.saturating_add(1) == REKEY_PIECES {
        last
    } else {
        REKEY_PIECE
    };
    check(phase == want_phase && pieces == REKEY_PIECES && piece < REKEY_PIECES)?;
    if data.len() != n {
        return Err(WireError::Length);
    }
    Ok(Frame::RekeyPart {
        phase,
        piece,
        pieces,
        data,
    })
}

fn small(v: u8, max: u8) -> Result<u8, WireError> {
    check(v <= max)?;
    Ok(v)
}

/// One frame of type `t` with content `body`, sent by `dir`.
fn decode(dir: Dir, t: u8, body: &[u8]) -> Result<Frame<'_>, WireError> {
    let (from, len) = shape(t).ok_or(WireError::Header)?;
    if from.is_some_and(|d| d != dir) {
        return Err(WireError::Header);
    }
    if let Some(n) = len
        && body.len() != n
    {
        return Err(WireError::Length);
    }
    let mut r = Reader::new(body);
    let f = match t {
        ty::COMMAND_FIRST..=ty::COMMAND_LAST => {
            // The fields and limits of section 33.2.
            crate::cmd::parse(t, body)?;
            r.skip(body.len())?;
            Frame::Command { ty: t, body }
        }
        ty::CONFIG => Frame::Config(config(&mut r)?),
        ty::STATE => Frame::State(state(&mut r)?),
        ty::PREFS => Frame::Prefs(prefs(&mut r)?),
        ty::CLOCK => Frame::Clock {
            video: r.u64()?,
            audio: r.u64()?,
        },
        ty::AUDIO_PARAMS => Frame::AudioParams(audio_params(&mut r)?),
        ty::AUDIO_ACK => Frame::AudioAck(r.u8()?),
        ty::REKEY_PART => rekey_part(dir, body, &mut r)?,
        ty::VIEW_STATE => Frame::ViewState(small(r.u8()?, 2)?),
        ty::GROUP => Frame::Group(r.arr_ref::<100>()?),
        ty::GROUP_ACK => Frame::GroupAck {
            group: r.u32()?,
            epoch: r.u32()?,
        },
        ty::PATH => Frame::Path(small(r.u8()?, 1)?),
        ty::ENTRY_KEY => Frame::EntryKey(KeyBytes(r.arr_ref::<32>()?)),
        ty::ENTRY_KEY_ACK => Frame::EntryKeyAck(r.arr::<8>()?),
        ty::FORGET => Frame::Forget,
        ty::BYE => Frame::Bye(small(r.u8()?, BYE_MAX)?),
        ty::CONTROL_REQUEST => Frame::ControlRequest,
        ty::CONTROL_STATE => Frame::ControlState {
            state: small(r.u8()?, CONTROL_STATE_MAX)?,
            epoch: r.u16()?,
        },
        ty::CONTROL_RELEASE => Frame::ControlRelease,
        ty::CONTROL_ACK => Frame::ControlAck(r.u16()?),
        ty::PING => Frame::Ping(r.arr::<4>()?),
        ty::PONG => Frame::Pong(r.arr::<4>()?),
        _ => return Err(WireError::Header),
    };
    r.end()?;
    Ok(f)
}

/// The frames of a record that `parse` validated.
#[derive(Clone, Debug)]
pub struct Frames<'a> {
    dir: Dir,
    pt: &'a [u8; PLAIN_LEN],
    at: usize,
}

/// A frame as it lies in the record: its type, its content and where the
/// next one starts.
type Raw<'a> = (u8, &'a [u8], usize);

/// The next frame at `at`; `None` at PADDING or at the end.
fn next_raw(pt: &[u8; PLAIN_LEN], at: usize) -> Result<Option<Raw<'_>>, WireError> {
    let Some(&t) = pt.get(at) else {
        return Ok(None);
    };
    if t == ty::PADDING {
        return Ok(None);
    }
    let len = usize::from(*pt.get(at + 1).ok_or(WireError::Length)?);
    let start = at + 2;
    let end = start.checked_add(len).ok_or(WireError::Length)?;
    let body = pt.get(start..end).ok_or(WireError::Length)?;
    Ok(Some((t, body, end)))
}

impl<'a> Iterator for Frames<'a> {
    type Item = Frame<'a>;

    fn next(&mut self) -> Option<Frame<'a>> {
        let (t, body, end) = next_raw(self.pt, self.at).ok()??;
        self.at = end;
        decode(self.dir, t, body).ok()
    }
}

/// Parse the plaintext of a record sent by `dir` (sections 19.1 and 19.2).
/// Every error is BYE 4 for the session.
///
/// # Errors
///
/// [`WireError::Header`] for an unknown type or one in the wrong direction,
/// [`WireError::Length`] for a wrong length or a frame past the end,
/// [`WireError::Reserved`] for padding that is not zero,
/// [`WireError::Order`] for frames out of order, twice in a record, or a
/// record with BYE that carries anything else, [`WireError::Range`] for a
/// field out of its limits.
pub fn parse(dir: Dir, pt: &[u8; PLAIN_LEN]) -> Result<Frames<'_>, WireError> {
    let mut at = 0;
    let mut last: Option<usize> = None;
    let mut forget = false;
    let mut bye = false;
    let mut index = 0usize;
    while let Some((t, body, end)) = next_raw(pt, at)? {
        let f = decode(dir, t, body)?;
        if bye {
            // After BYE, only PADDING.
            return Err(WireError::Order);
        }
        match f {
            Frame::Forget => {
                if index != 0 {
                    return Err(WireError::Order);
                }
                forget = true;
            }
            Frame::Bye(reason) => {
                let alone = index == 0 && !forget && reason != 8;
                let after_forget = index == 1 && forget && reason == 8;
                if !alone && !after_forget {
                    return Err(WireError::Order);
                }
                bye = true;
            }
            _ => {
                if forget {
                    return Err(WireError::Order);
                }
                let r = rank(dir, t).ok_or(WireError::Header)?;
                let command = (ty::COMMAND_FIRST..=ty::COMMAND_LAST).contains(&t);
                if let Some(l) = last
                    && (r < l || (r == l && !command))
                {
                    return Err(WireError::Order);
                }
                last = Some(r);
            }
        }
        index += 1;
        at = end;
    }
    if forget && !bye {
        return Err(WireError::Order);
    }
    if pt
        .get(at..)
        .is_some_and(|rest| rest.iter().any(|&b| b != 0))
    {
        return Err(WireError::Reserved);
    }
    Ok(Frames { dir, pt, at: 0 })
}

/// The bytes of a frame in a record: type, length and content.
#[must_use]
pub fn wire_len(f: &Frame<'_>) -> usize {
    2 + match *f {
        Frame::Command { body, .. } => body.len(),
        Frame::Config(_) => 9,
        Frame::State(_) => 24,
        Frame::Prefs(_) => 44,
        Frame::Clock { .. } => 16,
        Frame::AudioParams(_) => 12,
        Frame::AudioAck(_) | Frame::ViewState(_) | Frame::Path(_) | Frame::Bye(_) => 1,
        Frame::RekeyPart { data, .. } => 3 + data.len(),
        Frame::Group(_) => 100,
        Frame::GroupAck { .. } | Frame::EntryKeyAck(_) => 8,
        Frame::EntryKey(_) => 32,
        Frame::Forget | Frame::ControlRequest | Frame::ControlRelease => 0,
        Frame::ControlState { .. } => 3,
        Frame::ControlAck(_) => 2,
        Frame::Ping(_) | Frame::Pong(_) => 4,
    }
}

/// The type byte of a frame.
#[must_use]
pub fn type_of(f: &Frame<'_>) -> u8 {
    match *f {
        Frame::Command { ty, .. } => ty,
        Frame::Config(_) => ty::CONFIG,
        Frame::State(_) => ty::STATE,
        Frame::Prefs(_) => ty::PREFS,
        Frame::Clock { .. } => ty::CLOCK,
        Frame::AudioParams(_) => ty::AUDIO_PARAMS,
        Frame::AudioAck(_) => ty::AUDIO_ACK,
        Frame::RekeyPart { .. } => ty::REKEY_PART,
        Frame::ViewState(_) => ty::VIEW_STATE,
        Frame::Group(_) => ty::GROUP,
        Frame::GroupAck { .. } => ty::GROUP_ACK,
        Frame::Path(_) => ty::PATH,
        Frame::EntryKey(_) => ty::ENTRY_KEY,
        Frame::EntryKeyAck(_) => ty::ENTRY_KEY_ACK,
        Frame::Forget => ty::FORGET,
        Frame::Bye(_) => ty::BYE,
        Frame::ControlRequest => ty::CONTROL_REQUEST,
        Frame::ControlState { .. } => ty::CONTROL_STATE,
        Frame::ControlRelease => ty::CONTROL_RELEASE,
        Frame::ControlAck(_) => ty::CONTROL_ACK,
        Frame::Ping(_) => ty::PING,
        Frame::Pong(_) => ty::PONG,
    }
}

fn put_request(w: &mut Writer<'_>, q: &Request) {
    w.u8(q.mode);
    w.u32(q.fixed);
    w.u32(q.min);
    w.u32(q.max);
}

fn encode(w: &mut Writer<'_>, f: &Frame<'_>) {
    match *f {
        Frame::Command { body, .. } => w.bytes(body),
        Frame::Config(c) => {
            w.u8(c.configuration);
            w.u8(c.codec);
            w.u16(c.width);
            w.u16(c.height);
            w.u8(c.rotation);
            w.u16(c.fps);
        }
        Frame::State(s) => {
            w.u32(s.video_bitrate);
            w.u16(s.fps);
            w.u8(s.scale);
            w.u8(s.flags);
            w.u16(s.width);
            w.u16(s.height);
            w.u32(s.bandwidth);
            w.u32(s.audio_bitrate);
            w.u16(s.loss);
            w.u16(s.rtt);
        }
        Frame::Prefs(p) => {
            w.u8(p.profile);
            put_request(w, &p.scale);
            put_request(w, &p.fps);
            put_request(w, &p.bitrate);
            w.u32(p.audio_bitrate);
        }
        Frame::Clock { video, audio } => {
            w.u64(video);
            w.u64(audio);
        }
        Frame::AudioParams(a) => {
            w.u8(a.epoch);
            w.u8(a.channels);
            w.u8(a.frame_ms);
            w.u8(0);
            w.u32(a.bitrate);
            w.u16(a.a);
            w.u16(a.a_group);
        }
        Frame::AudioAck(v) | Frame::ViewState(v) | Frame::Path(v) | Frame::Bye(v) => w.u8(v),
        Frame::RekeyPart {
            phase,
            piece,
            pieces,
            data,
        } => {
            w.u8(phase);
            w.u8(piece);
            w.u8(pieces);
            w.bytes(data);
        }
        Frame::Group(g) => w.bytes(g),
        Frame::GroupAck { group, epoch } => {
            w.u32(group);
            w.u32(epoch);
        }
        Frame::EntryKey(k) => w.bytes(k.0),
        Frame::EntryKeyAck(h) => w.bytes(&h),
        Frame::Forget | Frame::ControlRequest | Frame::ControlRelease => {}
        Frame::ControlState { state, epoch } => {
            w.u8(state);
            w.u16(epoch);
        }
        Frame::ControlAck(e) => w.u16(e),
        Frame::Ping(v) | Frame::Pong(v) => w.bytes(&v),
    }
}

/// The 32 bytes of the key of an `ENTRY_KEY` frame: `Debug` does not show
/// them.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct KeyBytes<'a>(pub &'a [u8; 32]);

impl core::fmt::Debug for KeyBytes<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("KeyBytes(..)")
    }
}

/// Builds the plaintext of a record, frame after frame, in the order of
/// section 19.2. A frame that does not fit, or would break the order or a
/// limit, is refused and the record stays as it was.
pub struct RecordWriter {
    dir: Dir,
    buf: Zeroizing<[u8; PLAIN_LEN]>,
    at: usize,
    last: Option<usize>,
    count: usize,
    forget: bool,
    bye: bool,
}

impl RecordWriter {
    /// An empty record of `dir`: all PADDING.
    #[must_use]
    pub fn new(dir: Dir) -> Self {
        Self {
            dir,
            buf: Zeroizing::new([0u8; PLAIN_LEN]),
            at: 0,
            last: None,
            count: 0,
            forget: false,
            bye: false,
        }
    }

    /// Bytes still free.
    #[must_use]
    pub fn free(&self) -> usize {
        PLAIN_LEN - self.at
    }

    /// Add `f` at the end.
    ///
    /// # Errors
    ///
    /// [`WireError::Length`] if it does not fit; the errors of [`parse`]
    /// for a frame that this record could not carry there.
    pub fn push(&mut self, f: &Frame<'_>) -> Result<(), WireError> {
        let n = wire_len(f);
        if n > self.free() {
            return Err(WireError::Length);
        }
        let t = type_of(f);
        let mut tmp = [0u8; PLAIN_LEN];
        let body_len = n - 2;
        {
            let mut w = Writer::new(tmp.get_mut(..body_len).ok_or(WireError::Length)?);
            encode(&mut w, f);
        }
        let body = tmp.get(..body_len).ok_or(WireError::Length)?;
        // The same rules as the parser: the frame itself, then its place.
        decode(self.dir, t, body)?;
        if self.bye {
            return Err(WireError::Order);
        }
        match *f {
            Frame::Forget if self.count != 0 => return Err(WireError::Order),
            Frame::Forget => self.forget = true,
            Frame::Bye(reason) => {
                let alone = self.count == 0 && !self.forget && reason != 8;
                let after_forget = self.count == 1 && self.forget && reason == 8;
                if !alone && !after_forget {
                    return Err(WireError::Order);
                }
                self.bye = true;
            }
            _ => {
                if self.forget {
                    return Err(WireError::Order);
                }
                let r = rank(self.dir, t).ok_or(WireError::Header)?;
                let command = (ty::COMMAND_FIRST..=ty::COMMAND_LAST).contains(&t);
                if let Some(l) = self.last
                    && (r < l || (r == l && !command))
                {
                    return Err(WireError::Order);
                }
                self.last = Some(r);
            }
        }
        let dst = self
            .buf
            .get_mut(self.at..self.at + n)
            .ok_or(WireError::Length)?;
        let (head, rest) = dst.split_at_mut(2);
        head.copy_from_slice(&[t, u8::try_from(body_len).map_err(|_| WireError::Length)?]);
        rest.copy_from_slice(body);
        tmp.fill(0);
        self.at += n;
        self.count += 1;
        Ok(())
    }

    /// The record in clear.
    ///
    /// # Errors
    ///
    /// [`WireError::Order`] for a FORGET without its BYE 8.
    pub fn finish(self) -> Result<Zeroizing<[u8; PLAIN_LEN]>, WireError> {
        if self.forget && !self.bye {
            return Err(WireError::Order);
        }
        Ok(self.buf)
    }
}
