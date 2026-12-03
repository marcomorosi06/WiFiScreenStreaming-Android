// Handshake messages of WFSS (section 8 of the specification): the
// header, Hello, Challenge, the prologue, Init and its payload, Resp and its
// payload, Refuse. The parsers check the header, the exact length, every
// reserved byte and every range a message can be checked against on its
// own; what depends on the other message (flows granted only if asked, the
// codec one that R decodes, D and A against the largest datagram of R) or on
// keys is checked by the protocol core.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Handshake messages and payloads.

use zeroize::{Zeroize, Zeroizing};

use crate::WireError;
use crate::codec::{Reader, Writer};

/// First byte of every handshake message.
pub const MARKER: u8 = 0xA5;
/// Type of the Hello.
pub const T_HELLO: u8 = 0x01;
/// Type of the Challenge.
pub const T_CHALLENGE: u8 = 0x02;
/// Type of the Init.
pub const T_INIT: u8 = 0x10;
/// Type of the Resp.
pub const T_RESP: u8 = 0x11;
/// Type of the Refuse.
pub const T_REFUSE: u8 = 0x12;

/// Length of the Hello.
pub const HELLO_LEN: usize = 68;
/// Length of the Challenge.
pub const CHALLENGE_LEN: usize = 36;
/// Length of the Init.
pub const INIT_LEN: usize = 1364;
/// Length of the Resp.
pub const RESP_LEN: usize = 1236;
/// Length of the Refuse.
pub const REFUSE_LEN: usize = 32;
/// Length of the prologue.
pub const PROLOGUE_LEN: usize = 69;
/// Length of a payload in clear.
pub const PAYLOAD_LEN: usize = 64;
/// Length of an AEAD tag.
pub const TAG_LEN: usize = 16;
/// Length of a payload with its AEAD tag.
pub const PAYLOAD_CT_LEN: usize = PAYLOAD_LEN + TAG_LEN;
/// ML-KEM-768 encapsulation key with its AEAD tag.
pub const E1_CT_LEN: usize = 1184 + TAG_LEN;
/// ML-KEM-768 ciphertext with its AEAD tag.
pub const EKEM1_CT_LEN: usize = 1088 + TAG_LEN;
/// Length of a Hello counter of R or of the maximum of T: below 2^63.
pub const COUNTER_LIMIT: u64 = 1 << 63;
/// The largest maximum of T that a Resp may carry (beyond it R closes).
pub const T_MAX_LIMIT: u64 = 1 << 62;
/// Smallest and largest datagram size of the media.
pub const DATAGRAM_MIN: u16 = 576;
/// Largest datagram size of the media.
pub const DATAGRAM_MAX: u16 = 1400;
/// Opus bitrates allowed, bit/s.
pub const AUDIO_BITRATES: [u32; 6] = [64_000, 96_000, 128_000, 160_000, 192_000, 256_000];
/// Bytes of a unicast audio datagram beyond the Opus frame.
pub const AUDIO_OVERHEAD: u32 = 56;

fn header(r: &mut Reader<'_>, t: u8) -> Result<(), WireError> {
    if r.arr::<4>()? == [MARKER, t, 0, 0] {
        Ok(())
    } else {
        Err(WireError::Header)
    }
}

fn put_header(w: &mut Writer<'_>, t: u8) {
    w.bytes(&[MARKER, t, 0, 0]);
}

/// The type of a handshake message from its 4-byte header, if the header is
/// one of WFSS.
#[must_use]
pub fn message_type(h: &[u8; 4]) -> Option<u8> {
    match *h {
        [
            MARKER,
            t @ (T_HELLO | T_CHALLENGE | T_INIT | T_RESP | T_REFUSE),
            0,
            0,
        ] => Some(t),
        _ => None,
    }
}

