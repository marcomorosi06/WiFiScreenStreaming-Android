// The media on T, sans-IO (part 4 of the specification, sections
// 23 to 26, unicast): one machine for all the viewers, because they share
// one encoder, one Opus encoder and one socket. The caller adds a viewer
// when its media is admitted (outcome 0, or VIEW_STATE 1 with outcome 4)
// and removes it when its session ends; it feeds the machine with
// the datagrams that arrived on UDP 14115 (with a key of the local address,
// the IP and the port they came from, 23.1), the frames of the encoder,
// the audio frames, the configuration and the rate in force, the
// AUDIO_ACK, VIDEO_WANTED and round trip of each session, the estimates of
// the rate control and the instants of the raw clock (ms). It returns the
// datagrams for each viewer, the frames for the sessions (CONFIG,
// AUDIO_PARAMS), what the encoder must make at each fixed instant, the
// REPORTs for the rate control, the switch of the audio epoch, and BYE 4
// for an inconsistency after the tag.
//
// - Consent (23.2): media to a viewer only
//   with a valid datagram of its session in the last 2 s; again at the next
//   one, with a keyframe that counts as a recovery of that viewer.
// - Fixed instants (24.3) and the pairing window (24.4): the machine
//   asks the encoder for a frame at every step of the frame rate, every
//   100 ms at least in a session with bit 2, and for a still frame while a
//   pairing window is open.
// - VIDEO (24.1): one frame number for all; fragments of F = D - 58 for
//   each viewer; the frames of a configuration only after its CONFIG went
//   to that viewer (19.4); a frame above the L_max of the narrowest path is
//   not sent, and a keyframe is asked at once.
// - Keyframes (26): one for all, whoever asks; a viewer that asks more
//   than 10 recoveries in 60 s is marked (bit 2 of STATE) and served at
//   most once every 5 s beyond them.
// - Retransmissions (25.3, 25.5): the frames kept 500 ms;
//   at most 1024 NACK entries per viewer; a fragment resent at most twice,
//   never within half a round trip (5 to 100 ms); the budget of a viewer
//   and the common one over the last second, the common one divided among
//   the viewers that ask; PROBE in the same budgets and never with the
//   video above the maximum of the encoder for that viewer; at most 8
//   REPORTs of a viewer read every 100 ms.
// - Audio (19.5): one epoch in use; a new one announced to every
//   viewer with audio, in use when all answered or after 2 s; AUDIO only
//   of an epoch already announced to that viewer; an AUDIO_ACK of an epoch
//   not announced to that session closes with BYE 4.
// - Before the decoder (24.5 and 24.6): a frame of the encoder goes
//   out only as R takes it (wfss_wire::video): the descriptor of CONFIG and
//   the parameter sets in a keyframe, the NAL units allowed, the level
//   that the sizes and fps need (crate::encoder::prepare and level make
//   it so from what the encoder wrote).
// - Keyframes and recoveries (23.2): the spacing of the keyframes, what
//   counts as a recovery; how the budgets are served, the REPORTs beyond 8,
//   the round trip, the estimate (25.5).
// - The group (section 27, crate::group_t for its epochs and keys), when
//   the caller turns the multicast on: a viewer enters at its first valid
//   datagram if its Init said it can, it has the video and, if the group
//   carries it, the audio, and it has not left the group in
//   this session; a new epoch at every entry, exit, revocation and every
//   10 minutes, GROUP to every member; PATH 1 at the GROUP_ACK of the
//   joiner for an epoch in use, PATH 0 after more than 2% of losses for
//   5 s, or 5 s without GROUP_ACK (section 27.8); after PATH 1 the flows of
//   the group go once on the group, with its own origins (section 27.8),
//   and a frame is resent in unicast only to a viewer that had one copy
//   of it, with the fragment size of that copy (F, or the Fg of the group).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The media machine of T.

use alloc::collections::{BTreeMap, VecDeque};
use alloc::vec;
use alloc::vec::Vec;

use wfss_wire::ctl::{AudioParams, Config};
use wfss_wire::media::{
    self, Audio, NACK_TO_END, Recover, Report, ToT, UnicastHeader, VideoHead, flags,
};
use wfss_wire::video;

use alloc::boxed::Box;

use crate::Error;
use crate::consts::{
    AUDIO_SWITCH_MS, FPS_MAX, FRAGMENTS_MAX, GROUP_KEY_MS, GROUP_LOSS_MS, GROUP_LOSS_PERCENT,
    GROUP_VIDEO_OVERHEAD, MEDIA_CONSENT_MS, MIN_FRAME_MS, NACK_ENTRIES_KEPT, RECOVER_SLOW_MS,
    RECOVERS_MAX, RECOVERS_WINDOW_MS, REPORTS_PER_100MS, RETX_EXTRA_BPS, RETX_MIN_BPS, T_HOLD_MS,
    VIDEO_OVERHEAD, VIEWERS_MAX,
};
use crate::datagram::{UnicastRx, UnicastTx};
use crate::group_t::{Group, GroupRecord, To};
use crate::rng::{Rng, below};
use crate::session::MediaKeys;

/// The shortest spacing of two keyframes (section 23.2), ms.
pub const KEY_MIN_MS: u64 = 500;
/// The longest spacing of two keyframes (section 23.2), ms.
pub const KEY_MAX_MS: u64 = 2000;
/// A RECOVER that arrives this long after the keyframe sent to its viewer
/// is a new recovery even if R has not given that keyframe (section 23.2).
pub const RECOVER_NEW_MS: u64 = 1000;
/// The round trip before the first one of the session (section 25.5), ms.
pub const RTT_DEFAULT_MS: u64 = 100;
/// Half a round trip is at least this (section 25.5), ms.
pub const HALF_RTT_MIN_MS: u64 = 5;
/// Half a round trip is at most this (section 25.5), ms.
pub const HALF_RTT_MAX_MS: u64 = 100;
/// A fragment is resent at most this many times to a viewer (25.5).
pub const RESENDS_MAX: u8 = 2;
/// The window of the budgets (section 25.5), ms.
const BUDGET_WINDOW_MS: u64 = 1000;
/// The window of the REPORTs read (section 25.5), ms.
const REPORT_WINDOW_MS: u64 = 100;
/// The retransmissions of all the viewers are paced at the rate of the
/// common budget, at most this much of it at once (section 25.5), ms.
pub const RETX_BURST_MS: u64 = 100;
/// A viewer that joins and has not answered `GROUP_ACK` this long after an
/// epoch it received is in use leaves the group (section 27.8), ms.
pub const GROUP_JOIN_MS: u64 = 5000;

/// A viewer: its position in the machine, 0 to 15.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Slot(pub u8);

impl Slot {
    fn bit(self) -> u16 {
        1u16 << (self.0 & 15)
    }
}

/// What the machine needs of a session when its media is admitted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewerParams {
    /// D of the session, 576 to 1400.
    pub d: u16,
    /// The session has video.
    pub video: bool,
    /// The session has audio.
    pub audio: bool,
    /// The media index of R: T sends to it.
    pub peer_index: u32,
    /// The media index of T in this session: R sends to it.
    pub own_index: u32,
    /// The key of the local address, the IP and the port of the session
    /// (section 23.1), as the caller computes it for every datagram.
    pub from: u64,
    /// The origin of the instants of T in this session (section 21).
    pub origin: u64,
    /// The origin of the positions of the audio samples (section 21).
    pub position_origin: u64,
    /// The maximum bitrate of the encoder for this viewer, bit/s.
    pub max_bps: u64,
    /// The Init of R said that it can join a group (byte 16).
    pub can_join: bool,
}

/// A frame of the encoder.
#[derive(Clone, Copy, Debug)]
pub struct EncodedFrame<'a> {
    /// The configuration in force.
    pub config: u8,
    /// A keyframe (descriptor, parameter sets, access unit).
    pub keyframe: bool,
    /// Droppable (`04`): no later frame uses it.
    pub droppable: bool,
    /// The capture instant on the raw clock of T, us.
    pub capture: u64,
    /// The whole frame, at least 1 byte.
    pub data: &'a [u8],
    /// Viewers that do not get this frame (only for a droppable frame:
    /// a slow viewer).
    pub skip: u16,
}

