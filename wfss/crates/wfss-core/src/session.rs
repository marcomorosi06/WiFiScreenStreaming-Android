// A session on the control channel (part 3 of the specification,
// sections 18 to 22), on either side, sans-IO. It takes the bytes of the TCP
// connection after the handshake and the instants of the raw clock (ms), and
// returns the records to send at their turns, the frames for the
// application, and the verdicts of part 3:
//
// - records of 256 bytes with the keys of the session and their counters
//   (record), at the rate fixed at the start: T every 100 ms, R every 10 ms
//   with control possible and every 100 ms otherwise; turns s + k x p from
//   the event that starts the rate (section 18.1), one record per turn at
//   most, a turn skipped when the socket does not take a whole record;
// - the first records: each side sends one at the start, all PADDING,
//   T right after the Resp and R right after the write of rule 3; T then
//   waits at most 30 s for the first record of R and sends nothing else; the
//   first valid record of the other side confirms the session (rule 6:
//   `Action::Confirm`, for the writer of the chain), unless it carries BYE 6,
//   which on T is the alarm of rule 5 on R (`Action::Bye6`);
// - the frames of each record parsed and checked (wire::ctl, sections 19.1
//   and 19.2), then the rules of part 3 on them: the echo (echo, section 20),
//   the reserves (reserve, section 18.1), the silence of 3 s, the time
//   before consent (19.6), CONFIG and AUDIO_PARAMS against the Init (19.4,
//   19.5), the buckets of the CONFIGs on R and on T and the changes of codec
//   (19.4), the epochs of AUDIO_ACK, the entry keys and FORGET (section 19.9),
//   BYE (19.10);
// - the frames the application queues, put in each record in the order of
//   19.2 while they fit; the frames of a rule (PING, PONG, the piece of the
//   rekey) always fit;
// - the rekey (rekey, section 22): R starts it 120 s after the end of the
//   previous one plus a phase of 0 to 30 s chosen per session; six pieces per
//   side in consecutive records; the switch of the keys on the control channel
//   and the new media keys (`Action::MediaKeys`); the limits of T (90 s,
//   210 s) and the 20 s of a failure (section 22 for what is not written).
//
// - on R, the control side of part 5 (crate::control_r, `Session::control`):
//   the checks of R on CONTROL_STATE (BYE 4), the CONTROL_ACK of each one in
//   the next record, the request and the release, the commands under the
//   bucket of R (section 33.9), in their place at the end of the record.
//
// What the application does with the other frames of parts 4 and 5 (media,
// viewers, the grant on T) is not here: those frames pass through, checked
// only against the limits of their fields.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The session machine of the control channel.

use alloc::boxed::Box;
use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec::Vec;

use wfss_wire::ctl::{
    self, AudioParams, Config, Dir, Frame, KeyBytes, PLAIN_LEN, Prefs, REKEY_PIECE, REKEY_PIECES,
    RecordWriter, State, ty,
};
use wfss_wire::hs::{InitPayload, Outcome, RespPayload};
use zeroize::Zeroizing;

use crate::Error;
use crate::consts::{
    CODEC_CHANGES_MAX, CODEC_CHANGES_MS, CONFIG_REFILL_R, CONFIG_REFILL_T, CONFIG_TOKENS_R,
    CONFIG_TOKENS_T, ECHO_MAX_MS, FIRST_RECORD_WAIT_MS, R_RECORD_FAST_MS, R_RECORD_SLOW_MS,
    RECORD_LEN, REKEY_AFTER_MS, REKEY_FAIL_MS, REKEY_MAX_MS, REKEY_MIN_MS, REKEY_PHASE_MS,
    REKEY_R_LEN, REKEY_T_LEN, SILENCE_MS, T_RECORD_MS,
};
use crate::control_r::ControlRx;
use crate::crypto::sha256;
use crate::ct::ct_eq;
use crate::echo::Pings;
use crate::keys::SessionKeys;
use crate::record::Channel;
use crate::rekey::{RekeyInitiator, RekeyKeys, respond};
use crate::reserve::{Reserve, Tokens};
use crate::rng::{Rng, below};
use crate::secret::Secret;

/// The side of the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// R, which opened the connection.
    R,
    /// T, which answered.
    T,
}

impl Role {
    fn dir(self) -> Dir {
        match self {
            Self::R => Dir::R,
            Self::T => Dir::T,
        }
    }

    fn peer(self) -> Dir {
        match self {
            Self::R => Dir::T,
            Self::T => Dir::R,
        }
    }
}

/// The maxima of the Init of R, which R holds T to (sections 19.4, 19.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    /// Maximum width.
    pub max_width: u16,
    /// Maximum height.
    pub max_height: u16,
    /// Maximum fps, 0 for none.
    pub max_fps: u16,
    /// Largest datagram.
    pub max_datagram: u16,
    /// R decodes H.265 (bit 0 of the codecs of the Init): a CONFIG may then
    /// carry codec 2 as well as 1 (section 26).
    pub h265: bool,
}

/// What a session needs from its handshake.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent flags of the protocol"
)]
pub struct Params {
    /// This side.
    pub role: Role,
    /// Control possible (bit 2 of the flows granted): R sends every 10 ms.
    pub control: bool,
    /// Outcome 4: T waits for the consent of its person (section 19.6).
    pub waiting: bool,
    /// A guest session: no entry keys and no FORGET.
    pub guest: bool,
    /// The video flow was granted.
    pub video: bool,
    /// The audio flow was granted.
    pub audio: bool,
    /// The codec of the Resp with video (1 or 2), 0 without; a CONFIG may
    /// change it within what R decodes (`Limits::h265`).
    pub codec: u8,
    /// The media index of this side.
    pub own_index: u32,
    /// The media index of the other side.
    pub peer_index: u32,
    /// The maxima of the Init (they bind T; known to both sides).
    pub limits: Limits,
}

impl Params {
    /// The parameters of a session from the Init and the Resp of its
    /// handshake, for `role`. `None` unless the outcome is 0 or 4.
    #[must_use]
    pub fn from_handshake(
        role: Role,
        init: &InitPayload,
        resp: &RespPayload,
        guest: bool,
    ) -> Option<Self> {
        let s = resp.session.as_ref()?;
        let waiting = match resp.outcome {
            Outcome::Accepted => false,
            Outcome::Waiting => true,
            _ => return None,
        };
        let (own_index, peer_index) = match role {
            Role::R => (init.media_index, s.media_index),
            Role::T => (s.media_index, init.media_index),
        };
        Some(Self {
            role,
            control: s.flows.control,
            waiting,
            guest,
            video: s.flows.video,
            audio: s.flows.audio,
            codec: if s.flows.video { s.codec } else { 0 },
            own_index,
            peer_index,
            limits: Limits {
                max_width: init.max_width,
                max_height: init.max_height,
                max_fps: init.max_fps,
                max_datagram: init.max_datagram,
                h265: init.h265,
            },
        })
    }
}