/// The exact length of a handshake message of type `t`.
#[must_use]
pub fn message_len(t: u8) -> Option<usize> {
    match t {
        T_HELLO => Some(HELLO_LEN),
        T_CHALLENGE => Some(CHALLENGE_LEN),
        T_INIT => Some(INIT_LEN),
        T_RESP => Some(RESP_LEN),
        T_REFUSE => Some(REFUSE_LEN),
        _ => None,
    }
}

/// Hello, 68 bytes (section 8.3). Every field is opaque to the parser: the
/// hint, the masked counter, the tag and mac1 are checked with keys.
#[derive(Clone)]
pub struct Hello {
    /// Hint: `MAC16(K_hint, s_i || s_r || u64(n))`.
    pub hint: [u8; 16],
    /// The counter, masked.
    pub masked_counter: [u8; 8],
    /// Random, new for every Hello.
    pub random: [u8; 8],
    /// Tag of the Hello.
    pub tag: [u8; 16],
    /// mac1 of the Hello.
    pub mac1: [u8; 16],
}

impl Hello {
    /// Parse a Hello.
    pub fn parse(b: &[u8; HELLO_LEN]) -> Result<Self, WireError> {
        let mut r = Reader::new(b);
        header(&mut r, T_HELLO)?;
        let h = Self {
            hint: r.arr()?,
            masked_counter: r.arr()?,
            random: r.arr()?,
            tag: r.arr()?,
            mac1: r.arr()?,
        };
        r.end()?;
        Ok(h)
    }

    /// The 68 bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; HELLO_LEN] {
        let mut out = [0u8; HELLO_LEN];
        let mut w = Writer::new(&mut out);
        put_header(&mut w, T_HELLO);
        w.bytes(&self.hint);
        w.bytes(&self.masked_counter);
        w.bytes(&self.random);
        w.bytes(&self.tag);
        w.bytes(&self.mac1);
        debug_assert!(w.done());
        out
    }

    /// Bytes 4 to 36: the nonce of R, which enters the prologue.
    #[must_use]
    pub fn nonce_r(&self) -> [u8; 32] {
        let mut n = [0u8; 32];
        let mut w = Writer::new(&mut n);
        w.bytes(&self.hint);
        w.bytes(&self.masked_counter);
        w.bytes(&self.random);
        debug_assert!(w.done());
        n
    }
}

/// Challenge, 36 bytes (section 8.4).
#[derive(Clone)]
pub struct Challenge {
    /// Random, new for every connection.
    pub challenge: [u8; 32],
}

impl Challenge {
    /// Parse a Challenge.
    pub fn parse(b: &[u8; CHALLENGE_LEN]) -> Result<Self, WireError> {
        let mut r = Reader::new(b);
        header(&mut r, T_CHALLENGE)?;
        let c = Self {
            challenge: r.arr()?,
        };
        r.end()?;
        Ok(c)
    }

    /// The 36 bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; CHALLENGE_LEN] {
        let mut out = [0u8; CHALLENGE_LEN];
        let mut w = Writer::new(&mut out);
        put_header(&mut w, T_CHALLENGE);
        w.bytes(&self.challenge);
        debug_assert!(w.done());
        out
    }
}

/// The prologue, 69 bytes (section 8.5): "WFSS", version 1, the nonce of R
/// and the challenge of T.
#[must_use]
pub fn prologue(nonce_r: &[u8; 32], challenge: &[u8; 32]) -> [u8; PROLOGUE_LEN] {
    let mut out = [0u8; PROLOGUE_LEN];
    let mut w = Writer::new(&mut out);
    w.bytes(b"WFSS");
    w.u8(1);
    w.bytes(nonce_r);
    w.bytes(challenge);
    debug_assert!(w.done());
    out
}

/// Init, 1364 bytes (section 8.6). The Noise part (e, e1, payload) is
/// opaque here; the protocol core runs the handshake over it.
#[derive(Clone)]
pub struct Init {
    /// Request: 16 random bytes.
    pub request: [u8; 16],
    /// Tag of the pair.
    pub tag: [u8; 16],
    /// Ephemeral X25519 public key of R.
    pub e: [u8; 32],
    /// The encapsulation key of R, encrypted, with its tag.
    pub e1: [u8; E1_CT_LEN],
    /// The payload, encrypted, with its tag.
    pub payload: [u8; PAYLOAD_CT_LEN],
    /// mac1 of the Init.
    pub mac1: [u8; 16],
}