/// An audio frame of the Opus encoder.
#[derive(Clone, Copy, Debug)]
pub struct EncodedAudio<'a> {
    /// The epoch in use.
    pub epoch: u8,
    /// The position of its first sample, on the counter of T.
    pub position: u64,
    /// The capture instant on the raw clock of T, us.
    pub capture: u64,
    /// The Opus frame: A - 56 bytes of the epoch.
    pub opus: &'a [u8],
}

/// An event of the machine.
#[derive(Clone, Copy)]
pub enum Event<'a> {
    /// A datagram on UDP 14115, with the key of where it came from.
    Datagram {
        /// The key of the local address, the IP and the port.
        from: u64,
        /// The datagram.
        dg: &'a [u8],
    },
    /// A frame of the encoder.
    Frame(&'a EncodedFrame<'a>),
    /// An audio frame.
    Audio(&'a EncodedAudio<'a>),
    /// A new configuration in force: its CONFIG goes to every viewer with
    /// video, and its first frame is a keyframe.
    Config(Config),
    /// The frame rate in force, 1 to 144, and whether a session has bit 2
    /// (a frame at least every 100 ms).
    Rate {
        /// Frames per second.
        fps: u16,
        /// A session with bit 2.
        rhythm: bool,
    },
    /// A pairing window or a question of approval is open (24.4).
    Pairing(bool),
    /// New audio parameters: the epoch to announce (one change at a time).
    Announce(AudioParams),
    /// `AUDIO_ACK` from the session of a viewer.
    AudioAck {
        /// The viewer.
        viewer: Slot,
        /// The epoch.
        epoch: u8,
    },
    /// `VIDEO_WANTED` from the session of a viewer.
    VideoWanted {
        /// The viewer.
        viewer: Slot,
        /// 1 or 0.
        on: bool,
    },
    /// The round trip of the session of a viewer (its last PONG), ms.
    Rtt {
        /// The viewer.
        viewer: Slot,
        /// Round trip, ms.
        ms: u64,
    },
    /// The estimate of the bandwidth towards a viewer (rate control).
    Estimate {
        /// The viewer.
        viewer: Slot,
        /// Bit/s.
        bps: u64,
    },
    /// The rate control probes a viewer with this many bytes of PROBE.
    Probe {
        /// The viewer.
        viewer: Slot,
        /// Bytes.
        bytes: u64,
    },
    /// New media keys of a viewer after a rekey.
    MediaKeys {
        /// The viewer.
        viewer: Slot,
        /// The keys of `session::Action::MediaKeys`.
        keys: &'a MediaKeys,
    },
    /// `GROUP_ACK` from the session of a viewer.
    GroupAck {
        /// The viewer.
        viewer: Slot,
        /// The group.
        group: u32,
        /// The epoch.
        epoch: u32,
    },
    /// The session of a viewer ends by a revocation (permission removed,
    /// BYE 3 or 7, a switch): its group key stops at once (27.7).
    /// The caller removes the viewer after it.
    Revoke(Slot),
}

/// What the machine asks of its caller.
#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// Send this datagram to a viewer, from the local address of its
    /// session.
    Send {
        /// The viewer.
        viewer: Slot,
        /// The datagram.
        dg: Vec<u8>,
    },
    /// Put CONFIG in the session of a viewer.
    Config {
        /// The viewer.
        viewer: Slot,
        /// The configuration.
        config: Config,
    },
    /// Put `AUDIO_PARAMS` in the session of a viewer.
    AudioParams {
        /// The viewer.
        viewer: Slot,
        /// The parameters.
        params: AudioParams,
    },
    /// The Opus encoder moves to this epoch.
    AudioEpoch(AudioParams),
    /// A fixed instant: the encoder makes a frame now.
    Encode {
        /// A keyframe.
        keyframe: bool,
        /// From the last image captured before the pairing window (24.4).
        still: bool,
        /// A frame of the minimum rhythm only: droppable.
        extra: bool,
    },
    /// The frame was above the `L_max` of the narrowest path: not sent; a
    /// keyframe at a lower quality is asked at the next instant.
    TooLarge,
    /// A REPORT of a viewer, for the rate control, with the round trip of
    /// the media it gives (us), if any.
    Report {
        /// The viewer.
        viewer: Slot,
        /// The REPORT.
        report: Report,
        /// The round trip, us.
        rtt_us: Option<u32>,
    },
    /// A viewer is marked, or no longer, with bit 2 of STATE for its
    /// recoveries.
    Marked {
        /// The viewer.
        viewer: Slot,
        /// Marked.
        on: bool,
    },
    /// Close the session of a viewer with BYE 4.
    Bye4(Slot),
    /// Send this datagram to the group (its address, port 14115, TTL 1).
    SendGroup(Vec<u8>),
    /// Put GROUP in the session of a viewer.
    Group {
        /// The viewer.
        viewer: Slot,
        /// The 100 bytes.
        record: GroupRecord,
    },
    /// Put PATH in the session of a viewer: 1 the group, 0 unicast.
    Path {
        /// The viewer.
        viewer: Slot,
        /// 1.
        on: bool,
    },
    /// Call `poll` at this instant.
    Wake {
        /// Instant, ms.
        at: u64,
    },
}

/// Bytes over the last second.
#[derive(Default)]
struct Meter {
    q: VecDeque<(u64, u64)>,
    sum: u64,
}

impl Meter {
    fn prune(&mut self, now: u64) {
        while let Some(&(t, n)) = self.q.front() {
            if now < t.saturating_add(BUDGET_WINDOW_MS) {
                break;
            }
            self.sum = self.sum.saturating_sub(n);
            self.q.pop_front();
        }
    }

    fn sum(&mut self, now: u64) -> u64 {
        self.prune(now);
        self.sum
    }

    fn add(&mut self, now: u64, n: u64) {
        self.prune(now);
        self.q.push_back((now, n));
        self.sum = self.sum.saturating_add(n);
    }

    /// The sum without pruning (for an instant that is not before the last
    /// one added).
    fn sum_at(&self, now: u64) -> u64 {
        self.q
            .iter()
            .filter(|&&(t, _)| now < t.saturating_add(BUDGET_WINDOW_MS))
            .map(|&(_, n)| n)
            .sum()
    }

    fn free_at(&self) -> Option<u64> {
        self.q
            .front()
            .map(|&(t, _)| t.saturating_add(BUDGET_WINDOW_MS))
    }
}

fn has(bits: &[u64; 4], n: u8) -> bool {
    bits.get(usize::from(n / 64))
        .is_some_and(|w| w & (1u64 << (n % 64)) != 0)
}

fn set(bits: &mut [u64; 4], n: u8) {
    if let Some(w) = bits.get_mut(usize::from(n / 64)) {
        *w |= 1u64 << (n % 64);
    }
}

/// Where a viewer is in the group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Membership {
    Out,
    /// GROUP of `epoch` sent; `deadline` once an epoch it has is in use.
    Joining {
        epoch: u32,
        deadline: Option<u64>,
    },
    /// After PATH 1.
    In {
        since: u64,
    },
}

/// A NACK entry kept: the next fragment to look at and the end asked
/// (`u32::MAX` for `FFFF`, up to the end of the frame).
#[derive(Clone, Copy, Debug)]
struct Want {
    frame: u32,
    next: u32,
    end: u32,
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "the states of a viewer are independent flags of the specification"
)]
struct Viewer {
    p: ViewerParams,
    tx: UnicastTx,
    rx: UnicastRx,
    ended: bool,
    last_valid: Option<u64>,
    started: bool,
    video_on: bool,
    configs: [u64; 4],
    told: [u64; 4],
    acked: bool,
    pending: bool,
    counted: bool,
    key_sent: Option<(u32, u64)>,
    recoveries: VecDeque<u64>,
    marked: bool,
    served_at: Option<u64>,
    reports: VecDeque<u64>,
    wants: VecDeque<Want>,
    resent: BTreeMap<(u32, u32), (u8, u64)>,
    video: Meter,
    retx: Meter,
    probe: Meter,
    probe_left: u64,
    estimate: u64,
    rtt: u64,
    member: Membership,
    group_left: bool,
    tag_slot: Option<u8>,
    first_epoch: Option<u32>,
    last_epoch: u32,
    losses: VecDeque<(u64, u64, u64)>,
}