/// The media indices of the open sessions of this device: a new one is
/// never 0, different from `previous` and from those of the other open
/// sessions (section 22).
pub trait Indices {
    /// A new media index for this session.
    fn fresh(&mut self, previous: u32) -> u32;
}

/// The context of one call.
pub struct Ctx<'a> {
    /// The random source.
    pub rng: &'a mut dyn Rng,
    /// The media indices of the device.
    pub indices: &'a mut dyn Indices,
    /// The raw clock, now (ms).
    pub raw: u64,
    /// The socket takes a whole new record now: the last record handed is
    /// entirely in the socket, and the socket accepts more.
    pub writable: bool,
}

/// A frame of parts 4 and 5 (and `VIEW_STATE`, CONFIG, ...), owned: what the
/// application queues and what it receives. The frames of the rules of
/// part 3 (PING, PONG, `REKEY_PART`, `ENTRY_KEY`, `ENTRY_KEY_ACK`, FORGET,
/// BYE) belong to the session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Owned {
    /// A command `01` to `08`.
    Command {
        /// The type.
        ty: u8,
        /// The content.
        body: Vec<u8>,
    },
    /// CONFIG.
    Config(Config),
    /// STATE.
    State(State),
    /// PREFS.
    Prefs(Prefs),
    /// CLOCK.
    Clock {
        /// Video capture instant, us.
        video: u64,
        /// Audio sample position.
        audio: u64,
    },
    /// `AUDIO_PARAMS`.
    AudioParams(AudioParams),
    /// `AUDIO_ACK`.
    AudioAck(u8),
    /// `VIEW_STATE`.
    ViewState(u8),
    /// GROUP.
    Group(Box<[u8; 100]>),
    /// `GROUP_ACK`.
    GroupAck {
        /// The group.
        group: u32,
        /// The epoch.
        epoch: u32,
    },
    /// PATH.
    Path(u8),
    /// `CONTROL_REQUEST`.
    ControlRequest,
    /// `CONTROL_STATE`.
    ControlState {
        /// The state.
        state: u8,
        /// The epoch.
        epoch: u16,
    },
    /// `CONTROL_RELEASE`.
    ControlRelease,
    /// `CONTROL_ACK`.
    ControlAck(u16),
}

impl Owned {
    /// The frame to write.
    #[must_use]
    pub fn frame(&self) -> Frame<'_> {
        match self {
            Self::Command { ty, body } => Frame::Command { ty: *ty, body },
            Self::Config(c) => Frame::Config(*c),
            Self::State(s) => Frame::State(*s),
            Self::Prefs(p) => Frame::Prefs(*p),
            Self::Clock { video, audio } => Frame::Clock {
                video: *video,
                audio: *audio,
            },
            Self::AudioParams(a) => Frame::AudioParams(*a),
            Self::AudioAck(e) => Frame::AudioAck(*e),
            Self::ViewState(v) => Frame::ViewState(*v),
            Self::Group(g) => Frame::Group(g),
            Self::GroupAck { group, epoch } => Frame::GroupAck {
                group: *group,
                epoch: *epoch,
            },
            Self::Path(p) => Frame::Path(*p),
            Self::ControlRequest => Frame::ControlRequest,
            Self::ControlState { state, epoch } => Frame::ControlState {
                state: *state,
                epoch: *epoch,
            },
            Self::ControlRelease => Frame::ControlRelease,
            Self::ControlAck(e) => Frame::ControlAck(*e),
        }
    }

    /// The owned copy of a frame of the application; `None` for the frames
    /// of the session.
    #[must_use]
    pub fn from_frame(f: &Frame<'_>) -> Option<Self> {
        Some(match *f {
            Frame::Command { ty, body } => Self::Command {
                ty,
                body: body.to_vec(),
            },
            Frame::Config(c) => Self::Config(c),
            Frame::State(s) => Self::State(s),
            Frame::Prefs(p) => Self::Prefs(p),
            Frame::Clock { video, audio } => Self::Clock { video, audio },
            Frame::AudioParams(a) => Self::AudioParams(a),
            Frame::AudioAck(e) => Self::AudioAck(e),
            Frame::ViewState(v) => Self::ViewState(v),
            Frame::Group(g) => Self::Group(Box::new(*g)),
            Frame::GroupAck { group, epoch } => Self::GroupAck { group, epoch },
            Frame::Path(p) => Self::Path(p),
            Frame::ControlRequest => Self::ControlRequest,
            Frame::ControlState { state, epoch } => Self::ControlState { state, epoch },
            Frame::ControlRelease => Self::ControlRelease,
            Frame::ControlAck(e) => Self::ControlAck(e),
            Frame::RekeyPart { .. }
            | Frame::EntryKey(_)
            | Frame::EntryKeyAck(_)
            | Frame::Forget
            | Frame::Bye(_)
            | Frame::Ping(_)
            | Frame::Pong(_) => return None,
        })
    }

    fn ty(&self) -> u8 {
        ctl::type_of(&self.frame())
    }
}

/// The frames T may not send before `VIEW_STATE` 1 with outcome 4 (19.6).
fn before_consent_forbidden(t: u8) -> bool {
    matches!(
        t,
        ty::STATE | ty::CLOCK | ty::CONFIG | ty::AUDIO_PARAMS | ty::PATH | ty::GROUP | ty::PREFS
    )
}

/// The media keys after a rekey: send with `tx_key` to `tx_index`, receive
/// with `rx_key` on `rx_index`; the old index is still accepted until the
/// first datagram with the new one, for at most 2 s (section 22).
pub struct MediaKeys {
    /// The index to send to (the new index of the other side).
    pub tx_index: u32,
    /// The key to send with.
    pub tx_key: Secret<32>,
    /// The index to receive on (the new index of this side).
    pub rx_index: u32,
    /// The key to receive with.
    pub rx_key: Secret<32>,
}

/// How a session ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// This side sent BYE with this reason.
    ByeSent(u8),
    /// The other side sent BYE with this reason.
    ByeReceived(u8),
    /// This side had to close with this reason and could not send its BYE
    /// (before the rate started, or the socket did not take it in 1 s).
    NoBye(u8),
    /// A record failed its tag: closed without anything more.
    Tag,
    /// The peer closed the connection.
    PeerClosed,
    /// T: no first record of R within 30 s of the Resp (closed
    /// without a record).
    NoFirstRecord,
    /// A counter reached its limit, or the random source failed.
    Failed,
}