impl Init {
    /// Parse an Init.
    pub fn parse(b: &[u8; INIT_LEN]) -> Result<Self, WireError> {
        let mut r = Reader::new(b);
        header(&mut r, T_INIT)?;
        let i = Self {
            request: r.arr()?,
            tag: r.arr()?,
            e: r.arr()?,
            e1: r.arr()?,
            payload: r.arr()?,
            mac1: r.arr()?,
        };
        r.end()?;
        Ok(i)
    }

    /// The 1364 bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; INIT_LEN] {
        let mut out = [0u8; INIT_LEN];
        let mut w = Writer::new(&mut out);
        put_header(&mut w, T_INIT);
        w.bytes(&self.request);
        w.bytes(&self.tag);
        w.bytes(&self.e);
        w.bytes(&self.e1);
        w.bytes(&self.payload);
        w.bytes(&self.mac1);
        debug_assert!(w.done());
        out
    }
}

/// Resp, 1236 bytes (section 8.7).
#[derive(Clone)]
pub struct Resp {
    /// Ephemeral X25519 public key of T.
    pub e: [u8; 32],
    /// The ML-KEM ciphertext, encrypted, with its tag.
    pub ekem1: [u8; EKEM1_CT_LEN],
    /// The payload, encrypted, with its tag.
    pub payload: [u8; PAYLOAD_CT_LEN],
    /// MAC of T.
    pub mac: [u8; 16],
}

impl Resp {
    /// Parse a Resp.
    pub fn parse(b: &[u8; RESP_LEN]) -> Result<Self, WireError> {
        let mut r = Reader::new(b);
        header(&mut r, T_RESP)?;
        let x = Self {
            e: r.arr()?,
            ekem1: r.arr()?,
            payload: r.arr()?,
            mac: r.arr()?,
        };
        r.end()?;
        Ok(x)
    }

    /// The 1236 bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; RESP_LEN] {
        let mut out = [0u8; RESP_LEN];
        let mut w = Writer::new(&mut out);
        put_header(&mut w, T_RESP);
        w.bytes(&self.e);
        w.bytes(&self.ekem1);
        w.bytes(&self.payload);
        w.bytes(&self.mac);
        debug_assert!(w.done());
        out
    }
}

/// Refuse, 32 bytes (section 8.8).
#[derive(Clone)]
pub struct Refuse {
    /// MAC of T on the Refuse.
    pub mac: [u8; 16],
}

/// The one reason of a Refuse: neither psk matches.
pub const REFUSE_REASON_PSK: u8 = 1;

impl Refuse {
    /// Parse a Refuse: reason 1, reserved bytes zero.
    pub fn parse(b: &[u8; REFUSE_LEN]) -> Result<Self, WireError> {
        let mut r = Reader::new(b);
        header(&mut r, T_REFUSE)?;
        if r.u8()? != REFUSE_REASON_PSK {
            return Err(WireError::Range);
        }
        r.zeros(11)?;
        let x = Self { mac: r.arr()? };
        r.end()?;
        Ok(x)
    }

    /// The first 16 bytes, which the MAC of T covers.
    #[must_use]
    pub fn head() -> [u8; 16] {
        let mut out = [0u8; 16];
        let mut w = Writer::new(&mut out);
        put_header(&mut w, T_REFUSE);
        w.u8(REFUSE_REASON_PSK);
        w.zeros(11);
        debug_assert!(w.done());
        out
    }

    /// The 32 bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; REFUSE_LEN] {
        let mut out = [0u8; REFUSE_LEN];
        let mut w = Writer::new(&mut out);
        w.bytes(&Self::head());
        w.bytes(&self.mac);
        debug_assert!(w.done());
        out
    }
}