impl Viewer {
    fn is_member(&self) -> bool {
        self.member != Membership::Out
    }

    fn is_in(&self) -> bool {
        matches!(self.member, Membership::In { .. })
    }

    fn f(&self) -> usize {
        usize::from(self.p.d).saturating_sub(VIDEO_OVERHEAD)
    }

    fn instant(&self, now: u64) -> u32 {
        let us = now.wrapping_mul(1000).wrapping_add(self.p.origin);
        u32::try_from(us & u64::from(u32::MAX)).unwrap_or(0)
    }

    fn consent(&self, now: u64) -> bool {
        self.last_valid
            .is_some_and(|t| now.saturating_sub(t) <= MEDIA_CONSENT_MS)
    }

    fn half_rtt(&self) -> u64 {
        (self.rtt / 2).clamp(HALF_RTT_MIN_MS, HALF_RTT_MAX_MS)
    }

    fn recent(&mut self, now: u64) -> usize {
        while self
            .recoveries
            .front()
            .is_some_and(|&t| now >= t.saturating_add(RECOVERS_WINDOW_MS))
        {
            self.recoveries.pop_front();
        }
        self.recoveries.len()
    }

    /// The bytes of retransmission and PROBE this viewer may still have in
    /// the last second.
    fn budget(&mut self, now: u64) -> u64 {
        let rate = (self.estimate / 2).max(RETX_MIN_BPS) / 8;
        let cap = rate.min(self.video.sum(now));
        cap.saturating_sub(self.retx.sum(now))
    }
}

/// A frame kept for the retransmissions.
struct Kept {
    head: VideoHead,
    data: Vec<u8>,
    at: u64,
    to: u16,
    /// On the group: its Fg and the viewers that had the key of its epoch.
    grp: Option<(usize, u16)>,
}

/// The media machine of T.
pub struct MediaTx {
    viewers: Vec<Option<Viewer>>,
    kept: VecDeque<Kept>,
    next_frame: u32,
    config: Option<Config>,
    last_config: Option<u8>,
    /// What the last keyframe sent sets for the checks of 24.5.
    in_force: Option<video::InForce>,
    last_key: Option<u64>,
    key_gap: u64,
    key_now: bool,
    key_asked: Option<u64>,
    fps: u16,
    rhythm: bool,
    tick_from: u64,
    tick_k: u64,
    last_tick: Option<u64>,
    still: bool,
    audio: Option<AudioParams>,
    next_audio: Option<(AudioParams, u64)>,
    encoder: Meter,
    retx_all: Meter,
    tokens: u64,
    tokens_at: u64,
    turn: usize,
    multicast: Option<(u8, Box<dyn Rng>)>,
    group: Option<Group>,
    out: Vec<Action>,
}

impl Default for MediaTx {
    fn default() -> Self {
        Self::new()
    }
}

impl MediaTx {
    /// A machine without viewers.
    #[must_use]
    pub fn new() -> Self {
        let mut viewers = Vec::with_capacity(VIEWERS_MAX);
        viewers.resize_with(VIEWERS_MAX, || None);
        Self {
            viewers,
            kept: VecDeque::new(),
            next_frame: 1,
            config: None,
            last_config: None,
            in_force: None,
            last_key: None,
            key_gap: KEY_MIN_MS,
            key_now: false,
            key_asked: None,
            fps: 0,
            rhythm: false,
            tick_from: 0,
            tick_k: 0,
            last_tick: None,
            still: false,
            audio: None,
            next_audio: None,
            encoder: Meter::default(),
            retx_all: Meter::default(),
            tokens: 0,
            tokens_at: 0,
            turn: 0,
            multicast: None,
            group: None,
            out: Vec::new(),
        }
    }

    fn viewer(&mut self, s: Slot) -> Result<&mut Viewer, Error> {
        self.viewers
            .get_mut(usize::from(s.0))
            .and_then(Option::as_mut)
            .filter(|v| !v.ended)
            .ok_or(Error::State)
    }