/// An event of the session.
#[derive(Clone, Copy, Debug)]
pub enum Event<'a> {
    /// Bytes of the connection, in order.
    Bytes(&'a [u8]),
    /// The peer closed or reset the connection.
    PeerClosed,
    /// The record with the entry key received (`Action::EntryKey`) is
    /// written: send `ENTRY_KEY_ACK` with this hash.
    EntryKeyWritten([u8; 8]),
    /// Close with BYE and this reason (8: FORGET and BYE 8).
    Close(u8),
}

/// T: what the control side of T needs of a valid record of R, before its
/// frames (`crate::control_t`): the instant, the echo after the PONG of the
/// record, and that PONG.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RecordIn {
    /// The raw instant the record was read.
    pub at: u64,
    /// The instant the age of the echo counts from, after the PONG of this
    /// record; `None` before the first PING.
    pub echo_base: Option<u64>,
    /// The PONG of this record: the sending instant of its PING and the
    /// round trip.
    pub pong: Option<(u64, u64)>,
}

/// An action for the caller.
pub enum Action {
    /// Write this record on the connection, whole.
    Send(Box<[u8; RECORD_LEN]>),
    /// T: a valid record of R; its frames follow as `Frame` (section 30.4).
    RecordIn(RecordIn),
    /// A frame for the application.
    Frame(Owned),
    /// Rule 6: the first valid record of the other side: write the
    /// confirmation of the chain (on T `Ingress`, on R `Outbound`).
    Confirm {
        /// The fingerprint of the session.
        fingerprint: [u8; 16],
    },
    /// T: the first record of R carries BYE 6, the alarm of rule 5 on R:
    /// mark the chain blocked and show the alarm (`Ingress`).
    Bye6,
    /// The other side sent its entry key: write it (`wfas3_ext_entry_key_in`)
    /// and answer with `Event::EntryKeyWritten`.
    EntryKey(Box<Secret<32>>),
    /// The other side wrote the entry key of this side
    /// (`wfas3_ext_entry_ack_in`).
    EntryKeyAck([u8; 8]),
    /// The other side removed the pair (`wfas3_ext_forget_in`).
    Forget,
    /// New media keys after a rekey.
    MediaKeys(Box<MediaKeys>),
    /// The session ended: close the connection after the records handed.
    Ended(End),
    /// Call `poll` at this raw instant.
    Wake {
        /// Instant.
        at: u64,
    },
}

/// Most frames the application may have queued.
pub const QUEUE_MAX: usize = 256;
/// How long a BYE waits for its turn (an implementation choice).
pub const BYE_WAIT_MS: u64 = 1000;

/// The stage of a rekey.
enum Rk {
    Idle,
    /// R sends its pieces.
    RSend {
        init: Box<RekeyInitiator>,
        msg: Box<[u8; REKEY_R_LEN]>,
        next: u8,
        at: u64,
        own: u32,
    },
    /// R waits for the pieces of T.
    RWait {
        init: Box<RekeyInitiator>,
        buf: Box<[u8; REKEY_T_LEN]>,
        next: u8,
        at: u64,
        own: u32,
    },
    /// R switched: the next record of T ends the rekey.
    RSwitched {
        at: u64,
    },
    /// T receives the pieces of R.
    TRecv {
        buf: Box<[u8; REKEY_R_LEN]>,
        next: u8,
        at: u64,
    },
    /// T sends its pieces.
    TSend {
        msg: Box<[u8; REKEY_T_LEN]>,
        next: u8,
        at: u64,
        keys: Box<RekeyKeys>,
        own: u32,
        peer: u32,
    },
    /// T switched its sending key: the first record of R with the new key
    /// ends the rekey.
    TSwitched {
        at: u64,
        keys: Box<RekeyKeys>,
        own: u32,
        peer: u32,
    },
}

impl Rk {
    fn started(&self) -> Option<u64> {
        match self {
            Self::Idle => None,
            Self::RSend { at, .. }
            | Self::RWait { at, .. }
            | Self::RSwitched { at }
            | Self::TRecv { at, .. }
            | Self::TSend { at, .. }
            | Self::TSwitched { at, .. } => Some(*at),
        }
    }
}

/// The entry keys of the session (section 19.9).
#[derive(Default)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent flags of the protocol"
)]
struct Entry {
    /// An `ENTRY_KEY` of the other side arrived.
    key_in: bool,
    /// The `ENTRY_KEY_ACK` to send.
    ack_due: Option<[u8; 8]>,
    /// The `ENTRY_KEY_ACK` was sent.
    ack_sent: bool,
    /// The `ENTRY_KEY` of this side to send.
    key_out: Option<Secret<32>>,
    /// The hash of the `ENTRY_KEY` of this side, once sent.
    sent_hash: Option<[u8; 8]>,
    /// An `ENTRY_KEY_ACK` of the other side arrived.
    ack_in: bool,
    /// This side asked to send its key once.
    asked: bool,
}

/// One session.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent flags of the protocol"
)]
pub struct Session {
    p: Params,
    fingerprint: Secret<16>,
    tx: Channel,
    rx: Channel,
    rx_new: Option<Channel>,
    psk: Secret<32>,
    start: u64,
    first_in: bool,
    turns: Option<(u64, u64)>,
    next_turn: u64,
    last_valid: u64,
    reserve: Reserve,
    /// The bucket of the CONFIGs (19.4): on R those of T, on T its
    /// own.
    configs: Tokens,
    /// R: the codec of the last CONFIG, and the instants of the changes of
    /// codec in the last `CODEC_CHANGES_MS` (each a new decoder child).
    codec_now: u8,
    codec_changes: VecDeque<u64>,
    pings: Pings,
    pong: Option<[u8; 4]>,
    inbuf: Zeroizing<[u8; RECORD_LEN]>,
    inlen: usize,
    queues: BTreeMap<u8, VecDeque<Owned>>,
    /// R: the control side of part 5.
    ctl_r: Option<ControlRx>,
    queued: usize,
    view_queued: bool,
    view_open: bool,
    epochs: [u64; 4],
    entry: Entry,
    forget_in: bool,
    bye: Option<(u8, u64)>,
    rk: Rk,
    last_end: Option<u64>,
    phase: u64,
    number: u32,
    done: u32,
    ended: bool,
    rtt: Option<u64>,
    origins: (u64, u64),
    out: Vec<Action>,
}