/// Flows asked or granted: bit 0 video, bit 1 audio, bit 2 control
/// possible in this session.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Flows {
    /// Video.
    pub video: bool,
    /// Audio.
    pub audio: bool,
    /// Control possible in this session.
    pub control: bool,
}

impl Flows {
    fn from_byte(b: u8) -> Result<Self, WireError> {
        if b & !0x07 != 0 {
            return Err(WireError::Reserved);
        }
        Ok(Self {
            video: b & 1 != 0,
            audio: b & 2 != 0,
            control: b & 4 != 0,
        })
    }

    /// The byte of the payload.
    #[must_use]
    pub fn to_byte(self) -> u8 {
        u8::from(self.video) | (u8::from(self.audio) << 1) | (u8::from(self.control) << 2)
    }

    /// No flow.
    #[must_use]
    pub fn is_empty(self) -> bool {
        !(self.video || self.audio || self.control)
    }

    /// Every flow of `self` is in `other`.
    #[must_use]
    pub fn subset_of(self, other: Self) -> bool {
        (!self.video || other.video)
            && (!self.audio || other.audio)
            && (!self.control || other.control)
    }
}

/// Payload of the Init, 64 bytes in clear (section 8.6). It carries the
/// confirmation of R, a fingerprint: it is erased when dropped.
pub struct InitPayload {
    /// Flows asked: video or audio at least, control only with video.
    pub flows: Flows,
    /// R decodes H.265 too (H.264 always).
    pub h265: bool,
    /// Maximum width, 16 to 8192.
    pub max_width: u16,
    /// Maximum height, 16 to 8192.
    pub max_height: u16,
    /// Maximum frames per second, 0 for no limit.
    pub max_fps: u16,
    /// Largest datagram R accepts, 576 to 1400.
    pub max_datagram: u16,
    /// Media index of R, never 0.
    pub media_index: u32,
    /// UDP port of the media socket of R, never 0.
    pub media_port: u16,
    /// R can join a multicast group.
    pub multicast: bool,
    /// Confirmation of R on this chain, or zero.
    pub confirmation: [u8; 16],
}

impl Drop for InitPayload {
    fn drop(&mut self) {
        self.confirmation.zeroize();
    }
}

fn size_ok(v: u16) -> bool {
    (16..=8192).contains(&v)
}

fn datagram_ok(v: u16) -> bool {
    (DATAGRAM_MIN..=DATAGRAM_MAX).contains(&v)
}

impl InitPayload {
    /// Parse the payload in clear (section 8.6 of the specification): at
    /// least video or audio is asked, and control only with video. A media
    /// index or a media port 0 is out of its range.
    pub fn parse(b: &[u8; PAYLOAD_LEN]) -> Result<Self, WireError> {
        let mut r = Reader::new(b);
        let flows = Flows::from_byte(r.u8()?)?;
        let codecs = r.u8()?;
        if codecs & !0x03 != 0 {
            return Err(WireError::Reserved);
        }
        let p = Self {
            flows,
            h265: codecs & 2 != 0,
            max_width: r.u16()?,
            max_height: r.u16()?,
            max_fps: r.u16()?,
            max_datagram: r.u16()?,
            media_index: r.u32()?,
            media_port: r.u16()?,
            multicast: match r.u8()? {
                0 => false,
                1 => true,
                _ => return Err(WireError::Range),
            },
            confirmation: r.arr()?,
        };
        r.zeros(31)?;
        r.end()?;
        // Video, or audio alone without control (section 8.6).
        let flows_ok = flows.video || (flows.audio && !flows.control);
        if codecs & 1 == 0
            || !flows_ok
            || !size_ok(p.max_width)
            || !size_ok(p.max_height)
            || !datagram_ok(p.max_datagram)
            || p.media_index == 0
            || p.media_port == 0
        {
            return Err(WireError::Range);
        }
        Ok(p)
    }