    fn slots(&self) -> impl Iterator<Item = Slot> + '_ {
        self.viewers
            .iter()
            .enumerate()
            .filter(|(_, v)| v.as_ref().is_some_and(|v| !v.ended))
            .filter_map(|(i, _)| u8::try_from(i).ok().map(Slot))
    }

    /// Add a viewer whose media is admitted, with the media keys of its
    /// session (`t2r` to send, `r2t` to receive). It gets the CONFIG in
    /// force and the audio epochs that fit its D, and a keyframe when its
    /// first valid datagram arrives.
    ///
    /// # Errors
    ///
    /// `Error::Full` with 16 viewers; `Error::State` for a D out of 576 to
    /// 1400 or an index already in use.
    pub fn add_viewer(
        &mut self,
        p: ViewerParams,
        t2r: &[u8; 32],
        r2t: &[u8; 32],
    ) -> Result<(Slot, Vec<Action>), Error> {
        if !(media::DATAGRAM_MIN..=media::DATAGRAM_MAX).contains(&p.d) {
            return Err(Error::State);
        }
        if self
            .viewers
            .iter()
            .flatten()
            .any(|v| v.p.own_index == p.own_index)
        {
            return Err(Error::State);
        }
        let i = self
            .viewers
            .iter()
            .position(Option::is_none)
            .ok_or(Error::Full)?;
        let slot = Slot(u8::try_from(i).map_err(|_| Error::Full)?);
        let mut v = Viewer {
            p,
            tx: UnicastTx::new(t2r, p.peer_index),
            rx: UnicastRx::new(r2t, p.own_index),
            ended: false,
            last_valid: None,
            started: false,
            video_on: true,
            configs: [0; 4],
            told: [0; 4],
            acked: false,
            pending: p.video,
            counted: false,
            key_sent: None,
            recoveries: VecDeque::new(),
            marked: false,
            served_at: None,
            reports: VecDeque::new(),
            wants: VecDeque::new(),
            resent: BTreeMap::new(),
            video: Meter::default(),
            retx: Meter::default(),
            probe: Meter::default(),
            probe_left: 0,
            estimate: 0,
            rtt: RTT_DEFAULT_MS,
            member: Membership::Out,
            group_left: false,
            tag_slot: None,
            first_epoch: None,
            last_epoch: 0,
            losses: VecDeque::new(),
        };
        if p.video
            && let Some(c) = self.config
        {
            set(&mut v.configs, c.configuration);
            self.out.push(Action::Config {
                viewer: slot,
                config: c,
            });
        }
        if p.audio {
            let epochs = [self.audio, self.next_audio.map(|(a, _)| a)];
            for a in epochs.into_iter().flatten() {
                if a.a <= p.d {
                    set(&mut v.told, a.epoch);
                    self.out.push(Action::AudioParams {
                        viewer: slot,
                        params: a,
                    });
                }
            }
        }
        if let Some(x) = self.viewers.get_mut(i) {
            *x = Some(v);
        }
        Ok((slot, core::mem::take(&mut self.out)))
    }

    /// Remove a viewer (its session ended): a normal exit from the group,
    /// if it was in, whose new epoch goes to the members that stay.
    pub fn remove_viewer(&mut self, now: u64, s: Slot) -> Vec<Action> {
        self.leave(usize::from(s.0), now, false, false);
        if let Some(x) = self.viewers.get_mut(usize::from(s.0)) {
            *x = None;
        }
        self.poll(now)
    }

    /// Turn the multicast on, for the groups of IPv4 (`family` 4) or IPv6
    /// (6), with the generator for their ids, addresses, origins, keys,
    /// slots and the tags of the free slots.
    ///
    /// # Errors
    ///
    /// `Error::State` for another family.
    pub fn enable_group(&mut self, family: u8, rng: Box<dyn Rng>) -> Result<(), Error> {
        if family != 4 && family != 6 {
            return Err(Error::State);
        }
        self.multicast = Some((family, rng));
        Ok(())
    }

    /// The viewer receives the flows of the group from the group (after
    /// PATH 1).
    #[must_use]
    pub fn in_group(&self, s: Slot) -> bool {
        self.viewers
            .get(usize::from(s.0))
            .and_then(Option::as_ref)
            .is_some_and(Viewer::is_in)
    }

    fn mask(&self, f: impl Fn(&Viewer) -> bool) -> u16 {
        self.viewers
            .iter()
            .enumerate()
            .filter(|(_, v)| v.as_ref().is_some_and(|v| !v.ended && f(v)))
            .fold(0u16, |m, (i, _)| m | (1u16 << (i & 15)))
    }

    /// A new epoch for the members (and `extra`), GROUP to each of them.
    fn new_epoch(&mut self, now: u64, extra: Option<usize>) -> Result<(), Error> {
        let Some((_, rng)) = self.multicast.as_mut() else {
            return Err(Error::State);
        };
        let Some(g) = self.group.as_mut() else {
            return Err(Error::State);
        };
        let mut to = Vec::new();
        let mut dg = media::DATAGRAM_MAX;
        for (i, x) in self.viewers.iter().enumerate() {
            let Some(v) = x.as_ref() else {
                continue;
            };
            if v.ended || !(v.is_member() || extra == Some(i)) {
                continue;
            }
            let Some(slot) = v.tag_slot else {
                continue;
            };
            dg = dg.min(v.p.d);
            to.push(To {
                bit: 1u16 << (i & 15),
                slot,
                index: i,
            });
        }
        if to.is_empty() {
            return Ok(());
        }
        let records = g.new_epoch(rng.as_mut(), now, &to, dg)?;
        for (i, record) in records {
            if let Some(Some(v)) = self.viewers.get_mut(i) {
                let epoch = u32::from_be_bytes(
                    record
                        .bytes()
                        .get(4..8)
                        .and_then(|b| b.try_into().ok())
                        .unwrap_or([0; 4]),
                );
                v.first_epoch.get_or_insert(epoch);
                v.last_epoch = epoch;
            }
            let viewer = Slot(u8::try_from(i).unwrap_or(0));
            self.out.push(Action::Group { viewer, record });
        }
        Ok(())
    }

    /// 27.2: the viewer enters, if it may.
    fn enter(&mut self, i: usize, now: u64) {
        let Some((family, _)) = self.multicast.as_ref() else {
            return;
        };
        let family = *family;
        let audio = self
            .group
            .as_ref()
            .map_or(self.audio.is_some(), |g| g.audio);
        let Some(Some(v)) = self.viewers.get(i) else {
            return;
        };
        // The media admitted (the viewer is here), all the
        // flows of the group granted, and the Init said it can join.
        let may = !v.ended
            && v.p.can_join
            && v.p.video
            && v.video_on
            && (!audio || v.p.audio)
            && !v.group_left
            && !v.is_member();
        if !may {
            return;
        }
        let taken = self
            .viewers
            .iter()
            .flatten()
            .filter(|w| w.is_member())
            .filter_map(|w| w.tag_slot)
            .fold(0u16, |m, s| m | (1u16 << (s & 15)));
        let free: Vec<u8> = (0..16u8).filter(|s| taken & (1u16 << s) == 0).collect();
        let Some((_, rng)) = self.multicast.as_mut() else {
            return;
        };
        // A slot drawn at random among the free ones.
        let Ok(k) = below(rng.as_mut(), u64::try_from(free.len()).unwrap_or(1)) else {
            return;
        };
        let Some(&slot) = usize::try_from(k).ok().and_then(|k| free.get(k)) else {
            return;
        };
        if self.group.is_none() {
            match Group::new(rng.as_mut(), family, audio, now) {
                Ok(g) => self.group = Some(g),
                Err(_) => return,
            }
        }
        if let Some(Some(v)) = self.viewers.get_mut(i) {
            v.tag_slot = Some(slot);
        }
        if self.new_epoch(now, Some(i)).is_err() {
            return;
        }
        if let Some(Some(v)) = self.viewers.get_mut(i) {
            v.member = Membership::Joining {
                epoch: v.last_epoch,
                deadline: None,
            };
            v.losses.clear();
        }
    }

    /// A viewer leaves the group: a normal exit (`revoked` false), whose
    /// old key stays valid until the next epoch is in use and at most 2 s,
    /// or a revocation, also of a viewer that has already left and
    /// still has the key in use; `path0` tells it to go back to unicast.
    fn leave(&mut self, i: usize, now: u64, revoked: bool, path0: bool) {
        let bit = 1u16 << (i & 15);
        let Some(Some(v)) = self.viewers.get_mut(i) else {
            return;
        };
        let was = v.is_member();
        if was {
            v.member = Membership::Out;
            v.tag_slot = None;
            v.group_left = true;
            if path0 {
                // The unicast starts again from a keyframe.
                v.pending = true;
                self.out.push(Action::Path {
                    viewer: Slot(u8::try_from(i).unwrap_or(0)),
                    on: false,
                });
            }
        }
        let mut changed = was;
        if let Some(g) = self.group.as_mut() {
            if revoked {
                changed |= g.revoke(bit);
            } else if was {
                g.exit(bit, now);
            }
        }
        if !changed {
            return;
        }
        let others = self.mask(Viewer::is_member);
        if others == 0 {
            // No member: the group ends.
            self.group = None;
            return;
        }
        self.new_epoch_or_end(now);
    }

    /// A new epoch after an exit, a revocation or the age of the key; if it
    /// cannot be made (its random bytes failed), the key in use, which a
    /// viewer that left may hold, carries nothing more: every member goes
    /// back to unicast from a keyframe and the group ends (fail closed,
    /// section 27.7).
    fn new_epoch_or_end(&mut self, now: u64) {
        if self.new_epoch(now, None).is_ok() {
            return;
        }
        for (i, x) in self.viewers.iter_mut().enumerate() {
            let Some(v) = x.as_mut() else {
                continue;
            };
            if !v.is_member() {
                continue;
            }
            v.member = Membership::Out;
            v.tag_slot = None;
            v.group_left = true;
            v.pending = true;
            self.out.push(Action::Path {
                viewer: Slot(u8::try_from(i).unwrap_or(0)),
                on: false,
            });
        }
        self.group = None;
    }

    /// `GROUP_ACK` of a viewer: PATH 1 for one that joins and has an epoch
    /// in use.
    fn on_group_ack(&mut self, now: u64, s: Slot, group: u32, epoch: u32) -> Result<(), Error> {
        let bit = s.bit();
        let cur = self
            .group
            .as_ref()
            .and_then(|g| g.cur.as_ref())
            .map(|c| c.number);
        let id = self.group.as_ref().map(|g| g.id);
        let v = self.viewer(s)?;
        if !v.is_member() {
            // A late answer of a viewer that has left.
            return Ok(());
        }
        let known = id == Some(group)
            && v.first_epoch
                .is_some_and(|f| (f..=v.last_epoch).contains(&epoch));
        if !known {
            v.ended = true;
            self.out.push(Action::Bye4(s));
            return Ok(());
        }
        if let Membership::Joining { epoch: jep, .. } = v.member
            && epoch >= jep
            && cur.is_some_and(|c| c >= epoch)
        {
            v.member = Membership::In { since: now };
            // A keyframe from the group for it (not a recovery).
            v.pending = true;
            self.out.push(Action::Path {
                viewer: s,
                on: true,
            });
        }
        if let Some(g) = self.group.as_mut() {
            g.ack(bit, epoch);
        }
        Ok(())
    }

    /// The group in the poll: the switch, the joiners that do not answer,
    /// the 10 minutes.
    fn group_poll(&mut self, now: u64) {
        let inside = self.mask(Viewer::is_in);
        let Some(g) = self.group.as_mut() else {
            return;
        };
        if let Some(e) = g.switch(now, inside) {
            for v in self.viewers.iter_mut().flatten() {
                if let Membership::Joining {
                    epoch,
                    deadline: d @ None,
                } = &mut v.member
                    && *epoch <= e
                {
                    *d = Some(now.saturating_add(GROUP_JOIN_MS));
                }
            }
        }
        let late: Vec<usize> = self
            .viewers
            .iter()
            .enumerate()
            .filter(|(_, v)| {
                v.as_ref().is_some_and(|v| {
                    matches!(v.member, Membership::Joining { deadline: Some(d), .. } if now >= d)
                })
            })
            .map(|(i, _)| i)
            .collect();
        for i in late {
            self.leave(i, now, false, true);
        }
        let rotate = self
            .group
            .as_ref()
            .is_some_and(|g| now >= g.created.saturating_add(GROUP_KEY_MS));
        if rotate {
            self.new_epoch_or_end(now);
        }
    }

    /// The viewer has the consent of the media now.
    #[must_use]
    pub fn live(&self, s: Slot, now: u64) -> bool {
        self.viewers
            .get(usize::from(s.0))
            .and_then(Option::as_ref)
            .is_some_and(|v| !v.ended && v.consent(now))
    }

    /// The viewer is marked for its recoveries.
    #[must_use]
    pub fn marked(&self, s: Slot) -> bool {
        self.viewers
            .get(usize::from(s.0))
            .and_then(Option::as_ref)
            .is_some_and(|v| v.marked)
    }

    /// The NACK entries kept for a viewer.
    #[must_use]
    pub fn wants(&self, s: Slot) -> usize {
        self.viewers
            .get(usize::from(s.0))
            .and_then(Option::as_ref)
            .map_or(0, |v| v.wants.len())
    }

    /// The audio parameters in use.
    #[must_use]
    pub fn audio(&self) -> Option<AudioParams> {
        self.audio
    }

    /// Handle an event, then everything that is due.
    ///
    /// # Errors
    ///
    /// `Error::State` for an event that the caller should not give (a
    /// frame of another configuration, a P-frame first in a configuration,
    /// a non-droppable frame with viewers to skip, an audio frame of
    /// another epoch or size, an announce during a change or that does
    /// not fit a viewer, an unknown viewer); nothing changes then.
    pub fn handle(&mut self, now: u64, ev: &Event<'_>) -> Result<Vec<Action>, Error> {
        // What is due on the group comes first: a frame never goes under
        // an epoch whose time is over.
        self.group_poll(now);
        match *ev {
            Event::Datagram { from, dg } => self.on_datagram(now, from, dg),
            Event::Frame(f) => self.on_frame(now, f)?,
            Event::Audio(a) => self.on_audio(now, a)?,
            Event::Config(c) => {
                self.config = Some(c);
                let slots: Vec<Slot> = self.slots().collect();
                for s in slots {
                    if let Ok(v) = self.viewer(s)
                        && v.p.video
                    {
                        set(&mut v.configs, c.configuration);
                        self.out.push(Action::Config {
                            viewer: s,
                            config: c,
                        });
                    }
                }
            }
            Event::Rate { fps, rhythm } => {
                if fps == 0 || fps > FPS_MAX {
                    return Err(Error::State);
                }
                self.fps = fps;
                self.rhythm = rhythm;
                // The new steps start now, or at the next one if a frame
                // was asked at this instant already.
                self.tick_from = now;
                self.tick_k = u64::from(self.last_tick == Some(now));
            }
            Event::Pairing(on) => self.still = on,
            Event::Announce(a) => self.announce(now, a)?,
            Event::AudioAck { viewer, epoch } => {
                let next = self.next_audio.map(|(a, _)| a.epoch);
                let v = self.viewer(viewer)?;
                if has(&v.told, epoch) {
                    if next == Some(epoch) {
                        v.acked = true;
                    }
                } else {
                    v.ended = true;
                    self.out.push(Action::Bye4(viewer));
                }
            }
            Event::VideoWanted { viewer, on } => {
                let v = self.viewer(viewer)?;
                let again = on && !v.video_on;
                v.video_on = on;
                if again {
                    Self::recovery(v, now);
                }
            }
            Event::Rtt { viewer, ms } => self.viewer(viewer)?.rtt = ms,
            Event::Estimate { viewer, bps } => self.viewer(viewer)?.estimate = bps,
            Event::Probe { viewer, bytes } => {
                let v = self.viewer(viewer)?;
                // At most one second of the maximum of the encoder waits.
                v.probe_left = v.probe_left.saturating_add(bytes).min(v.p.max_bps / 8);
            }
            Event::MediaKeys { viewer, keys } => {
                let clash = self.viewers.iter().enumerate().any(|(i, v)| {
                    usize::from(viewer.0) != i
                        && v.as_ref().is_some_and(|v| v.p.own_index == keys.rx_index)
                });
                if clash {
                    return Err(Error::State);
                }
                let v = self.viewer(viewer)?;
                v.tx = UnicastTx::new(keys.tx_key.expose(), keys.tx_index);
                v.rx = UnicastRx::new(keys.rx_key.expose(), keys.rx_index);
                v.p.peer_index = keys.tx_index;
                v.p.own_index = keys.rx_index;
            }
            Event::GroupAck {
                viewer,
                group,
                epoch,
            } => self.on_group_ack(now, viewer, group, epoch)?,
            Event::Revoke(viewer) => {
                self.viewer(viewer)?;
                self.leave(usize::from(viewer.0), now, true, false);
            }
        }
        Ok(self.poll(now))
    }

    fn announce(&mut self, now: u64, a: AudioParams) -> Result<(), Error> {
        if self.next_audio.is_some() || self.audio.is_some_and(|c| c.epoch == a.epoch) {
            return Err(Error::State);
        }
        // The parameters fit every viewer with audio.
        if self
            .viewers
            .iter()
            .flatten()
            .any(|v| !v.ended && v.p.audio && a.a > v.p.d)
        {
            return Err(Error::State);
        }
        let slots: Vec<Slot> = self.slots().collect();
        for s in slots {
            if let Ok(v) = self.viewer(s)
                && v.p.audio
            {
                set(&mut v.told, a.epoch);
                v.acked = false;
                self.out.push(Action::AudioParams {
                    viewer: s,
                    params: a,
                });
            }
        }
        if self.audio.is_none() {
            self.audio = Some(a);
            self.out.push(Action::AudioEpoch(a));
        } else {
            self.next_audio = Some((a, now));
        }
        Ok(())
    }

    /// A recovery of a viewer: it counts if the viewer was not
    /// already waiting for a keyframe.
    fn recovery(v: &mut Viewer, now: u64) {
        if v.pending || !v.p.video {
            return;
        }
        v.recent(now);
        v.recoveries.push_back(now);
        v.pending = true;
        v.counted = true;
    }

    fn on_datagram(&mut self, now: u64, from: u64, dg: &[u8]) {
        if dg.len() != media::TO_T_LEN {
            return;
        }
        let Ok(h) = UnicastHeader::parse(dg) else {
            return;
        };
        let Some(i) = self.viewers.iter().position(|v| {
            v.as_ref()
                .is_some_and(|v| !v.ended && v.p.own_index == h.index && v.p.from == from)
        }) else {
            return;
        };
        let Some(Some(v)) = self.viewers.get_mut(i) else {
            return;
        };
        let slot = Slot(u8::try_from(i).unwrap_or(0));
        let mut pt = [0u8; media::TO_T_PLAIN];
        if v.rx.open(dg, &mut pt).is_err() {
            return;
        }
        let Ok((_, body)) = media::parse_to_t(&pt) else {
            v.ended = true;
            self.out.push(Action::Bye4(slot));
            return;
        };
        // 23.2: a valid datagram, the consent for 2 s.
        if !v.consent(now) {
            if v.started {
                // Media again after 2 s without: a recovery.
                Self::recovery(v, now);
            }
            v.started = true;
        }
        v.last_valid = Some(now);
        let enter = !v.is_member() && !v.group_left;
        if let ToT::Report(r) = &body {
            self.group_losses(i, now, r);
        }
        let Some(Some(v)) = self.viewers.get_mut(i) else {
            return;
        };
        match body {
            ToT::Punch => {}
            ToT::Report(report) => {
                while v
                    .reports
                    .front()
                    .is_some_and(|&t| now >= t.saturating_add(REPORT_WINDOW_MS))
                {
                    v.reports.pop_front();
                }
                if v.reports.len() < REPORTS_PER_100MS {
                    v.reports.push_back(now);
                    let back = v
                        .instant(now)
                        .wrapping_sub(report.echo)
                        .wrapping_sub(u32::from(report.held).wrapping_mul(100));
                    let rtt_us = (back < 10_000_000).then_some(back);
                    self.out.push(Action::Report {
                        viewer: slot,
                        report,
                        rtt_us,
                    });
                }
            }
            ToT::Nack(n) => {
                for e in n.entries() {
                    if v.wants.len() >= NACK_ENTRIES_KEPT {
                        break;
                    }
                    let first = u32::from(e.first);
                    let end = if e.count == NACK_TO_END {
                        u32::MAX
                    } else {
                        first.saturating_add(u32::from(e.count))
                    };
                    v.wants.push_back(Want {
                        frame: e.frame,
                        next: first,
                        end,
                    });
                }
            }
            ToT::Recover(c) => Self::on_recover(v, now, c),
        }
        if enter {
            self.enter(i, now);
        }
    }

    /// 27.1: a member with more than 2% of losses for 5 s goes back to
    /// unicast (PATH 0) and does not come back in this session.
    fn group_losses(&mut self, i: usize, now: u64, r: &Report) {
        let Some(Some(v)) = self.viewers.get_mut(i) else {
            return;
        };
        let Membership::In { since } = v.member else {
            return;
        };
        v.losses
            .push_back((now, u64::from(r.received), u64::from(r.lost)));
        while v
            .losses
            .front()
            .is_some_and(|&(t, _, _)| now >= t.saturating_add(GROUP_LOSS_MS))
        {
            v.losses.pop_front();
        }
        let (got, lost) = v
            .losses
            .iter()
            .fold((0u64, 0u64), |(a, b), &(_, x, y)| (a + x, b + y));
        let bad = now >= since.saturating_add(GROUP_LOSS_MS)
            && lost.saturating_mul(100) > u64::from(GROUP_LOSS_PERCENT).saturating_mul(got + lost);
        if bad {
            self.leave(i, now, false, true);
        }
    }

    fn on_recover(v: &mut Viewer, now: u64, c: Recover) {
        // Section 23.2: the RECOVERs repeated while the keyframe sent to it
        // travels are the same recovery.
        let fresh = v
            .key_sent
            .is_none_or(|(n, t)| c.last_good >= n || now >= t.saturating_add(RECOVER_NEW_MS));
        if fresh {
            Self::recovery(v, now);
        }
    }

    fn on_frame(&mut self, now: u64, f: &EncodedFrame<'_>) -> Result<(), Error> {
        let c = self.config.ok_or(Error::State)?;
        let len = u32::try_from(f.data.len()).map_err(|_| Error::State)?;
        if f.config != c.configuration
            || len == 0
            || (f.keyframe && f.droppable)
            || (!f.droppable && f.skip != 0)
            || (self.last_config != Some(f.config) && !f.keyframe)
        {
            return Err(Error::State);
        }
        let force = self.before_decoder(c, f)?;
        let fl = if f.keyframe {
            flags::KEYFRAME
        } else if f.droppable {
            flags::DROPPABLE
        } else {
            0
        };
        // The members after PATH 1 have the video from the group; it goes
        // on the group as soon as there are members, so that one that joins
        // can read it (27.2).
        let inside = self.mask(Viewer::is_in);
        let members = self.mask(Viewer::is_member);
        let group_fg = self
            .group
            .as_ref()
            .filter(|g| g.live(now) && members != 0)
            .and_then(|g| g.cur.as_ref())
            .map(|c| usize::from(c.dg).saturating_sub(GROUP_VIDEO_OVERHEAD));
        let targets: Vec<Slot> = self
            .slots()
            .filter(|s| f.skip & s.bit() == 0 && inside & s.bit() == 0)
            .collect::<Vec<_>>()
            .into_iter()
            .filter(|&s| {
                self.viewers
                    .get(usize::from(s.0))
                    .and_then(Option::as_ref)
                    .is_some_and(|v| {
                        v.p.video && v.video_on && v.consent(now) && has(&v.configs, f.config)
                    })
            })
            .collect();
        // 24.1: L within the L_max of the narrowest path.
        let too_large =
            self.viewers.iter().flatten().any(|v| {
                !v.ended && v.p.video && f.data.len() > v.f().saturating_mul(FRAGMENTS_MAX)
            }) || group_fg.is_some_and(|fg| f.data.len() > fg.saturating_mul(FRAGMENTS_MAX));
        if too_large {
            self.key_now = true;
            self.key_asked = None;
            self.out.push(Action::TooLarge);
            return Ok(());
        }
        self.last_config = Some(f.config);
        if force.is_some() {
            self.in_force = force;
        }
        let number = self.next_frame;
        self.next_frame = self.next_frame.wrapping_add(1);
        if f.keyframe {
            self.keyframe_made(now);
        }
        self.encoder.add(now, u64::from(len));
        let head = VideoHead {
            config: f.config,
            flags: fl,
            frame: number,
            fragment: 0,
            len,
            capture: f.capture,
        };
        let mut to = 0u16;
        for s in targets {
            to |= s.bit();
            let Some(Some(v)) = self.viewers.get_mut(usize::from(s.0)) else {
                continue;
            };
            let frag = v.f();
            let count = f.data.len().div_ceil(frag);
            for k in 0..count {
                if let Some(dg) = Self::video_dg(v, now, &head, f.data, k, false, frag) {
                    v.video.add(now, u64::from(v.p.d));
                    self.out.push(Action::Send { viewer: s, dg });
                }
            }
            if f.keyframe {
                v.key_sent = Some((number, now));
                if v.pending && v.counted {
                    v.served_at = Some(now);
                }
                v.pending = false;
                v.counted = false;
            }
        }
        let grp = group_fg.and_then(|fg| self.frame_on_group(now, &head, f.data, fg, inside));
        self.kept.push_back(Kept {
            head,
            data: f.data.to_vec(),
            at: now,
            to,
            grp,
        });
        Ok(())
    }

    /// 24.5, section 24.6: T never sends what R closes on. A keyframe
    /// carries the descriptor of CONFIG and passes the checks of the
    /// parameter sets; any other frame those of its NAL units, after the
    /// last keyframe sent.
    fn before_decoder(
        &self,
        c: Config,
        f: &EncodedFrame<'_>,
    ) -> Result<Option<video::InForce>, Error> {
        let e = video::Expect {
            codec: c.codec,
            width: c.width,
            height: c.height,
            fps: c.fps,
        };
        if f.keyframe {
            let [w0, w1] = c.width.to_be_bytes();
            let [h0, h1] = c.height.to_be_bytes();
            let (head, au) = f.data.split_at_checked(6).ok_or(Error::State)?;
            if head != [c.codec, c.rotation, w0, w1, h0, h1] {
                return Err(Error::State);
            }
            return video::check_keyframe(&e, au)
                .map(Some)
                .map_err(|_| Error::State);
        }
        let x = self.in_force.ok_or(Error::State)?;
        video::check_frame(&e, &x, f.droppable, f.data).map_err(|_| Error::State)?;
        Ok(None)
    }

    /// A frame on the group for the members, counted as their video; a
    /// keyframe serves those that waited for one. Its Fg and the viewers
    /// that have the key of its epoch, if it went.
    fn frame_on_group(
        &mut self,
        now: u64,
        head: &VideoHead,
        data: &[u8],
        fg: usize,
        inside: u16,
    ) -> Option<(usize, u16)> {
        let sent = self.group_video(now, head, data, fg);
        let (dg, given) = self
            .group
            .as_ref()
            .and_then(|g| g.cur.as_ref())
            .map_or((0, 0), |c| (u64::from(c.dg), c.given));
        for (i, x) in self.viewers.iter_mut().enumerate() {
            let Some(v) = x.as_mut().filter(|_| inside & (1u16 << (i & 15)) != 0) else {
                continue;
            };
            v.video.add(now, dg.saturating_mul(sent));
            if head.flags & flags::KEYFRAME != 0 && sent > 0 {
                v.key_sent = Some((head.frame, now));
                if v.pending && v.counted {
                    v.served_at = Some(now);
                }
                v.pending = false;
                v.counted = false;
            }
        }
        (sent > 0).then_some((fg, given))
    }

    /// The sending instant of the group: the clock in us plus the origin of
    /// the group (section 27.8), low 32 bits.
    fn group_instant(g: &Group, now: u64) -> u32 {
        let us = now.wrapping_mul(1000).wrapping_add(g.origin);
        u32::try_from(us & u64::from(u32::MAX)).unwrap_or(0)
    }

    /// A frame on the group, with fragments of `fg`: the datagrams sent.
    fn group_video(&mut self, now: u64, head: &VideoHead, data: &[u8], fg: usize) -> u64 {
        let (Some(g), Some((_, rng))) = (self.group.as_mut(), self.multicast.as_mut()) else {
            return 0;
        };
        let Some(dg) = g.cur.as_ref().map(|c| usize::from(c.dg)) else {
            return 0;
        };
        let plain =
            dg.saturating_sub(media::GROUP_HEADER_LEN + media::TAG_LEN + media::SLOT_TAGS_LEN);
        let mut sent = 0;
        for k in 0..data.len().div_ceil(fg.max(1)) {
            let from = k.saturating_mul(fg);
            let Some(chunk) = data.get(from..from.saturating_add(fg).min(data.len())) else {
                break;
            };
            let Ok(fragment) = u16::try_from(k) else {
                break;
            };
            let h = VideoHead {
                fragment,
                capture: head.capture.wrapping_add(g.origin),
                ..*head
            };
            let mut pt = vec![0u8; plain];
            if media::encode_video(Self::group_instant(g, now), &h, chunk, fg, &mut pt).is_err() {
                break;
            }
            let Some(out) = g.seal(&pt, rng.as_mut()) else {
                break;
            };
            self.out.push(Action::SendGroup(out));
            sent += 1;
        }
        sent
    }

    /// Section 23.2: the spacing of the keyframes doubles up to 2 s while
    /// they come within 2 s of each other, and is 500 ms again after.
    fn keyframe_made(&mut self, now: u64) {
        self.key_gap = match self.last_key {
            Some(t) if now.saturating_sub(t) <= KEY_MAX_MS => {
                self.key_gap.saturating_mul(2).min(KEY_MAX_MS)
            }
            _ => KEY_MIN_MS,
        };
        self.last_key = Some(now);
        self.key_now = false;
        self.key_asked = None;
    }

    /// A unicast datagram of a fragment of `frag` bytes (F, or the Fg of the
    /// group for the retransmission of one of its frames).
    fn video_dg(
        v: &mut Viewer,
        now: u64,
        head: &VideoHead,
        data: &[u8],
        k: usize,
        again: bool,
        frag: usize,
    ) -> Option<Vec<u8>> {
        let from = k.checked_mul(frag)?;
        let chunk = data.get(from..from.saturating_add(frag).min(data.len()))?;
        let h = VideoHead {
            fragment: u16::try_from(k).ok()?,
            flags: if again {
                head.flags | flags::RETRANSMISSION
            } else {
                head.flags
            },
            capture: head.capture.wrapping_add(v.p.origin),
            ..*head
        };
        let d = usize::from(v.p.d);
        let mut pt = vec![0u8; d.checked_sub(media::UNICAST_HEADER_LEN + media::TAG_LEN)?];
        media::encode_video(v.instant(now), &h, chunk, frag, &mut pt).ok()?;
        let mut dg = vec![0u8; d];
        v.tx.seal(&pt, &mut dg).ok()?;
        Some(dg)
    }

    fn on_audio(&mut self, now: u64, a: &EncodedAudio<'_>) -> Result<(), Error> {
        let cur = self.audio.ok_or(Error::State)?;
        if a.epoch != cur.epoch
            || a.opus
                .len()
                .saturating_add(media::UNICAST_HEADER_LEN + media::TAG_LEN)
                + media::COMMON_LEN
                + media::AUDIO_BODY_LEN
                != usize::from(cur.a)
        {
            return Err(Error::State);
        }
        let size = usize::from(cur.a);
        let members = self.mask(Viewer::is_member);
        let group_audio = self.group.as_ref().is_some_and(|g| g.audio);
        if group_audio && members != 0 {
            self.group_audio(now, a, cur);
        }
        let slots: Vec<Slot> = self.slots().collect();
        for s in slots {
            let Some(Some(v)) = self.viewers.get_mut(usize::from(s.0)) else {
                continue;
            };
            if !v.p.audio || !v.consent(now) || !has(&v.told, a.epoch) {
                continue;
            }
            if group_audio && v.is_in() {
                // It has the audio from the group.
                continue;
            }
            let body = Audio {
                epoch: a.epoch,
                position: a.position.wrapping_add(v.p.position_origin),
                capture: a.capture.wrapping_add(v.p.origin),
                opus: a.opus,
            };
            let mut pt = vec![0u8; size - media::UNICAST_HEADER_LEN - media::TAG_LEN];
            if media::encode_audio(v.instant(now), &body, &mut pt).is_err() {
                continue;
            }
            let mut dg = vec![0u8; size];
            if v.tx.seal(&pt, &mut dg).is_ok() {
                self.out.push(Action::Send { viewer: s, dg });
            }
        }
        Ok(())
    }

    /// An audio frame on the group, of Ag bytes, with the origins of the
    /// group.
    fn group_audio(&mut self, now: u64, a: &EncodedAudio<'_>, cur: AudioParams) {
        let (Some(g), Some((_, rng))) = (self.group.as_mut(), self.multicast.as_mut()) else {
            return;
        };
        let Some(dg) = g.cur.as_ref().filter(|_| g.live(now)).map(|c| c.dg) else {
            return;
        };
        // Ag within the smallest D of the members (27.6).
        if cur.a_group > dg {
            return;
        }
        let body = Audio {
            epoch: a.epoch,
            position: a.position.wrapping_add(g.position_origin),
            capture: a.capture.wrapping_add(g.origin),
            opus: a.opus,
        };
        let plain = usize::from(cur.a_group)
            .saturating_sub(media::GROUP_HEADER_LEN + media::TAG_LEN + media::SLOT_TAGS_LEN);
        let mut pt = vec![0u8; plain];
        if media::encode_audio(Self::group_instant(g, now), &body, &mut pt).is_err() {
            return;
        }
        if let Some(out) = g.seal(&pt, rng.as_mut()) {
            self.out.push(Action::SendGroup(out));
        }
    }

    /// Serve what is due; returns the actions and, last, the next instant.
    pub fn poll(&mut self, now: u64) -> Vec<Action> {
        self.expire(now);
        self.switch_audio(now);
        self.marks(now);
        self.group_poll(now);
        self.tick(now);
        self.serve(now);
        let at = self.wake(now);
        self.out.push(Action::Wake { at });
        core::mem::take(&mut self.out)
    }

    fn expire(&mut self, now: u64) {
        while self
            .kept
            .front()
            .is_some_and(|k| now >= k.at.saturating_add(T_HOLD_MS))
        {
            self.kept.pop_front();
        }
        let oldest = self.kept.front().map(|k| k.head.frame);
        for v in self.viewers.iter_mut().flatten() {
            match oldest {
                Some(o) => v.resent.retain(|&(n, _), _| n >= o),
                None => v.resent.clear(),
            }
        }
    }

    fn switch_audio(&mut self, now: u64) {
        let Some((a, at)) = self.next_audio else {
            return;
        };
        let all = self
            .viewers
            .iter()
            .flatten()
            .filter(|v| !v.ended && v.p.audio && has(&v.told, a.epoch))
            .all(|v| v.acked);
        if all || now >= at.saturating_add(AUDIO_SWITCH_MS) {
            self.audio = Some(a);
            self.next_audio = None;
            self.out.push(Action::AudioEpoch(a));
        }
    }

    fn marks(&mut self, now: u64) {
        for (i, x) in self.viewers.iter_mut().enumerate() {
            let Some(v) = x.as_mut() else {
                continue;
            };
            let on = v.recent(now) > RECOVERS_MAX;
            if on != v.marked {
                v.marked = on;
                self.out.push(Action::Marked {
                    viewer: Slot(u8::try_from(i).unwrap_or(0)),
                    on,
                });
            }
        }
    }

    /// A keyframe is due: a viewer with the consent waits for one, the
    /// spacing has passed, and a marked viewer is served at most every 5 s.
    fn key_due(&mut self, now: u64) -> bool {
        if self
            .key_asked
            .is_some_and(|t| now < t.saturating_add(KEY_MIN_MS))
        {
            return false;
        }
        if self.key_now {
            return true;
        }
        if self
            .last_key
            .is_some_and(|t| now < t.saturating_add(self.key_gap))
        {
            return false;
        }
        self.viewers.iter_mut().flatten().any(|v| {
            let slow = v.counted
                && v.recent(now) > RECOVERS_MAX
                && v.served_at
                    .is_some_and(|t| now < t.saturating_add(RECOVER_SLOW_MS));
            !v.ended && v.p.video && v.video_on && v.pending && v.consent(now) && !slow
        })
    }

    fn grid(&self, k: u64) -> u64 {
        self.tick_from
            .saturating_add(k.saturating_mul(1000) / u64::from(self.fps.max(1)))
    }

    /// The next fixed instant after the last one: the next step of the
    /// frame rate, or 100 ms after the last with bit 2.
    fn next_tick(&self) -> Option<(u64, bool)> {
        if self.fps == 0 {
            return None;
        }
        let g = self.grid(self.tick_k);
        match self.last_tick {
            Some(t) if self.rhythm && g > t.saturating_add(MIN_FRAME_MS) => {
                Some((t.saturating_add(MIN_FRAME_MS), true))
            }
            _ => Some((g, false)),
        }
    }

    fn tick(&mut self, now: u64) {
        // Frames only for viewers that receive them.
        let video = self
            .viewers
            .iter()
            .flatten()
            .any(|v| !v.ended && v.p.video && v.video_on && v.consent(now));
        let Some((at, extra)) = self.next_tick() else {
            return;
        };
        if now < at {
            return;
        }
        // One frame for this instant; the instants missed are skipped.
        while self.grid(self.tick_k) <= now {
            self.tick_k = self.tick_k.saturating_add(1);
        }
        self.last_tick = Some(now);
        if !video {
            return;
        }
        // The first frame of a configuration is a keyframe.
        let first = self.config.map(|c| c.configuration) != self.last_config;
        let keyframe = first || self.key_due(now);
        if keyframe {
            self.key_asked = Some(now);
        }
        self.out.push(Action::Encode {
            keyframe,
            still: self.still,
            extra: extra && !keyframe,
        });
    }

    /// The retransmissions and the PROBEs, one datagram per viewer in turn,
    /// within the budget of each and the common one.
    fn serve(&mut self, now: u64) {
        let common = self.encoder.sum(now).saturating_add(RETX_EXTRA_BPS / 8);
        // Section 25.5: paced at the common rate (bytes per second, so
        // thousandths of a byte per ms), at most 100 ms of it at once.
        let elapsed = now.saturating_sub(self.tokens_at);
        self.tokens = self
            .tokens
            .saturating_add(common.saturating_mul(elapsed))
            .min(common.saturating_mul(RETX_BURST_MS));
        self.tokens_at = now;
        loop {
            // A round from the viewer after the last one served.
            let mut sent = false;
            let base = self.turn;
            for step in 0..VIEWERS_MAX {
                let i = (base + step) % VIEWERS_MAX;
                let room = common
                    .saturating_sub(self.retx_all.sum(now))
                    .min(self.tokens / 1000);
                let Some(n) = self.serve_one(now, i, room) else {
                    continue;
                };
                self.retx_all.add(now, n);
                self.tokens = self.tokens.saturating_sub(n.saturating_mul(1000));
                self.turn = (i + 1) % VIEWERS_MAX;
                sent = true;
            }
            if !sent {
                return;
            }
        }
    }

    /// One datagram of retransmission, or else of PROBE, for the viewer in
    /// slot `i`, if its budget and `room` allow: its size.
    fn serve_one(&mut self, now: u64, i: usize, room: u64) -> Option<u64> {
        let Some(Some(v)) = self.viewers.get_mut(i) else {
            return None;
        };
        if v.ended || !v.consent(now) {
            v.wants.clear();
            return None;
        }
        let d = u64::from(v.p.d);
        let slot = Slot(u8::try_from(i).ok()?);
        let can = v.budget(now).min(room) >= d;
        while let Some(w) = v.wants.front().copied() {
            let Some(k) = self.kept.iter().find(|k| k.head.frame == w.frame) else {
                v.wants.pop_front();
                continue;
            };
            // Section 27.8: only a frame that reached the viewer by one
            // path, with the fragment size of that path: in unicast to a
            // viewer without the key of its copy on the group (F), or only
            // on the group under a key it had (Fg). With both copies R may
            // have begun it from either, and only R knows which.
            let uni = k.to & slot.bit() != 0;
            let frag = match k.grp.filter(|&(_, given)| given & slot.bit() != 0) {
                None if uni => v.f(),
                Some((fg, _)) if !uni => fg,
                _ => {
                    v.wants.pop_front();
                    continue;
                }
            };
            let count = u32::try_from(k.data.len().div_ceil(frag.max(1))).ok()?;
            let end = w.end.min(count);
            if w.next >= end {
                v.wants.pop_front();
                continue;
            }
            let (times, last) = v
                .resent
                .get(&(w.frame, w.next))
                .copied()
                .unwrap_or((0, k.at));
            if times >= RESENDS_MAX || now < last.saturating_add(v.half_rtt()) {
                // Not this fragment again: the next one.
                if let Some(x) = v.wants.front_mut() {
                    x.next = x.next.saturating_add(1);
                }
                continue;
            }
            if !can {
                return None;
            }
            let dg = Self::video_dg(
                v,
                now,
                &k.head,
                &k.data,
                usize::try_from(w.next).ok()?,
                true,
                frag,
            )?;
            v.resent.insert((w.frame, w.next), (times + 1, now));
            if let Some(x) = v.wants.front_mut() {
                x.next = x.next.saturating_add(1);
            }
            v.retx.add(now, d);
            self.out.push(Action::Send { viewer: slot, dg });
            return Some(d);
        }
        // PROBE: never with the video above the maximum of the encoder.
        let under_max = v
            .video
            .sum(now)
            .saturating_add(v.probe.sum(now))
            .saturating_add(d)
            <= v.p.max_bps / 8;
        if v.probe_left == 0 || !can || !under_max {
            return None;
        }
        let size = usize::from(v.p.d);
        let mut pt = vec![0u8; size - media::UNICAST_HEADER_LEN - media::TAG_LEN];
        media::encode_probe(v.instant(now), &mut pt).ok()?;
        let mut dg = vec![0u8; size];
        v.tx.seal(&pt, &mut dg).ok()?;
        v.probe_left = v.probe_left.saturating_sub(d);
        v.retx.add(now, d);
        v.probe.add(now, d);
        self.out.push(Action::Send { viewer: slot, dg });
        Some(d)
    }

    fn wake(&self, now: u64) -> u64 {
        let mut at = u64::MAX;
        if let Some((t, _)) = self.next_tick() {
            at = at.min(t);
        }
        if let Some(g) = &self.group {
            if let Some(t) = g.deadline() {
                at = at.min(t);
            }
            at = at.min(g.created.saturating_add(GROUP_KEY_MS));
        }
        for v in self.viewers.iter().flatten() {
            if let Membership::Joining {
                deadline: Some(t), ..
            } = v.member
            {
                at = at.min(t);
            }
        }
        if let Some((_, t)) = self.next_audio {
            at = at.min(t.saturating_add(AUDIO_SWITCH_MS));
        }
        if let Some(k) = self.kept.front() {
            at = at.min(k.at.saturating_add(T_HOLD_MS));
        }
        for v in self.viewers.iter().flatten() {
            if let Some(&t) = v.recoveries.front() {
                at = at.min(t.saturating_add(RECOVERS_WINDOW_MS));
            }
            if !v.wants.is_empty() || v.probe_left > 0 {
                // Blocked by the pace: enough for one more datagram.
                let need = u64::from(v.p.d).saturating_mul(1000);
                if need > self.tokens {
                    let rate = self.encoder.sum_at(now).saturating_add(RETX_EXTRA_BPS / 8);
                    at = at.min(now.saturating_add((need - self.tokens).div_ceil(rate.max(1))));
                }
                // Blocked by a budget: it frees when a second has passed.
                for m in [&v.retx, &v.probe] {
                    if let Some(t) = m.free_at() {
                        at = at.min(t);
                    }
                }
                if let Some(t) = self.retx_all.free_at() {
                    at = at.min(t);
                }
            }
        }
        at.max(now)
    }
}