/// The frames of R that its control side writes, not the application.
fn control_r_owns(t: u8) -> bool {
    (ty::COMMAND_FIRST..=ty::COMMAND_LAST).contains(&t)
        || matches!(
            t,
            ty::CONTROL_ACK | ty::CONTROL_RELEASE | ty::CONTROL_REQUEST
        )
}

fn period_of(p: &Params) -> u64 {
    match p.role {
        Role::T => T_RECORD_MS,
        Role::R if p.control => R_RECORD_FAST_MS,
        Role::R => R_RECORD_SLOW_MS,
    }
}

fn fits(w: &RecordWriter, f: &Frame<'_>) -> bool {
    ctl::wire_len(f) <= w.free()
}

fn piece_of<const N: usize>(msg: &[u8; N], k: u8) -> &[u8] {
    let from = usize::from(k).saturating_mul(REKEY_PIECE).min(N);
    let to = from.saturating_add(REKEY_PIECE).min(N);
    msg.get(from..to).unwrap_or(&[])
}

fn put_piece<const N: usize>(buf: &mut [u8; N], k: u8, data: &[u8]) -> Result<(), Error> {
    let from = usize::from(k).saturating_mul(REKEY_PIECE);
    let to = from.checked_add(data.len()).ok_or(Error::State)?;
    buf.get_mut(from..to)
        .ok_or(Error::State)?
        .copy_from_slice(data);
    Ok(())
}

/// A record of R that carries only BYE 6, the first of its session: the
/// alarm of rule 5 on R (section 11.4, `outbound::Action::Bye6`).
pub fn bye6_record(keys: &SessionKeys) -> Result<Box<[u8; RECORD_LEN]>, Error> {
    let mut w = RecordWriter::new(Dir::R);
    w.push(&Frame::Bye(6))?;
    let pt = w.finish()?;
    Ok(Box::new(Channel::new(keys.ctl_r2t()).seal(&pt)?))
}

/// What a valid record asks after its frames were read.
enum Verdict {
    Go,
    Stop,
}

impl Session {
    /// A session after its handshake, at `cx.raw`: the first record of this
    /// side leaves now, all PADDING. `keys` stay with the caller,
    /// which needs the media keys and `K_code`.
    pub fn new(p: Params, keys: &SessionKeys, cx: &mut Ctx<'_>) -> Result<Self, Error> {
        let now = cx.raw;
        let (tx, rx) = match p.role {
            Role::R => (keys.ctl_r2t(), keys.ctl_t2r()),
            Role::T => (keys.ctl_t2r(), keys.ctl_r2t()),
        };
        let phase = below(cx.rng, REKEY_PHASE_MS.saturating_add(1))?;
        let mut origin = [0u8; 16];
        cx.rng.fill(&mut origin)?;
        let (first, second) = origin.split_first_chunk::<8>().ok_or(Error::State)?;
        let second: &[u8; 8] = second.try_into().map_err(|_| Error::State)?;
        let origins = (u64::from_be_bytes(*first), u64::from_be_bytes(*second));
        let mut me = Self {
            p,
            fingerprint: Secret::new(*keys.fingerprint()),
            tx: Channel::new(tx),
            rx: Channel::new(rx),
            rx_new: None,
            psk: Secret::new(*keys.rekey()),
            start: now,
            first_in: false,
            turns: None,
            next_turn: 0,
            last_valid: now,
            reserve: Reserve::for_peer_of(p.role == Role::T, p.control, now),
            configs: match p.role {
                Role::R => Tokens::new(CONFIG_TOKENS_R, CONFIG_REFILL_R, now),
                Role::T => Tokens::new(CONFIG_TOKENS_T, CONFIG_REFILL_T, now),
            },
            codec_now: p.codec,
            codec_changes: VecDeque::new(),
            pings: Pings::default(),
            pong: None,
            inbuf: Zeroizing::new([0; RECORD_LEN]),
            inlen: 0,
            queues: BTreeMap::new(),
            ctl_r: (p.role == Role::R).then(|| ControlRx::new(p.control, !p.waiting, keys.code())),
            queued: 0,
            view_queued: !p.waiting,
            view_open: !p.waiting,
            epochs: [0; 4],
            entry: Entry::default(),
            forget_in: false,
            bye: None,
            rk: Rk::Idle,
            last_end: None,
            phase,
            number: 1,
            done: 0,
            ended: false,
            rtt: None,
            origins,
            out: Vec::new(),
        };
        let pt = RecordWriter::new(p.role.dir()).finish()?;
        let rec = me.tx.seal(&pt)?;
        me.out.push(Action::Send(Box::new(rec)));
        Ok(me)
    }

    /// The two random origins of the clocks of this side (section 21): one
    /// for the instants, one for the positions of the audio samples.
    #[must_use]
    pub fn origins(&self) -> (u64, u64) {
        self.origins
    }

    /// The round trip of the last PONG, ms (T).
    #[must_use]
    pub fn rtt(&self) -> Option<u64> {
        self.rtt
    }

    /// The session has ended.
    #[must_use]
    pub fn ended(&self) -> bool {
        self.ended
    }

    /// Rekeys completed.
    #[must_use]
    pub fn rekeys(&self) -> u32 {
        self.done
    }

    /// The media indices in force: this side, the other side.
    #[must_use]
    pub fn indices(&self) -> (u32, u32) {
        (self.p.own_index, self.p.peer_index)
    }

    /// Queue a frame of the application. [`Error::State`] for a frame of the
    /// other direction or of the session, for a frame that 19.6 forbids
    /// before `VIEW_STATE` 1, for a frame of the control side of R (the
    /// commands, `CONTROL_REQUEST`, `CONTROL_RELEASE`, `CONTROL_ACK`: through
    /// `Session::control`), or after the end; [`Error::Format`] for a value
    /// outside its limits; [`Error::Full`] with `QUEUE_MAX` frames waiting.
    pub fn queue(&mut self, f: Owned) -> Result<(), Error> {
        if self.ended || self.bye.is_some() {
            return Err(Error::State);
        }
        let t = f.ty();
        let dir = self.p.role.dir();
        if ctl::rank(dir, t).is_none() || (self.p.role == Role::R && control_r_owns(t)) {
            return Err(Error::State);
        }
        if self.p.role == Role::T && !self.view_queued && before_consent_forbidden(t) {
            return Err(Error::State);
        }
        RecordWriter::new(dir).push(&f.frame())?;
        if self.queued >= QUEUE_MAX {
            return Err(Error::Full);
        }
        if f == Owned::ViewState(1) {
            self.view_queued = true;
        }
        self.queued = self.queued.saturating_add(1);
        self.queues.entry(t).or_default().push_back(f);
        Ok(())
    }