    /// The 64 bytes in clear, erased when dropped.
    #[must_use]
    pub fn to_bytes(&self) -> Zeroizing<[u8; PAYLOAD_LEN]> {
        let mut out = Zeroizing::new([0u8; PAYLOAD_LEN]);
        let mut w = Writer::new(&mut out[..]);
        w.u8(self.flows.to_byte());
        w.u8(1 | (u8::from(self.h265) << 1));
        w.u16(self.max_width);
        w.u16(self.max_height);
        w.u16(self.max_fps);
        w.u16(self.max_datagram);
        w.u32(self.media_index);
        w.u16(self.media_port);
        w.u8(u8::from(self.multicast));
        w.bytes(&self.confirmation);
        w.zeros(31);
        debug_assert!(w.done());
        out
    }
}

/// Outcome of a Resp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// 0: accepted.
    Accepted,
    /// 1: busy.
    Busy,
    /// 2: not allowed.
    NotAllowed,
    /// 3: nothing in common.
    NothingInCommon,
    /// 4: accepted, waiting for consent.
    Waiting,
    /// 5: suspect keys (the alarm).
    Suspect,
    /// 6: chain busy (read-only handshake).
    ChainBusy,
}

impl Outcome {
    fn from_byte(b: u8) -> Result<Self, WireError> {
        Ok(match b {
            0 => Self::Accepted,
            1 => Self::Busy,
            2 => Self::NotAllowed,
            3 => Self::NothingInCommon,
            4 => Self::Waiting,
            5 => Self::Suspect,
            6 => Self::ChainBusy,
            _ => return Err(WireError::Range),
        })
    }

    /// The byte of the payload.
    #[must_use]
    pub fn to_byte(self) -> u8 {
        match self {
            Self::Accepted => 0,
            Self::Busy => 1,
            Self::NotAllowed => 2,
            Self::NothingInCommon => 3,
            Self::Waiting => 4,
            Self::Suspect => 5,
            Self::ChainBusy => 6,
        }
    }

    /// Outcomes 0 and 4: the session starts.
    #[must_use]
    pub fn starts_session(self) -> bool {
        matches!(self, Self::Accepted | Self::Waiting)
    }
}

/// The audio parameters of a Resp that grants audio.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Audio {
    /// Opus bitrate, one of `AUDIO_BITRATES`.
    pub bitrate: u32,
    /// Frame duration, 10 or 20 ms.
    pub frame_ms: u8,
    /// Channels, 1 or 2.
    pub channels: u8,
    /// A: size of the unicast audio datagrams.
    pub datagram: u16,
}

impl Audio {
    /// The audio bytes of a payload without audio: all zero.
    const NONE: Self = Self {
        bitrate: 0,
        frame_ms: 0,
        channels: 0,
        datagram: 0,
    };

    /// A for a bitrate and a frame duration: `bitrate x ms / 8000 + 56`.
    #[must_use]
    pub fn datagram_for(bitrate: u32, frame_ms: u8) -> Option<u16> {
        let bytes = bitrate
            .checked_mul(u32::from(frame_ms))?
            .checked_div(8000)?;
        u16::try_from(bytes.checked_add(AUDIO_OVERHEAD)?).ok()
    }

    fn valid(self) -> bool {
        AUDIO_BITRATES.contains(&self.bitrate)
            && matches!(self.frame_ms, 10 | 20)
            && matches!(self.channels, 1 | 2)
            && Self::datagram_for(self.bitrate, self.frame_ms) == Some(self.datagram)
            && self.datagram <= DATAGRAM_MAX
    }
}

/// The session parameters of a Resp with outcome 0 or 4.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Session {
    /// Flows granted.
    pub flows: Flows,
    /// Codec in use with video: 1 H.264, 2 H.265.
    pub codec: u8,
    /// Media path: multicast (parameters in GROUP).
    pub multicast: bool,
    /// D: size of the video datagrams, 576 to 1400 with video, 0 without.
    pub video_datagram: u16,
    /// Media index of T, never 0.
    pub media_index: u32,
    /// Audio parameters, with the audio flow.
    pub audio: Option<Audio>,
    /// Local address of the connection on T: IPv6, or IPv4 in the
    /// last 4 bytes with the first 12 zero.
    pub local_addr: [u8; 16],
    /// Local port of the connection on T, never 0.
    pub local_port: u16,
}

/// Payload of the Resp, 64 bytes in clear (section 8.7). It carries the
/// confirmation of T: it is erased when dropped.
pub struct RespPayload {
    /// The outcome.
    pub outcome: Outcome,
    /// With outcome 0 and 4 only: the session parameters.
    pub session: Option<Session>,
    /// Confirmation of T on this chain, or zero (outcomes 0 to 4 and 6).
    pub confirmation: [u8; 16],
    /// Highest Hello counter T accepted on this chain, at most 2^62
    /// (outcomes 0 to 4 and 6).
    pub t_max: u64,
}

impl Drop for RespPayload {
    fn drop(&mut self) {
        self.confirmation.zeroize();
        if let Some(s) = self.session.as_mut() {
            s.local_addr.zeroize();
        }
    }
}

fn addr_ok(a: &[u8; 16]) -> bool {
    let mapped = a.get(..10).is_some_and(|z| z.iter().all(|&b| b == 0))
        && a.get(10..12) == Some(&[0xFF, 0xFF][..]);
    !mapped && a.iter().any(|&b| b != 0)
}

/// The fields of a Resp payload that depend on the outcome (bytes 1 to 17
/// and 42 to 59), read before the rules of the outcome are applied.
struct RespFields {
    flows: Flows,
    codec: u8,
    path: u8,
    video_datagram: u16,
    media_index: u32,
    audio: Audio,
    local_addr: [u8; 16],
    local_port: u16,
}

impl Drop for RespFields {
    fn drop(&mut self) {
        self.local_addr.zeroize();
    }
}

impl RespFields {
    /// Bytes 1 to 17 and 42 to 59 all zero: outcomes 1, 2, 3, 5 and 6.
    fn all_zero(&self) -> bool {
        self.flows.is_empty()
            && self.codec == 0
            && self.path == 0
            && self.video_datagram == 0
            && self.media_index == 0
            && self.audio == Audio::NONE
            && self.local_addr.iter().all(|&x| x == 0)
            && self.local_port == 0
    }

    /// The session of outcome 0 or 4: every field in its range. Without
    /// audio bytes 10 to 17 are zero; without video the codec and D are zero
    /// and control is not granted (section 8.7); the local address is not
    /// IPv4-mapped nor all zero and the local port not 0 (section 8.7).
    fn session(&self) -> Result<Session, WireError> {
        let audio = if self.flows.audio {
            self.audio.valid().then_some(self.audio)
        } else {
            (self.audio == Audio::NONE).then_some(Audio::NONE)
        };
        let video_ok = if self.flows.video {
            matches!(self.codec, 1 | 2) && datagram_ok(self.video_datagram)
        } else {
            self.codec == 0 && self.video_datagram == 0 && !self.flows.control
        };
        match audio {
            Some(au)
                if video_ok
                    && (self.flows.video || self.flows.audio)
                    && self.path <= 1
                    && self.media_index != 0
                    && addr_ok(&self.local_addr)
                    && self.local_port != 0 =>
            {
                Ok(Session {
                    flows: self.flows,
                    codec: self.codec,
                    multicast: self.path == 1,
                    video_datagram: self.video_datagram,
                    media_index: self.media_index,
                    audio: self.flows.audio.then_some(au),
                    local_addr: self.local_addr,
                    local_port: self.local_port,
                })
            }
            _ => Err(WireError::Range),
        }
    }
}