    /// R: the control side of the session (part 5), for the requests, the
    /// release and the commands of the person; `None` on T.
    pub fn control(&mut self) -> Option<&mut ControlRx> {
        self.ctl_r.as_mut()
    }

    /// R: the control side, to read.
    #[must_use]
    pub fn control_ref(&self) -> Option<&ControlRx> {
        self.ctl_r.as_ref()
    }

    /// Send the current entry key of this side once in this session
    /// (`wfas3_ext_entry_key_out`, after its record is written). Never in a
    /// guest session.
    pub fn send_entry_key(&mut self, key: &[u8; 32]) -> Result<(), Error> {
        if self.p.guest || self.entry.asked || self.ended || self.bye.is_some() {
            return Err(Error::State);
        }
        self.entry.asked = true;
        self.entry.key_out = Some(Secret::new(*key));
        Ok(())
    }

    /// Handle one event, then everything that is due.
    pub fn handle(&mut self, cx: &mut Ctx<'_>, ev: &Event<'_>) -> Vec<Action> {
        if !self.ended {
            match *ev {
                Event::Bytes(d) => self.on_bytes(cx, d),
                Event::PeerClosed => self.end(End::PeerClosed),
                Event::EntryKeyWritten(h) => {
                    if self.entry.key_in && !self.entry.ack_sent && self.entry.ack_due.is_none() {
                        self.entry.ack_due = Some(h);
                    }
                }
                Event::Close(reason) => self.close(reason.min(ctl::BYE_MAX), cx.raw),
            }
        }
        self.poll(cx)
    }

    fn end(&mut self, e: End) {
        if !self.ended {
            self.ended = true;
            self.queues.clear();
            if let Some(c) = self.ctl_r.as_mut() {
                c.stop();
            }
            self.entry.key_out = None;
            self.rx_new = None;
            self.rk = Rk::Idle;
            self.out.push(Action::Ended(e));
        }
    }

    /// Close with BYE `reason` at the next turn.
    fn close(&mut self, reason: u8, now: u64) {
        if self.bye.is_none() && !self.ended {
            self.bye = Some((reason, now));
            if let Some(c) = self.ctl_r.as_mut() {
                c.stop();
            }
        }
    }

    fn on_bytes(&mut self, cx: &mut Ctx<'_>, data: &[u8]) {
        let mut rest = data;
        while !rest.is_empty() && !self.ended && self.bye.is_none() {
            let want = RECORD_LEN.saturating_sub(self.inlen);
            let take = want.min(rest.len());
            let (head, tail) = rest.split_at(take);
            let end = self.inlen.saturating_add(take);
            if let Some(dst) = self.inbuf.get_mut(self.inlen..end) {
                dst.copy_from_slice(head);
            }
            self.inlen = end;
            rest = tail;
            if self.inlen == RECORD_LEN {
                self.inlen = 0;
                let rec = *self.inbuf;
                self.on_record(cx, &rec);
            }
        }
    }

    /// Decrypt with the new key of a rekey, then with the current one.
    /// `Ok(true)`: with the new key.
    fn open(
        &mut self,
        rec: &[u8; RECORD_LEN],
    ) -> Result<(Zeroizing<[u8; PLAIN_LEN]>, bool), Error> {
        if let Some(n) = self.rx_new.as_mut()
            && let Ok(pt) = n.open(rec)
        {
            return Ok((pt, true));
        }
        self.rx.open(rec).map(|pt| (pt, false))
    }

    fn on_record(&mut self, cx: &mut Ctx<'_>, rec: &[u8; RECORD_LEN]) {
        let now = cx.raw;
        // The reserve before the tag (18.1).
        if !self.reserve.has(now) {
            self.close(4, now);
            return;
        }
        let (pt, with_new) = match self.open(rec) {
            Ok(v) => v,
            Err(Error::Auth) => {
                self.end(End::Tag);
                return;
            }
            Err(_) => {
                self.end(End::Failed);
                return;
            }
        };
        self.reserve.take();
        self.last_valid = now;
        let Ok(frames) = ctl::parse(self.p.role.peer(), &pt) else {
            self.first_in = true;
            self.close(4, now);
            return;
        };
        let frames: Vec<Frame<'_>> = frames.collect();
        if matches!(self.first(&frames, now), Verdict::Stop) {
            return;
        }
        if with_new {
            self.t_switched(now);
        } else if let Rk::RSwitched { .. } = self.rk {
            // The first record of T with the new keys: the end for R.
            self.rk = Rk::Idle;
            self.last_end = Some(now);
            self.done = self.done.saturating_add(1);
        }
        if matches!(self.echo(&frames, now), Verdict::Stop) {
            return;
        }
        let piece = frames.iter().find_map(|f| match *f {
            Frame::RekeyPart { piece, data, .. } => Some((piece, data)),
            _ => None,
        });
        if let Err(reason) = self.on_piece(cx, piece) {
            self.close(reason, now);
            return;
        }
        for f in &frames {
            if matches!(self.on_frame(f, now), Verdict::Stop) {
                return;
            }
        }
    }

    /// The first valid record of the other side (rule 6).
    fn first(&mut self, frames: &[Frame<'_>], now: u64) -> Verdict {
        if self.first_in {
            return Verdict::Go;
        }
        self.first_in = true;
        if frames.contains(&Frame::Bye(6)) {
            if self.p.role == Role::T {
                self.out.push(Action::Bye6);
            }
            self.end(End::ByeReceived(6));
            return Verdict::Stop;
        }
        self.out.push(Action::Confirm {
            fingerprint: *self.fingerprint.expose(),
        });
        self.last_end = Some(now);
        if self.p.role == Role::T {
            self.turns = Some((now, T_RECORD_MS));
            self.next_turn = now;
        }
        Verdict::Go
    }

    /// T: the PONG before the other frames, then the age of the echo; R: the
    /// PING to answer, and the start of the rate.
    fn echo(&mut self, frames: &[Frame<'_>], now: u64) -> Verdict {
        match self.p.role {
            Role::T => {
                let mut pong = None;
                for f in frames {
                    if let Frame::Pong(v) = *f {
                        if let Ok(rtt) = self.pings.pong(v, now) {
                            self.rtt = Some(rtt);
                            pong = Some((now.saturating_sub(rtt), rtt));
                        } else {
                            self.close(4, now);
                            return Verdict::Stop;
                        }
                    }
                }
                if self.pings.age(now).is_some_and(|e| e > ECHO_MAX_MS) {
                    self.close(5, now);
                    return Verdict::Stop;
                }
                self.out.push(Action::RecordIn(RecordIn {
                    at: now,
                    echo_base: self.pings.base(),
                    pong,
                }));
            }
            Role::R => {
                for f in frames {
                    if let Frame::Ping(v) = *f {
                        self.pong = Some(v);
                        if self.turns.is_none() {
                            self.turns = Some((now, period_of(&self.p)));
                            self.next_turn = now;
                        }
                    }
                }
            }
        }
        Verdict::Go
    }

    /// T: the first record of R with the new key ends the rekey.
    fn t_switched(&mut self, now: u64) {
        if let Some(n) = self.rx_new.take() {
            self.rx = n;
        }
        if let Rk::TSwitched {
            keys, own, peer, ..
        } = core::mem::replace(&mut self.rk, Rk::Idle)
        {
            self.out.push(Action::MediaKeys(Box::new(MediaKeys {
                tx_index: peer,
                tx_key: Secret::new(*keys.med_t2r()),
                rx_index: own,
                rx_key: Secret::new(*keys.med_r2t()),
            })));
            self.p.own_index = own;
            self.p.peer_index = peer;
            self.psk = Secret::new(*keys.rekey());
            self.last_end = Some(now);
            self.done = self.done.saturating_add(1);
        }
    }

    /// A piece of the rekey, or none, in a valid record (section 22): the
    /// reason to close with, if any.
    fn on_piece(&mut self, cx: &mut Ctx<'_>, piece: Option<(u8, &[u8])>) -> Result<(), u8> {
        let now = cx.raw;
        match (&mut self.rk, piece, self.p.role) {
            // No piece: wrong only while the other side sends its pieces.
            (Rk::TRecv { .. }, None, _) => Err(4),
            (Rk::RWait { next, .. }, None, _) if *next > 0 => Err(4),
            (_, None, _) => Ok(()),
            (Rk::Idle, Some((0, data)), Role::T) => {
                // A rekey started too soon (90 s).
                let since = self.last_end.map_or(0, |e| now.saturating_sub(e));
                if since < REKEY_MIN_MS {
                    return Err(4);
                }
                let mut buf = Box::new([0u8; REKEY_R_LEN]);
                put_piece(&mut buf, 0, data).map_err(|_| 4u8)?;
                self.rk = Rk::TRecv {
                    buf,
                    next: 1,
                    at: now,
                };
                Ok(())
            }
            (Rk::TRecv { buf, next, .. }, Some((k, data)), Role::T) if k == *next => {
                put_piece(buf, k, data).map_err(|_| 4u8)?;
                *next = next.saturating_add(1);
                if *next == REKEY_PIECES {
                    self.t_respond(cx)
                } else {
                    Ok(())
                }
            }
            (Rk::RWait { buf, next, .. }, Some((k, data)), Role::R) if k == *next => {
                put_piece(buf, k, data).map_err(|_| 4u8)?;
                *next = next.saturating_add(1);
                if *next == REKEY_PIECES {
                    self.r_finish()
                } else {
                    Ok(())
                }
            }
            // A piece out of place, or a record without the next piece.
            _ => Err(4),
        }
    }

    /// T has the whole message of R: K1 to K12, then its pieces.
    fn t_respond(&mut self, cx: &mut Ctx<'_>) -> Result<(), u8> {
        let Rk::TRecv { buf, at, .. } = core::mem::replace(&mut self.rk, Rk::Idle) else {
            return Err(4);
        };
        let own = cx.indices.fresh(self.p.own_index);
        let (peer, msg, keys) =
            respond(self.number, self.psk.expose(), &buf, own, cx.rng).map_err(|_| 1u8)?;
        if peer == self.p.peer_index || own == 0 || own == self.p.own_index {
            return Err(1);
        }
        self.number = self.number.saturating_add(1);
        self.rk = Rk::TSend {
            msg,
            next: 0,
            at,
            keys: Box::new(keys),
            own,
            peer,
        };
        Ok(())
    }

    /// R has the whole message of T: K8 to K12, and the switch.
    fn r_finish(&mut self) -> Result<(), u8> {
        let Rk::RWait {
            init, buf, at, own, ..
        } = core::mem::replace(&mut self.rk, Rk::Idle)
        else {
            return Err(4);
        };
        let (peer, keys) = init.finish(&buf).map_err(|_| 1u8)?;
        if peer == self.p.peer_index {
            return Err(1);
        }
        self.tx = Channel::new(keys.ctl_r2t());
        self.rx = Channel::new(keys.ctl_t2r());
        self.psk = Secret::new(*keys.rekey());
        self.out.push(Action::MediaKeys(Box::new(MediaKeys {
            tx_index: peer,
            tx_key: Secret::new(*keys.med_r2t()),
            rx_index: own,
            rx_key: Secret::new(*keys.med_t2r()),
        })));
        self.p.own_index = own;
        self.p.peer_index = peer;
        self.rk = Rk::RSwitched { at };
        Ok(())
    }

    /// One frame of a valid record, in its order.
    fn on_frame(&mut self, f: &Frame<'_>, now: u64) -> Verdict {
        let bad = |s: &mut Self| {
            s.close(4, now);
            Verdict::Stop
        };
        match *f {
            Frame::Ping(_) | Frame::Pong(_) | Frame::RekeyPart { .. } => Verdict::Go,
            Frame::EntryKey(k) => {
                if self.p.guest || self.entry.key_in {
                    return bad(self);
                }
                self.entry.key_in = true;
                self.out.push(Action::EntryKey(Box::new(Secret::new(*k.0))));
                Verdict::Go
            }
            Frame::EntryKeyAck(h) => {
                let ok = !self.p.guest
                    && !self.entry.ack_in
                    && self.entry.sent_hash.is_some_and(|s| ct_eq(&s, &h));
                if !ok {
                    return bad(self);
                }
                self.entry.ack_in = true;
                self.out.push(Action::EntryKeyAck(h));
                Verdict::Go
            }
            Frame::Forget => {
                if self.p.guest {
                    return bad(self);
                }
                self.forget_in = true;
                Verdict::Go
            }
            Frame::ControlState { state, epoch } if self.p.role == Role::R => {
                // The checks of R (section 35), then the frame for the app.
                let ok = self
                    .ctl_r
                    .as_mut()
                    .is_some_and(|c| c.on_state(state, epoch, now).is_ok());
                if !ok {
                    return bad(self);
                }
                self.out
                    .push(Action::Frame(Owned::ControlState { state, epoch }));
                Verdict::Go
            }
            Frame::Bye(r) => {
                if self.forget_in {
                    self.out.push(Action::Forget);
                }
                self.end(End::ByeReceived(r));
                Verdict::Stop
            }
            _ => {
                if self.allowed(f, now) {
                    if let Some(o) = Owned::from_frame(f) {
                        self.out.push(Action::Frame(o));
                    }
                    Verdict::Go
                } else {
                    bad(self)
                }
            }
        }
    }

    /// The rules of 19.4 to 19.6 on a frame of the application.
    fn allowed(&mut self, f: &Frame<'_>, now: u64) -> bool {
        let t = ctl::type_of(f);
        match self.p.role {
            Role::R => {
                if !self.view_open && before_consent_forbidden(t) {
                    return false;
                }
                match *f {
                    Frame::ViewState(v) => {
                        if v == 1 {
                            self.view_open = true;
                            if let Some(c) = self.ctl_r.as_mut() {
                                c.view_opened();
                            }
                        }
                        true
                    }
                    Frame::Config(c) => self.config_ok(&c) && self.config_in(&c, now),
                    Frame::AudioParams(a) => {
                        let max = self.p.limits.max_datagram;
                        self.p.audio && a.a <= max && a.a_group <= max
                    }
                    _ => true,
                }
            }
            Role::T => match *f {
                Frame::AudioAck(e) => self.epoch_sent(e),
                _ => true,
            },
        }
    }

    fn config_ok(&self, c: &Config) -> bool {
        let l = &self.p.limits;
        self.p.video
            && (c.codec == 1 || (c.codec == 2 && l.h265))
            && c.width <= l.max_width
            && c.height <= l.max_height
            && (l.max_fps == 0 || c.fps <= l.max_fps)
    }

    /// R: the bucket of the CONFIGs of T, and the changes of codec, each a
    /// new decoder child (section 36.8): a CONFIG without a
    /// token, or the change of codec past `CODEC_CHANGES_MAX` in
    /// `CODEC_CHANGES_MS`, closes with BYE 4.
    fn config_in(&mut self, c: &Config, now: u64) -> bool {
        if !self.configs.has(now) {
            return false;
        }
        self.configs.take();
        if c.codec != self.codec_now {
            self.codec_now = c.codec;
            while self
                .codec_changes
                .front()
                .is_some_and(|&t| now.saturating_sub(t) >= CODEC_CHANGES_MS)
            {
                self.codec_changes.pop_front();
            }
            if self.codec_changes.len() >= CODEC_CHANGES_MAX {
                return false;
            }
            self.codec_changes.push_back(now);
        }
        true
    }

    fn epoch_bit(e: u8) -> (usize, u64) {
        (usize::from(e / 64), 1u64 << (e % 64))
    }

    fn epoch_sent(&self, e: u8) -> bool {
        let (i, b) = Self::epoch_bit(e);
        self.epochs.get(i).is_some_and(|w| w & b != 0)
    }

    /// Serve the deadlines and the turn that are due; returns the due
    /// actions and the next instant to call again.
    pub fn poll(&mut self, cx: &mut Ctx<'_>) -> Vec<Action> {
        if !self.ended {
            self.deadlines(cx.raw);
        }
        if !self.ended {
            self.turn(cx);
        }
        if !self.ended {
            let at = self.wake();
            self.out.push(Action::Wake { at });
        }
        core::mem::take(&mut self.out)
    }

    fn deadlines(&mut self, now: u64) {
        if let Some((reason, since)) = self.bye {
            if self.turns.is_none() || now >= since.saturating_add(BYE_WAIT_MS) {
                self.end(End::NoBye(reason));
            }
            return;
        }
        if self.p.role == Role::T && !self.first_in {
            if now >= self.start.saturating_add(FIRST_RECORD_WAIT_MS) {
                self.end(End::NoFirstRecord);
            }
            return;
        }
        if now >= self.last_valid.saturating_add(SILENCE_MS)
            || self.pings.age(now).is_some_and(|e| e > ECHO_MAX_MS)
        {
            self.close(5, now);
            return;
        }
        if let Some(at) = self.rk.started()
            && now >= at.saturating_add(REKEY_FAIL_MS)
        {
            self.close(1, now);
            return;
        }
        if self.p.role == Role::T
            && let Some(e) = self.last_end
            && now >= e.saturating_add(REKEY_MAX_MS)
        {
            self.close(1, now);
        }
    }

    fn wake(&self) -> u64 {
        let mut at = u64::MAX;
        if let Some((_, since)) = self.bye {
            at = at.min(since.saturating_add(BYE_WAIT_MS));
        } else if self.p.role == Role::T && !self.first_in {
            at = at.min(self.start.saturating_add(FIRST_RECORD_WAIT_MS));
        } else {
            at = at.min(self.last_valid.saturating_add(SILENCE_MS));
            if let Some(b) = self.pings.base() {
                at = at.min(b.saturating_add(ECHO_MAX_MS).saturating_add(1));
            }
            if let Some(s) = self.rk.started() {
                at = at.min(s.saturating_add(REKEY_FAIL_MS));
            }
            if self.p.role == Role::T
                && let Some(e) = self.last_end
            {
                at = at.min(e.saturating_add(REKEY_MAX_MS));
            }
        }
        if self.turns.is_some() {
            at = at.min(self.next_turn);
        }
        at
    }

    fn turn(&mut self, cx: &mut Ctx<'_>) {
        let now = cx.raw;
        let Some((s, p)) = self.turns else {
            return;
        };
        if now < self.next_turn {
            return;
        }
        let k = now.saturating_sub(s) / p.max(1);
        self.next_turn = s.saturating_add(k.saturating_add(1).saturating_mul(p));
        if !cx.writable {
            return;
        }
        if let Some((reason, _)) = self.bye {
            match self.bye_record(reason) {
                Ok(rec) => {
                    self.out.push(Action::Send(Box::new(rec)));
                    self.end(End::ByeSent(reason));
                }
                Err(_) => self.end(End::Failed),
            }
            return;
        }
        match self.record(cx) {
            Ok(rec) => self.out.push(Action::Send(Box::new(rec))),
            Err(Error::Full) => self.close(5, now),
            Err(_) => self.end(End::Failed),
        }
    }

    fn bye_record(&mut self, reason: u8) -> Result<[u8; RECORD_LEN], Error> {
        let mut w = RecordWriter::new(self.p.role.dir());
        if reason == 8 {
            w.push(&Frame::Forget)?;
        }
        w.push(&Frame::Bye(reason))?;
        let pt = w.finish()?;
        self.tx.seal(&pt)
    }

    /// R: start a rekey when it is due.
    fn maybe_start_rekey(&mut self, cx: &mut Ctx<'_>) -> Result<(), Error> {
        let due = self.p.role == Role::R
            && matches!(self.rk, Rk::Idle)
            && self.last_end.is_some_and(|e| {
                cx.raw >= e.saturating_add(REKEY_AFTER_MS).saturating_add(self.phase)
            });
        if !due {
            return Ok(());
        }
        let own = cx.indices.fresh(self.p.own_index);
        if own == 0 || own == self.p.own_index {
            // A wrong index from the application: no rekey (T closes at
            // 210 s).
            return Err(Error::Exhausted);
        }
        let (msg, init) = RekeyInitiator::start(self.number, self.psk.expose(), own, cx.rng)?;
        self.number = self.number.saturating_add(1);
        self.rk = Rk::RSend {
            init: Box::new(init),
            msg,
            next: 0,
            at: cx.raw,
            own,
        };
        Ok(())
    }

    /// The piece of the rekey for this record, if one is due.
    fn push_piece(&mut self, w: &mut RecordWriter) -> Result<(), Error> {
        let phase = match self.p.role {
            Role::R => 1,
            Role::T => 2,
        };
        let (data, k): (&[u8], u8) = match &self.rk {
            Rk::RSend { msg, next, .. } => (piece_of(msg, *next), *next),
            Rk::TSend { msg, next, .. } => (piece_of(msg, *next), *next),
            _ => return Ok(()),
        };
        w.push(&Frame::RekeyPart {
            phase,
            piece: k,
            pieces: REKEY_PIECES,
            data,
        })?;
        match &mut self.rk {
            Rk::RSend { next, .. } | Rk::TSend { next, .. } => *next = next.saturating_add(1),
            _ => {}
        }
        Ok(())
    }

    /// After a record with the last piece of this side.
    fn after_pieces(&mut self) {
        match core::mem::replace(&mut self.rk, Rk::Idle) {
            Rk::RSend {
                init,
                next,
                at,
                own,
                ..
            } if next == REKEY_PIECES => {
                self.rk = Rk::RWait {
                    init,
                    buf: Box::new([0u8; REKEY_T_LEN]),
                    next: 0,
                    at,
                    own,
                };
            }
            Rk::TSend {
                next,
                at,
                keys,
                own,
                peer,
                ..
            } if next == REKEY_PIECES => {
                // From the next record T sends with the new key, and tries
                // the new key of R on every record of R.
                self.tx = Channel::new(keys.ctl_t2r());
                self.rx_new = Some(Channel::new(keys.ctl_r2t()));
                self.rk = Rk::TSwitched {
                    at,
                    keys,
                    own,
                    peer,
                };
            }
            other => self.rk = other,
        }
    }

    /// The next record of this side, at its turn.
    fn record(&mut self, cx: &mut Ctx<'_>) -> Result<[u8; RECORD_LEN], Error> {
        let now = cx.raw;
        self.maybe_start_rekey(cx)?;
        let dir = self.p.role.dir();
        let mut w = RecordWriter::new(dir);
        if let Some(c) = self.ctl_r.as_mut() {
            c.begin_record();
        }
        for &t in ctl::order(dir) {
            match t {
                ty::CONTROL_ACK | ty::CONTROL_RELEASE | ty::CONTROL_REQUEST
                    if self.ctl_r.is_some() =>
                {
                    if let Some(c) = self.ctl_r.as_mut() {
                        match t {
                            ty::CONTROL_ACK => c.put_ack(&mut w)?,
                            ty::CONTROL_RELEASE => c.put_release(&mut w)?,
                            _ => c.put_request(&mut w, now)?,
                        }
                    }
                }
                ty::PING => {
                    // 31 unanswered: the echo has stopped (BYE 5).
                    let v = self.pings.ping(now, cx.rng).map_err(|e| match e {
                        Error::State => Error::Full,
                        other => other,
                    })?;
                    w.push(&Frame::Ping(v))?;
                }
                ty::PONG => {
                    if let Some(v) = self.pong.take() {
                        w.push(&Frame::Pong(v))?;
                    }
                }
                ty::REKEY_PART => self.push_piece(&mut w)?,
                ty::ENTRY_KEY_ACK => {
                    if let Some(h) = self.entry.ack_due
                        && fits(&w, &Frame::EntryKeyAck(h))
                    {
                        w.push(&Frame::EntryKeyAck(h))?;
                        self.entry.ack_due = None;
                        self.entry.ack_sent = true;
                    }
                }
                ty::ENTRY_KEY => self.push_entry_key(&mut w)?,
                _ => self.push_queued(&mut w, t, now)?,
            }
        }
        if let Some(c) = self.ctl_r.as_mut() {
            c.put_commands(&mut w)?;
        }
        let pt = w.finish()?;
        let rec = self.tx.seal(&pt)?;
        self.after_pieces();
        Ok(rec)
    }

    fn push_entry_key(&mut self, w: &mut RecordWriter) -> Result<(), Error> {
        let Some(k) = self.entry.key_out.as_ref() else {
            return Ok(());
        };
        let f = Frame::EntryKey(KeyBytes(k.expose()));
        if !fits(w, &f) {
            return Ok(());
        }
        w.push(&f)?;
        let full = sha256(&[k.expose()])?;
        let (h, _) = full.split_first_chunk::<8>().ok_or(Error::State)?;
        self.entry.sent_hash = Some(*h);
        self.entry.key_out = None;
        Ok(())
    }

    /// The first queued frame of type `t`, if it fits and may leave. On T a
    /// CONFIG leaves only with a token of its bucket (19.4), so that
    /// an honest T never reaches the limit of R; it waits otherwise, even
    /// for a change of geometry.
    fn push_queued(&mut self, writer: &mut RecordWriter, kind: u8, now: u64) -> Result<(), Error> {
        if self.p.role == Role::T && !self.view_open && before_consent_forbidden(kind) {
            return Ok(());
        }
        let config = self.p.role == Role::T && kind == ty::CONFIG;
        if config && !self.configs.has(now) {
            return Ok(());
        }
        let Some(queue) = self.queues.get_mut(&kind) else {
            return Ok(());
        };
        let Some(head) = queue.front() else {
            return Ok(());
        };
        if !fits(writer, &head.frame()) {
            return Ok(());
        }
        writer.push(&head.frame())?;
        if config {
            self.configs.take();
        }
        if let Some(head) = queue.pop_front() {
            self.queued = self.queued.saturating_sub(1);
            match head {
                Owned::ViewState(1) => self.view_open = true,
                Owned::AudioParams(a) => {
                    let (word_at, bit) = Self::epoch_bit(a.epoch);
                    if let Some(word) = self.epochs.get_mut(word_at) {
                        *word |= bit;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }
}