/// The maximum of T in a Resp payload in clear (offset 34), read before the
/// payload is parsed: R tells a maximum above 2^62 (the chain unusable
/// until the pair is replaced) from the other failures of the payload.
#[must_use]
pub fn resp_t_max(b: &[u8; PAYLOAD_LEN]) -> u64 {
    let mut x = [0u8; 8];
    if let Some(s) = b.get(34..42) {
        x.copy_from_slice(s);
    }
    u64::from_be_bytes(x)
}

impl RespPayload {
    /// Parse the payload in clear, with the rules of section 8.7 for each
    /// outcome: 0 and 4 every field; 1, 2, 3 and 6 the confirmation and the
    /// maximum only (section 8.7 for 1 to 3), the rest zero; 5 nothing but
    /// the outcome. Without audio bytes 10 to 17 are zero; without video the
    /// codec and D are zero and control is not granted (section 8.7). A
    /// local address IPv4-mapped or all zero, and a local port 0, are
    /// refused (section 8.7: T writes an IPv4 address as IPv4).
    pub fn parse(b: &[u8; PAYLOAD_LEN]) -> Result<Self, WireError> {
        let mut r = Reader::new(b);
        let outcome = Outcome::from_byte(r.u8()?)?;
        let flows = Flows::from_byte(r.u8()?)?;
        let codec = r.u8()?;
        let path = r.u8()?;
        let video_datagram = r.u16()?;
        let media_index = r.u32()?;
        let bitrate = r.u32()?;
        let frame_ms = r.u8()?;
        let channels = r.u8()?;
        let audio_datagram = r.u16()?;
        let confirmation: [u8; 16] = r.arr()?;
        let t_max = r.u64()?;
        let local_addr: [u8; 16] = r.arr()?;
        let local_port = r.u16()?;
        r.zeros(4)?;
        r.end()?;
        let fields = RespFields {
            flows,
            codec,
            path,
            video_datagram,
            media_index,
            audio: Audio {
                bitrate,
                frame_ms,
                channels,
                datagram: audio_datagram,
            },
            local_addr,
            local_port,
        };
        let session = match outcome {
            Outcome::Accepted | Outcome::Waiting if t_max <= T_MAX_LIMIT => Some(fields.session()?),
            Outcome::Busy | Outcome::NotAllowed | Outcome::NothingInCommon | Outcome::ChainBusy
                if fields.all_zero() && t_max <= T_MAX_LIMIT =>
            {
                None
            }
            Outcome::Suspect
                if fields.all_zero() && t_max == 0 && confirmation.iter().all(|&x| x == 0) =>
            {
                None
            }
            _ => return Err(WireError::Range),
        };
        Ok(Self {
            outcome,
            session,
            confirmation,
            t_max,
        })
    }

    /// The 64 bytes in clear, erased when dropped. A payload built by the
    /// core follows the rules of `parse`; the tests check that every payload
    /// they build parses.
    #[must_use]
    pub fn to_bytes(&self) -> Zeroizing<[u8; PAYLOAD_LEN]> {
        let mut out = Zeroizing::new([0u8; PAYLOAD_LEN]);
        let mut w = Writer::new(&mut out[..]);
        w.u8(self.outcome.to_byte());
        match &self.session {
            Some(s) => {
                w.u8(s.flows.to_byte());
                w.u8(s.codec);
                w.u8(u8::from(s.multicast));
                w.u16(s.video_datagram);
                w.u32(s.media_index);
                match s.audio {
                    Some(au) => {
                        w.u32(au.bitrate);
                        w.u8(au.frame_ms);
                        w.u8(au.channels);
                        w.u16(au.datagram);
                    }
                    None => w.zeros(8),
                }
            }
            None => w.zeros(17),
        }
        w.bytes(&self.confirmation);
        w.u64(self.t_max);
        match &self.session {
            Some(s) => {
                w.bytes(&s.local_addr);
                w.u16(s.local_port);
            }
            None => w.zeros(18),
        }
        w.zeros(4);
        debug_assert!(w.done());
        out
    }
}
