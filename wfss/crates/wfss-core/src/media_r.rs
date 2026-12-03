// The media on R, sans-IO (part 4 of the specification, sections
// 23 to 25, unicast): one machine per session, fed with the datagrams that
// came from the IP of T and port 14115 (the caller checks the source), the
// frames of the session that concern the media (CONFIG, AUDIO_PARAMS,
// VIEW_STATE 1, the RTT of STATE), the instants of the raw clock (ms), and
// what the decoder consumed. It returns the datagrams to send to T
// (PUNCH, REPORT, NACK, RECOVER), the complete frames for the decoder, the
// audio frames, and BYE 4 for an inconsistency after the tag.
//
// - Before the tag (sections 23.5 and 27.3): the sizes D, the A of the Resp and
//   the A of the epochs announced; the fixed bytes, the index (and the old
//   one for 2 s after a rekey), the window, the tag (crate::datagram).
// - After the tag: the format in clear (wfss_wire::media); an AUDIO of an
//   epoch not announced is dropped silently, one of a known epoch must have
//   its A; R keeps the last two epochs
//   announced.
// - VIDEO: fragments of F = D - 58; the fragments of a frame agree on the
//   configuration, the flags without `08`, L and the capture instant; at
//   most 256 incomplete frames and 64,000,000 bytes, a frame counted for
//   its L from its first fragment and dropped there if it does not fit
//   (section 25.5); the frames go to the decoder in the order of
//   their numbers, at most 180 and 64,000,000 bytes waiting; the descriptor
//   of a keyframe says what the last CONFIG says; the frames of a
//   configuration not yet seen wait at most 500 ms (19.4).
// - Before the decoder (24.5, section 24.6, wfss_wire::video): no frame goes
//   to it without its NAL units checked and, for a keyframe, its parameter
//   sets read against the CONFIG in force; one that fails closes (BYE 4).
// - NACK (25.3): a piece counts as lost 5 ms after the last arrival of its
//   frame or three datagrams later, is asked at most twice, never before a
//   round trip plus 5 ms.
// - PUNCH every 100 ms until the first valid datagram of T, at most 12 s
//   from the first record (with outcome 4 from VIEW_STATE 1), then the
//   firewall message; REPORT every 50 ms from that first datagram (23.2).
// - The timing (sections 25.2 to 25.5): the abandon of an incomplete frame
//   at 1 s, the order of delivery and the stop until a keyframe, the
//   repetition of RECOVER, one NACK datagram every 5 ms, the queueing delay
//   of REPORT, the RTT.
// - The group (sections 27 and 27.8): GROUP checked (the id of the first
//   of the session; Dg within D; the epochs only grow), at most 8
//   epochs kept; the datagrams of the group from the caller (the IP of T,
//   port 14115, the interface of the session), with the checks of 27.6.
//   While it joins, R reads the datagrams of the group without using them,
//   only to learn the differences between the origins of the group and
//   those of its session (a VIDEO and, if the group carries audio, an
//   AUDIO received by both paths), then answers GROUP_ACK; after PATH 1 it
//   uses them, converted to the origins of its session. A fragment is read
//   with the size of the frame it belongs to (F or Fg of its epoch); a
//   retransmission of a frame not begun is dropped. PATH 0 ends the group
//   for the session.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The media machine of R.

use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::vec;
use alloc::vec::Vec;

use wfss_wire::ctl::{AudioParams, Config};
use wfss_wire::media::{
    self, GroupAddr, GroupFrame, GroupHeader, Nack, NackEntry, Recover, Report, ToR, ToT,
    VideoHead, flags, reason,
};
use wfss_wire::video;

use crate::consts::{
    CONFIG_WAIT_MS, GROUP_VIDEO_OVERHEAD, MEDIA_OLD_INDEX_MS, NACK_ENTRIES_MAX,
    NACK_LOST_DATAGRAMS, NACK_LOST_MS, NACK_MARGIN_MS, NACK_TRIES, PUNCH_MAX_MS, PUNCH_MS,
    R_INCOMPLETE_BYTES, R_INCOMPLETE_FRAMES, R_WAITING_BYTES, R_WAITING_FRAMES, RECOVER_FIRST_MS,
    REPORT_MS, VIDEO_OVERHEAD,
};
use crate::datagram::{GroupRx, UnicastRx, UnicastTx};
use crate::session::MediaKeys;

/// An incomplete frame is abandoned this long after its first fragment
/// (section 25.5).
pub const ABANDON_MS: u64 = 1000;
/// A RECOVER is repeated at most this often while its cause lasts
/// (section 25.4).
pub const RECOVER_AGAIN_MS: u64 = 500;
/// At most one NACK datagram this often (section 25.3).
pub const NACK_EVERY_MS: u64 = 5;
/// The RTT before the first STATE (section 25.3), ms.
pub const RTT_DEFAULT_MS: u64 = 100;
/// The window of the smallest one-way difference for the queueing delay
/// of REPORT (section 25.2), ms.
pub const QUEUE_WINDOW_MS: u64 = 2000;
/// Frames remembered as abandoned, so that their late fragments are
/// ignored.
const ABANDONED_KEPT: usize = 256;
/// The epochs of the group kept (section 27.8).
pub const GROUP_EPOCHS_KEPT: usize = 8;
/// R reads the datagrams of the group at least this long before
/// `GROUP_ACK`, so that an audio of the group, if any, is seen
/// (section 27.8), ms.
pub const GROUP_LEARN_MS: u64 = 100;
/// The frames and audio frames remembered on each path while R joins, to
/// find one received by both (section 27.8).
const LEARN_KEPT: usize = 64;
/// The audio frames remembered, so that one received twice (by both paths)
/// is given once.
const AUDIO_KEPT: usize = 64;

/// What the machine needs from the handshake and the session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RxParams {
    /// D, the size of the video datagrams (0 without video).
    pub d: u16,
    /// The A of the Resp (0 without audio).
    pub resp_a: u16,
    /// Outcome 4: the 12 s of PUNCH count from `VIEW_STATE` 1.
    pub waiting: bool,
    /// The media index of R (the receiver).
    pub own_index: u32,
    /// The media index of T.
    pub peer_index: u32,
    /// The origin of the instants of R (section 21), for the sending
    /// instant of its datagrams.
    pub origin: u64,
    /// The Init of R said that it can join a group (byte 16).
    pub can_join: bool,
}

/// A complete frame for the decoder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Its fields.
    pub head: VideoHead,
    /// The whole frame.
    pub data: Vec<u8>,
}

/// An audio frame for the decoder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioFrame {
    /// The epoch and its parameters.
    pub params: AudioParams,
    /// The position of the first sample.
    pub position: u64,
    /// The capture instant, us.
    pub capture: u64,
    /// The Opus frame.
    pub opus: Vec<u8>,
}

/// An event of the machine.
#[derive(Clone, Copy)]
pub enum Event<'a> {
    /// A datagram from the IP of T and port 14115.
    Datagram(&'a [u8]),
    /// CONFIG from the session.
    Config(Config),
    /// `AUDIO_PARAMS` from the session.
    AudioParams(AudioParams),
    /// `VIEW_STATE` 1 from the session (outcome 4).
    ViewOpen,
    /// The RTT of the last STATE, ms.
    Rtt(u16),
    /// The decoder took a frame of this many bytes.
    Decoded(usize),
    /// The decoder failed or restarted: RECOVER 2.
    DecoderError,
    /// New media keys after a rekey (`session::Action::MediaKeys`).
    MediaKeys(&'a MediaKeys),
    /// GROUP from the session.
    Group(&'a [u8; media::GROUP_LEN]),
    /// PATH from the session: 0 unicast, 1 the group.
    Path(u8),
    /// A datagram of the group: from the IP of T and port 14115, received
    /// on the interface of the session.
    GroupDatagram(&'a [u8]),
}

/// An action for the caller.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Send this datagram to T (from the media socket of the session).
    Send(Box<[u8; media::TO_T_LEN]>),
    /// A complete frame for the decoder.
    Frame(Box<Frame>),
    /// An audio frame for the decoder.
    Audio(Box<AudioFrame>),
    /// Answer `AUDIO_ACK` with this epoch in the session.
    AudioAck(u8),
    /// Answer `GROUP_ACK` in the session.
    GroupAck {
        /// The group.
        group: u32,
        /// The epoch.
        epoch: u32,
    },
    /// Join this group (IGMP or MLD), only on the interface of the TCP
    /// session, port 14115.
    JoinGroup(GroupAddr),
    /// Leave the group.
    LeaveGroup,
    /// An inconsistency after the tag: the session closes with BYE 4.
    Bye4,
    /// Nothing from T within 12 s: close with the message on the firewall.
    Firewall,
    /// Call `poll` at this raw instant.
    Wake {
        /// Instant.
        at: u64,
    },
}

/// An incomplete frame.
struct Partial {
    head: VideoHead,
    frag: usize,
    data: Vec<u8>,
    got: Vec<bool>,
    missing: usize,
    first: u64,
    last: u64,
    later: usize,
    asks: usize,
    asked_at: Option<u64>,
}

impl Partial {
    /// The missing fragments as ranges (first, count).
    fn holes(&self) -> Vec<(u16, u16)> {
        let mut out = Vec::new();
        let mut run: Option<(usize, usize)> = None;
        for (i, &g) in self.got.iter().enumerate() {
            match (g, run) {
                (false, None) => run = Some((i, 1)),
                (false, Some((s, n))) => run = Some((s, n.saturating_add(1))),
                (true, Some((s, n))) => {
                    out.push((s, n));
                    run = None;
                }
                (true, None) => {}
            }
        }
        if let Some(r) = run {
            out.push(r);
        }
        out.into_iter()
            .filter_map(|(s, n)| Some((u16::try_from(s).ok()?, u16::try_from(n).ok()?)))
            .collect()
    }
}

/// Interval statistics for REPORT (section 25.2).
#[derive(Default)]
struct Stats {
    highest: Option<u64>,
    received: u16,
    lost: u16,
    bytes: u32,
    since: u64,
    echo: u32,
    last_arrival: u64,
    owd: VecDeque<(u64, i64)>,
    last_owd: i64,
}

/// The group as R sees it.
struct RGroup {
    addr: GroupAddr,
    /// The receivers of the epochs kept, with their Dg, oldest first.
    epochs: VecDeque<(GroupRx, u16)>,
    /// PATH 1 came.
    used: bool,
    acked: bool,
    first_at: Option<u64>,
    last_epoch: u32,
    /// Origin of the session minus origin of the group: instants and
    /// positions (section 27.8).
    off_inst: Option<u64>,
    off_pos: Option<u64>,
    saw_audio: bool,
    uni_v: VecDeque<(u32, u64)>,
    grp_v: VecDeque<(u32, u64)>,
    uni_a: VecDeque<(u64, u64)>,
    grp_a: VecDeque<(u64, u64)>,
}

fn remember<T>(q: &mut VecDeque<T>, x: T) {
    if q.len() >= LEARN_KEPT {
        q.pop_front();
    }
    q.push_back(x);
}

/// The media machine of R for one session.
pub struct MediaRx {
    p: RxParams,
    rx: UnicastRx,
    old: Option<(UnicastRx, u64)>,
    tx: UnicastTx,
    start: u64,
    view_at: Option<u64>,
    first_dg: Option<u64>,
    first_video: Option<u64>,
    next_punch: u64,
    next_report: u64,
    epochs: [Option<AudioParams>; 2],
    config: Option<Config>,
    seen: [u64; 4],
    partial: BTreeMap<u32, Partial>,
    partial_bytes: usize,
    ready: BTreeMap<u32, Frame>,
    held: VecDeque<(u64, Frame)>,
    delivered: Option<u32>,
    given: Option<u32>,
    last_good: u32,
    last_complete: u32,
    abandoned: BTreeSet<u32>,
    broken: bool,
    keyed: Option<u8>,
    /// What the last keyframe given sets for the checks of 24.5.
    in_force: Option<video::InForce>,
    cause: u8,
    recover_at: Option<u64>,
    waiting_frames: usize,
    waiting_bytes: usize,
    rtt: u64,
    last_nack: Option<u64>,
    stats: Stats,
    group: Option<RGroup>,
    group_id: Option<u32>,
    group_left: bool,
    group_highest: Option<u64>,
    audio_given: VecDeque<(u8, u64)>,
    ended: bool,
    out: Vec<Action>,
}

fn bit(n: u8) -> (usize, u64) {
    (usize::from(n / 64), 1u64 << (n % 64))
}

impl MediaRx {
    /// The machine at the first record of R (`now`), with the media keys
    /// of the session: `rx_key` is `wfss1 med t2r`, `tx_key` `wfss1 med
    /// r2t`.
    #[must_use]
    pub fn new(p: RxParams, rx_key: &[u8; 32], tx_key: &[u8; 32], now: u64) -> Self {
        Self {
            p,
            rx: UnicastRx::new(rx_key, p.own_index),
            old: None,
            tx: UnicastTx::new(tx_key, p.peer_index),
            start: now,
            view_at: None,
            first_dg: None,
            first_video: None,
            next_punch: now,
            next_report: 0,
            epochs: [None, None],
            config: None,
            seen: [0; 4],
            partial: BTreeMap::new(),
            partial_bytes: 0,
            ready: BTreeMap::new(),
            held: VecDeque::new(),
            delivered: None,
            given: None,
            last_good: 0,
            last_complete: 0,
            abandoned: BTreeSet::new(),
            broken: true,
            keyed: None,
            in_force: None,
            cause: reason::FIRST,
            recover_at: None,
            waiting_frames: 0,
            waiting_bytes: 0,
            rtt: RTT_DEFAULT_MS,
            last_nack: None,
            stats: Stats::default(),
            group: None,
            group_id: None,
            group_left: false,
            group_highest: None,
            audio_given: VecDeque::new(),
            ended: false,
            out: Vec::new(),
        }
    }

    /// R uses the group (after PATH 1).
    #[must_use]
    pub fn in_group(&self) -> bool {
        self.group.as_ref().is_some_and(|g| g.used)
    }

    /// The machine has ended (BYE 4 or the firewall).
    #[must_use]
    pub fn ended(&self) -> bool {
        self.ended
    }

    /// The incomplete frames, and their bytes counted for their L.
    #[must_use]
    pub fn incomplete(&self) -> (usize, usize) {
        (self.partial.len(), self.partial_bytes)
    }

    /// Frames and bytes waiting for the decoder, those held for their
    /// CONFIG included (section 25.5).
    #[must_use]
    pub fn waiting(&self) -> (usize, usize) {
        (self.waiting_frames, self.waiting_bytes)
    }

    /// Frames and bytes held for a CONFIG not yet seen (section 19.4).
    #[must_use]
    pub fn held(&self) -> (usize, usize) {
        let bytes = self.held.iter().map(|(_, f)| f.data.len()).sum();
        (self.held.len(), bytes)
    }

    fn f(&self) -> usize {
        usize::from(self.p.d).saturating_sub(VIDEO_OVERHEAD)
    }

    fn bye4(&mut self) {
        if !self.ended {
            self.ended = true;
            self.out.push(Action::Bye4);
        }
    }

    /// Handle an event, then everything that is due.
    pub fn handle(&mut self, now: u64, ev: &Event<'_>) -> Vec<Action> {
        if !self.ended {
            match *ev {
                Event::Datagram(d) => self.on_datagram(now, d),
                Event::Config(c) => self.on_config(now, c),
                Event::AudioParams(a) => {
                    let known = self.epochs.iter().flatten().any(|x| *x == a);
                    if !known {
                        self.epochs = [self.epochs[1], Some(a)];
                    }
                    self.out.push(Action::AudioAck(a.epoch));
                }
                Event::ViewOpen => {
                    if self.view_at.is_none() {
                        self.view_at = Some(now);
                    }
                }
                Event::Rtt(ms) => self.rtt = u64::from(ms),
                Event::Decoded(bytes) => {
                    self.waiting_frames = self.waiting_frames.saturating_sub(1);
                    self.waiting_bytes = self.waiting_bytes.saturating_sub(bytes);
                }
                Event::DecoderError => {
                    self.broken = true;
                    self.cause = reason::DECODER;
                    self.recover_at = None;
                }
                Event::MediaKeys(k) => {
                    let new = UnicastRx::new(k.rx_key.expose(), k.rx_index);
                    let old = core::mem::replace(&mut self.rx, new);
                    self.old = Some((old, now.saturating_add(MEDIA_OLD_INDEX_MS)));
                    self.tx = UnicastTx::new(k.tx_key.expose(), k.tx_index);
                    self.p.own_index = k.rx_index;
                    self.p.peer_index = k.tx_index;
                }
                Event::Group(b) => self.on_group(b),
                Event::Path(v) => self.on_path(v),
                Event::GroupDatagram(d) => self.on_group_datagram(now, d),
            }
        }
        self.poll(now)
    }

    /// The A of the epochs known.
    fn known_a(&self) -> impl Iterator<Item = u16> + '_ {
        self.epochs.iter().flatten().map(|a| a.a)
    }

    /// Step 1 of 23.5: the sizes allowed before the tag (sections 23.5 and 27.3).
    fn size_allowed(&self, n: usize) -> bool {
        let n16 = u16::try_from(n).unwrap_or(0);
        n16 != 0
            && ((self.p.d != 0 && n16 == self.p.d)
                || (self.p.resp_a != 0 && n16 == self.p.resp_a)
                || self.known_a().any(|a| a == n16))
    }

    fn on_datagram(&mut self, now: u64, dg: &[u8]) {
        if !self.size_allowed(dg.len()) {
            return;
        }
        let mut pt = vec![
            0u8;
            dg.len()
                .saturating_sub(media::UNICAST_HEADER_LEN + media::TAG_LEN)
        ];
        let counter = if let Ok(c) = self.rx.open(dg, &mut pt) {
            // The first datagram with the new index ends the old one.
            self.old = None;
            c
        } else {
            let Some((old, until)) = self.old.as_mut() else {
                return;
            };
            if now > *until {
                self.old = None;
                return;
            }
            let Ok(c) = old.open(dg, &mut pt) else {
                return;
            };
            c
        };
        self.count(now, counter, dg.len(), false);
        let frag = if dg.len() == usize::from(self.p.d) {
            // Section 27.8: the size of the frame it belongs to.
            let Some(f) = self.unicast_frag(&pt) else {
                return;
            };
            Some(f)
        } else {
            None
        };
        let Ok((sent, body)) = media::parse_to_r(&pt, frag) else {
            if self.other_frag(&pt, frag) {
                // A retransmission sent with the other size around PATH.
                return;
            }
            self.bye4();
            return;
        };
        self.stats.echo = sent;
        self.owd(now, sent);
        match body {
            ToR::Audio(a) => {
                // The epoch first.
                let Some(params) = self
                    .epochs
                    .iter()
                    .flatten()
                    .find(|x| x.epoch == a.epoch)
                    .copied()
                else {
                    return;
                };
                if usize::from(params.a) != dg.len() {
                    self.bye4();
                    return;
                }
                if let Some(g) = self.group.as_mut()
                    && !g.used
                {
                    remember(&mut g.uni_a, (a.capture, a.position));
                    Self::learn(g);
                }
                self.give_audio(params, a.position, a.capture, a.opus);
            }
            ToR::Probe => {}
            ToR::Video(v) => {
                if self.first_video.is_none() {
                    self.first_video = Some(now);
                }
                if let Some(g) = self.group.as_mut()
                    && !g.used
                    && v.head.flags & flags::RETRANSMISSION == 0
                    && !g.uni_v.iter().any(|&(n, _)| n == v.head.frame)
                {
                    remember(&mut g.uni_v, (v.head.frame, v.head.capture));
                    Self::learn(g);
                }
                self.on_fragment(now, &v, frag.unwrap_or(0));
            }
        }
    }

    /// The fragment size of a unicast datagram of D bytes: F for a first
    /// copy, the size of its frame for a retransmission (`None`, dropped,
    /// for a retransmission of a frame not begun).
    fn unicast_frag(&self, pt: &[u8]) -> Option<usize> {
        match media::peek_video(pt) {
            Some((n, fl)) if fl & flags::RETRANSMISSION != 0 => {
                self.partial.get(&n).map(|p| p.frag)
            }
            _ => Some(self.f()),
        }
    }

    /// A VIDEO that fails with `tried` parses with another size in use
    /// (F, or the Fg of an epoch kept).
    fn other_frag(&self, pt: &[u8], tried: Option<usize>) -> bool {
        let Some(tried) = tried else {
            return false;
        };
        let mut sizes = Vec::new();
        sizes.push(self.f());
        if let Some(g) = &self.group {
            for (_, dg) in &g.epochs {
                sizes.push(usize::from(*dg).saturating_sub(GROUP_VIDEO_OVERHEAD));
            }
        }
        sizes
            .into_iter()
            .filter(|&f| f != tried && f != 0)
            .any(|f| media::parse_to_r(pt, Some(f)).is_ok())
    }

    /// The differences of the origins, from a frame and an audio frame
    /// received by both paths (section 27.8).
    fn learn(g: &mut RGroup) {
        if g.off_inst.is_none() {
            g.off_inst = g.uni_v.iter().find_map(|&(n, cs)| {
                g.grp_v
                    .iter()
                    .find(|&&(m, _)| m == n)
                    .map(|&(_, cg)| cs.wrapping_sub(cg))
            });
        }
        if let (Some(o), None) = (g.off_inst, g.off_pos) {
            g.off_pos = g.uni_a.iter().find_map(|&(cs, ps)| {
                g.grp_a
                    .iter()
                    .find(|&&(cg, _)| cg.wrapping_add(o) == cs)
                    .map(|&(_, pg)| ps.wrapping_sub(pg))
            });
        }
    }

    /// An audio frame to the decoder, once even if it came by both paths.
    fn give_audio(&mut self, params: AudioParams, position: u64, capture: u64, opus: &[u8]) {
        let k = (params.epoch, position);
        if self.audio_given.contains(&k) {
            return;
        }
        if self.audio_given.len() >= AUDIO_KEPT {
            self.audio_given.pop_front();
        }
        self.audio_given.push_back(k);
        self.out.push(Action::Audio(Box::new(AudioFrame {
            params,
            position,
            capture,
            opus: opus.to_vec(),
        })));
    }

    fn on_group(&mut self, b: &[u8; media::GROUP_LEN]) {
        let Ok(g) = GroupFrame::parse(b) else {
            self.bye4();
            return;
        };
        // Sections 23.5 and 27.3: Dg within the D of the session; a GROUP to an R that
        // did not say it can join.
        if !self.p.can_join || self.p.d == 0 || g.dg > self.p.d {
            self.bye4();
            return;
        }
        // One group per session.
        match self.group_id {
            Some(id) if id != g.group => {
                self.bye4();
                return;
            }
            None => self.group_id = Some(g.group),
            Some(_) => {}
        }
        if self.group_left {
            return;
        }
        let rx = GroupRx::from_frame(&g);
        let Some(r) = self.group.as_mut() else {
            let mut epochs = VecDeque::new();
            epochs.push_back((rx, g.dg));
            self.group = Some(RGroup {
                addr: g.addr,
                epochs,
                used: false,
                acked: false,
                first_at: None,
                last_epoch: g.epoch,
                off_inst: None,
                off_pos: None,
                saw_audio: false,
                uni_v: VecDeque::new(),
                grp_v: VecDeque::new(),
                uni_a: VecDeque::new(),
                grp_a: VecDeque::new(),
            });
            self.out.push(Action::JoinGroup(g.addr));
            return;
        };
        // The same address, and the epochs only grow (section 27.8).
        let newest = r.epochs.back().map_or(r.last_epoch, |(x, _)| x.epoch());
        if r.addr != g.addr || g.epoch <= newest.max(r.last_epoch) {
            self.bye4();
            return;
        }
        r.epochs.push_back((rx, g.dg));
        while r.epochs.len() > GROUP_EPOCHS_KEPT {
            r.epochs.pop_front();
        }
        if r.used {
            // A member already in the group answers at once (27.7).
            self.out.push(Action::GroupAck {
                group: g.group,
                epoch: g.epoch,
            });
        }
    }

    fn on_path(&mut self, v: u8) {
        if v == 1 {
            let Some(g) = self.group.as_mut().filter(|g| !g.used && g.acked) else {
                self.bye4();
                return;
            };
            g.used = true;
            g.uni_v.clear();
            g.grp_v.clear();
            g.uni_a.clear();
            g.grp_a.clear();
        } else if self.group.take().is_some() {
            // PATH 0: unicast again, and no group any more in this session.
            self.group_left = true;
            self.out.push(Action::LeaveGroup);
        }
    }

    /// The checks of 27.6 of a datagram of the group, in order: the size,
    /// the header, the epoch, the window, the tag of the slot and that of
    /// the group. The plaintext, the counter and the Dg of its epoch.
    fn open_group(&mut self, now: u64, dg: &[u8]) -> Option<(Vec<u8>, u64, u16)> {
        let size = dg.len();
        let audio_sizes: Vec<u16> = self.epochs.iter().flatten().map(|a| a.a_group).collect();
        let g = self.group.as_mut()?;
        let size_ok = g.epochs.iter().any(|(_, d)| usize::from(*d) == size)
            || audio_sizes.iter().any(|&a| usize::from(a) == size);
        if !size_ok {
            return None;
        }
        let hdr = GroupHeader::parse(dg).ok()?;
        let at = g
            .epochs
            .iter()
            .position(|(rx, _)| rx.epoch() == hdr.epoch)?;
        let len =
            size.checked_sub(media::GROUP_HEADER_LEN + media::TAG_LEN + media::SLOT_TAGS_LEN)?;
        let mut pt = vec![0u8; len];
        let (rx, dg_e) = g.epochs.get_mut(at)?;
        let dg_e = *dg_e;
        let counter = rx.open(dg, &mut pt).ok()?;
        // T never goes back to an older epoch.
        for _ in 0..at {
            g.epochs.pop_front();
        }
        g.last_epoch = hdr.epoch;
        if g.first_at.is_none() {
            g.first_at = Some(now);
        }
        Some((pt, counter, dg_e))
    }

    fn on_group_datagram(&mut self, now: u64, dg: &[u8]) {
        let size = dg.len();
        let Some((pt, counter, dg_e)) = self.open_group(now, dg) else {
            return;
        };
        let Some(g) = self.group.as_ref() else {
            return;
        };
        let used = g.used;
        let (off_inst, off_pos) = (g.off_inst, g.off_pos);
        self.count(now, counter, size, true);
        let frag = (size == usize::from(dg_e))
            .then(|| usize::from(dg_e).saturating_sub(GROUP_VIDEO_OVERHEAD));
        let Ok((sent, body)) = media::parse_to_r(&pt, frag) else {
            self.bye4();
            return;
        };
        match body {
            ToR::Video(v) => {
                if let Some(o) = off_inst.filter(|_| used) {
                    let head = VideoHead {
                        capture: v.head.capture.wrapping_add(o),
                        ..v.head
                    };
                    self.group_instant(now, sent, o);
                    if self.first_video.is_none() {
                        self.first_video = Some(now);
                    }
                    let v = media::Video { head, data: v.data };
                    self.on_fragment(now, &v, frag.unwrap_or(0));
                } else if let Some(g) = self.group.as_mut()
                    && !g.used
                    && !g.grp_v.iter().any(|&(m, _)| m == v.head.frame)
                {
                    remember(&mut g.grp_v, (v.head.frame, v.head.capture));
                    Self::learn(g);
                }
            }
            ToR::Audio(a) => {
                let Some(params) = self
                    .epochs
                    .iter()
                    .flatten()
                    .find(|x| x.epoch == a.epoch)
                    .copied()
                else {
                    return;
                };
                if usize::from(params.a_group) != size {
                    self.bye4();
                    return;
                }
                if let Some(g) = self.group.as_mut() {
                    g.saw_audio = true;
                    if !g.used {
                        remember(&mut g.grp_a, (a.capture, a.position));
                        Self::learn(g);
                    }
                }
                if let (true, Some(o), Some(op)) = (used, off_inst, off_pos) {
                    self.group_instant(now, sent, o);
                    self.give_audio(
                        params,
                        a.position.wrapping_add(op),
                        a.capture.wrapping_add(o),
                        a.opus,
                    );
                }
            }
            ToR::Probe => {
                if let Some(o) = off_inst.filter(|_| used) {
                    self.group_instant(now, sent, o);
                }
            }
        }
        self.maybe_ack(now);
    }

    /// The sending instant of a datagram of the group, in the origin of the
    /// session, for the echo and the queueing delay.
    fn group_instant(&mut self, now: u64, sent: u32, off: u64) {
        let o = u32::try_from(off & u64::from(u32::MAX)).unwrap_or(0);
        let sent = sent.wrapping_add(o);
        self.stats.echo = sent;
        self.owd(now, sent);
    }

    /// `GROUP_ACK` of a viewer that joins: when it has read the group for
    /// 100 ms and knows the differences of the origins (section 27.8).
    fn maybe_ack(&mut self, now: u64) {
        let Some(id) = self.group_id else {
            return;
        };
        let Some(g) = self.group.as_mut() else {
            return;
        };
        let ready = !g.used
            && !g.acked
            && g.off_inst.is_some()
            && g.first_at
                .is_some_and(|t| now >= t.saturating_add(GROUP_LEARN_MS))
            && (!g.saw_audio || g.off_pos.is_some());
        if ready {
            g.acked = true;
            self.out.push(Action::GroupAck {
                group: id,
                epoch: g.last_epoch,
            });
        }
    }

    /// The counts of REPORT: in the group they cover both paths, the
    /// losses from the gaps of each counter (25.2).
    fn count(&mut self, now: u64, c: u64, len: usize, group: bool) {
        if self.first_dg.is_none() {
            self.first_dg = Some(now);
            self.next_report = now.saturating_add(REPORT_MS);
            self.stats.since = now;
        }
        let s = &mut self.stats;
        let highest = if group {
            &mut self.group_highest
        } else {
            &mut s.highest
        };
        match *highest {
            Some(h) if c > h => {
                let gap = c - h - 1;
                s.lost = s
                    .lost
                    .saturating_add(u16::try_from(gap).unwrap_or(u16::MAX));
                *highest = Some(c);
            }
            Some(_) => s.lost = s.lost.saturating_sub(1),
            None => *highest = Some(c),
        }
        s.received = s.received.saturating_add(1);
        s.bytes = s
            .bytes
            .saturating_add(u32::try_from(len).unwrap_or(u32::MAX));
        s.last_arrival = now;
    }

    /// The one-way difference of the last datagram, for the queueing delay.
    fn owd(&mut self, now: u64, sent: u32) {
        let here = self.instant(now);
        let d = i64::from(here.wrapping_sub(sent).cast_signed());
        let s = &mut self.stats;
        s.last_owd = d;
        while s.owd.back().is_some_and(|&(_, x)| x >= d) {
            s.owd.pop_back();
        }
        s.owd.push_back((now, d));
        while s
            .owd
            .front()
            .is_some_and(|&(t, _)| now.saturating_sub(t) > QUEUE_WINDOW_MS)
        {
            s.owd.pop_front();
        }
    }

    /// The sending instant of R: its clock in us plus its origin, low 32
    /// bits.
    fn instant(&self, now: u64) -> u32 {
        let us = now.wrapping_mul(1000).wrapping_add(self.p.origin);
        u32::try_from(us & u64::from(u32::MAX)).unwrap_or(0)
    }

    fn on_fragment(&mut self, now: u64, v: &media::Video<'_>, frag: usize) {
        let h = v.head;
        let n = h.frame;
        // Every other incomplete frame saw one more datagram.
        for p in self.partial.values_mut() {
            if p.head.frame != n {
                p.later = p.later.saturating_add(1);
            }
        }
        if self.delivered.is_some_and(|d| n <= d)
            || self.ready.contains_key(&n)
            || self.abandoned.contains(&n)
        {
            return;
        }
        if let Some(p) = self.partial.get_mut(&n) {
            if p.frag != frag {
                // The same frame by the other path, with the other size
                // (section 27.8): the first one counts.
                return;
            }
            let same = p.head.config == h.config
                && p.head.flags & !flags::RETRANSMISSION == h.flags & !flags::RETRANSMISSION
                && p.head.len == h.len
                && p.head.capture == h.capture;
            if !same {
                self.bye4();
                return;
            }
            Self::put(p, &h, v.data, frag, now);
        } else {
            let len = usize::try_from(h.len).unwrap_or(usize::MAX);
            let fits = self.partial.len() < R_INCOMPLETE_FRAMES
                && self.partial_bytes.saturating_add(len) <= R_INCOMPLETE_BYTES;
            if !fits {
                self.abandon(n, h.flags);
                return;
            }
            let count = usize::try_from(h.fragments(frag)).unwrap_or(0);
            let mut p = Partial {
                head: VideoHead {
                    flags: h.flags & !flags::RETRANSMISSION,
                    ..h
                },
                frag,
                data: vec![0u8; len],
                got: vec![false; count],
                missing: count,
                first: now,
                last: now,
                later: 0,
                asks: 0,
                asked_at: None,
            };
            Self::put(&mut p, &h, v.data, frag, now);
            self.partial_bytes = self.partial_bytes.saturating_add(len);
            self.partial.insert(n, p);
        }
        if self.partial.get(&n).is_some_and(|p| p.missing == 0)
            && let Some(p) = self.partial.remove(&n)
        {
            self.partial_bytes = self.partial_bytes.saturating_sub(p.data.len());
            self.last_complete = n;
            self.ready.insert(
                n,
                Frame {
                    head: VideoHead {
                        fragment: 0,
                        ..p.head
                    },
                    data: p.data,
                },
            );
        }
    }

    fn put(p: &mut Partial, h: &VideoHead, data: &[u8], frag: usize, now: u64) {
        let i = usize::from(h.fragment);
        p.last = now;
        p.later = 0;
        if p.got.get(i).copied() != Some(false) {
            return;
        }
        let from = i.saturating_mul(frag);
        let to = from.saturating_add(data.len());
        if let Some(dst) = p.data.get_mut(from..to) {
            dst.copy_from_slice(data);
            if let Some(g) = p.got.get_mut(i) {
                *g = true;
            }
            p.missing = p.missing.saturating_sub(1);
        }
    }

    /// A frame that will not be complete: forget it; the loss of a frame
    /// that is not droppable stops the delivery until a keyframe.
    fn abandon(&mut self, n: u32, fl: u8) {
        if let Some(p) = self.partial.remove(&n) {
            self.partial_bytes = self.partial_bytes.saturating_sub(p.data.len());
        }
        self.abandoned.insert(n);
        while self.abandoned.len() > ABANDONED_KEPT {
            self.abandoned.pop_first();
        }
        if fl & flags::DROPPABLE == 0 && !self.broken {
            self.broken = true;
            self.cause = reason::LOST;
            self.recover_at = None;
        }
    }

    fn config_seen(&self, n: u8) -> bool {
        let (w, b) = bit(n);
        self.seen.get(w).is_some_and(|x| x & b != 0)
    }

    fn on_config(&mut self, now: u64, c: Config) {
        let (w, b) = bit(c.configuration);
        if let Some(x) = self.seen.get_mut(w) {
            *x |= b;
        }
        self.config = Some(c);
        // The frames that waited for it.
        let held = core::mem::take(&mut self.held);
        for (until, f) in held {
            if now <= until && f.head.config == c.configuration {
                // It leaves the frames held; `deliver` counts it again.
                self.waiting_frames = self.waiting_frames.saturating_sub(1);
                self.waiting_bytes = self.waiting_bytes.saturating_sub(f.data.len());
                self.deliver(f);
            } else if now <= until && !self.config_seen(f.head.config) {
                self.held.push_back((until, f));
            } else {
                self.waiting_frames = self.waiting_frames.saturating_sub(1);
                self.waiting_bytes = self.waiting_bytes.saturating_sub(f.data.len());
            }
        }
    }

    /// Hand the complete frames to the decoder in the order of their
    /// numbers, after every earlier frame begun is complete or abandoned.
    fn release(&mut self, now: u64) {
        loop {
            let Some((&n, _)) = self.ready.first_key_value() else {
                return;
            };
            if self.partial.keys().next().is_some_and(|&k| k < n) {
                return;
            }
            let Some(f) = self.ready.remove(&n) else {
                return;
            };
            self.delivered = Some(n);
            match self.config {
                Some(c) if c.configuration == f.head.config => self.deliver(f),
                _ if !self.config_seen(f.head.config) => {
                    // 19.4: wait at most 500 ms for its CONFIG, within the
                    // limits of the frames waiting.
                    if self.room(f.data.len()) {
                        self.waiting_frames = self.waiting_frames.saturating_add(1);
                        self.waiting_bytes = self.waiting_bytes.saturating_add(f.data.len());
                        self.held.push_back((now.saturating_add(CONFIG_WAIT_MS), f));
                    } else {
                        self.lost_frame(f.head.flags);
                    }
                }
                // A configuration no longer in force.
                _ => self.lost_frame(f.head.flags),
            }
        }
    }

    fn room(&self, len: usize) -> bool {
        self.waiting_frames < R_WAITING_FRAMES
            && self.waiting_bytes.saturating_add(len) <= R_WAITING_BYTES
    }

    fn lost_frame(&mut self, fl: u8) {
        if fl & flags::DROPPABLE == 0 && !self.broken {
            self.broken = true;
            self.cause = reason::LOST;
            self.recover_at = None;
        }
    }

    /// One frame of the configuration in force, to the decoder.
    fn deliver(&mut self, f: Frame) {
        if self.ended {
            // A frame before this one closed the session (24.5).
            return;
        }
        if self.given.is_some_and(|g| f.head.frame <= g) {
            // Held for its CONFIG while a later frame went to the decoder.
            self.lost_frame(f.head.flags);
            return;
        }
        let key = f.head.flags & flags::KEYFRAME != 0;
        if key {
            // The descriptor: codec, rotation, width, height of the CONFIG.
            let ok = self.config.is_some_and(|c| {
                let mut d = [0u8; 6];
                d[0] = c.codec;
                d[1] = c.rotation;
                d[2..4].copy_from_slice(&c.width.to_be_bytes());
                d[4..6].copy_from_slice(&c.height.to_be_bytes());
                f.data.get(..6) == Some(&d[..])
            });
            if !ok {
                self.bye4();
                return;
            }
        }
        if self.broken && !key {
            return;
        }
        if !key && self.keyed != Some(f.head.config) {
            // A new configuration starts with a keyframe (section 25.5).
            self.lost_frame(f.head.flags);
            return;
        }
        if !self.room(f.data.len()) {
            self.lost_frame(f.head.flags);
            return;
        }
        if !self.before_decoder(&f, key) {
            self.bye4();
            return;
        }
        if key {
            self.broken = false;
            self.keyed = Some(f.head.config);
        }
        self.waiting_frames = self.waiting_frames.saturating_add(1);
        self.waiting_bytes = self.waiting_bytes.saturating_add(f.data.len());
        self.last_good = f.head.frame;
        self.given = Some(f.head.frame);
        self.out.push(Action::Frame(Box::new(f)));
    }

    /// 24.5, section 24.6: the NAL units and, in a keyframe, the parameter
    /// sets, against the CONFIG in force; a keyframe sets what the frames
    /// after it are checked with.
    fn before_decoder(&mut self, f: &Frame, key: bool) -> bool {
        let Some(c) = self.config else {
            return false;
        };
        let e = video::Expect {
            codec: c.codec,
            width: c.width,
            height: c.height,
            fps: c.fps,
        };
        if key {
            match f.data.get(6..).map(|au| video::check_keyframe(&e, au)) {
                Some(Ok(x)) => {
                    self.in_force = Some(x);
                    true
                }
                _ => false,
            }
        } else {
            let droppable = f.head.flags & flags::DROPPABLE != 0;
            self.in_force
                .is_some_and(|x| video::check_frame(&e, &x, droppable, &f.data).is_ok())
        }
    }

    /// Serve what is due; returns the actions and, last, the next instant.
    pub fn poll(&mut self, now: u64) -> Vec<Action> {
        if !self.ended {
            self.expire(now);
            self.release(now);
            self.punch(now);
            self.recover(now);
            self.nack(now);
            self.report(now);
            self.maybe_ack(now);
        }
        if !self.ended {
            let at = self.wake(now);
            self.out.push(Action::Wake { at });
        }
        let mut out = core::mem::take(&mut self.out);
        // Nothing after BYE 4, which can come from the middle of a step (a
        // frame refused before the decoder, 24.5).
        if let Some(i) = out.iter().position(|a| matches!(a, Action::Bye4)) {
            out.truncate(i + 1);
        }
        out
    }

    fn expire(&mut self, now: u64) {
        let old: Vec<(u32, u8)> = self
            .partial
            .iter()
            .filter(|(_, p)| now >= p.first.saturating_add(ABANDON_MS))
            .map(|(&n, p)| (n, p.head.flags))
            .collect();
        for (n, fl) in old {
            self.abandon(n, fl);
        }
        while self.held.front().is_some_and(|(until, _)| now > *until) {
            if let Some((_, f)) = self.held.pop_front() {
                self.waiting_frames = self.waiting_frames.saturating_sub(1);
                self.waiting_bytes = self.waiting_bytes.saturating_sub(f.data.len());
                self.lost_frame(f.head.flags);
            }
        }
    }

    fn send(&mut self, now: u64, body: &ToT) {
        let Ok(pt) = media::encode_to_t(self.instant(now), body) else {
            return;
        };
        let mut dg = Box::new([0u8; media::TO_T_LEN]);
        if self.tx.seal(&pt, dg.as_mut_slice()).is_ok() {
            self.out.push(Action::Send(dg));
        }
    }

    fn punch(&mut self, now: u64) {
        if self.first_dg.is_some() {
            return;
        }
        let from = if self.p.waiting {
            self.view_at
        } else {
            Some(self.start)
        };
        if from.is_some_and(|f| now >= f.saturating_add(PUNCH_MAX_MS)) {
            self.ended = true;
            self.out.push(Action::Firewall);
            return;
        }
        if now >= self.next_punch {
            self.send(now, &ToT::Punch);
            let k = now.saturating_sub(self.start) / PUNCH_MS;
            self.next_punch = self
                .start
                .saturating_add(k.saturating_add(1).saturating_mul(PUNCH_MS));
        }
    }

    fn recover(&mut self, now: u64) {
        if !self.broken || self.first_dg.is_none() {
            return;
        }
        if self.cause == reason::FIRST
            && self
                .first_video
                .or(self.first_dg)
                .is_none_or(|f| now < f.saturating_add(RECOVER_FIRST_MS))
        {
            return;
        }
        if self
            .recover_at
            .is_some_and(|t| now < t.saturating_add(RECOVER_AGAIN_MS))
        {
            return;
        }
        let body = ToT::Recover(Recover {
            config: self.config.map_or(0, |c| c.configuration),
            reason: self.cause,
            last_good: self.last_good,
        });
        self.send(now, &body);
        self.recover_at = Some(now);
    }

    fn nack(&mut self, now: u64) {
        if self
            .last_nack
            .is_some_and(|t| now < t.saturating_add(NACK_EVERY_MS))
        {
            return;
        }
        let rtt = self.rtt;
        let mut entries = Vec::new();
        let mut asked = Vec::new();
        for (&n, p) in &self.partial {
            let lost = now >= p.last.saturating_add(NACK_LOST_MS) || p.later >= NACK_LOST_DATAGRAMS;
            let spaced = p
                .asked_at
                .is_none_or(|t| now >= t.saturating_add(rtt).saturating_add(NACK_MARGIN_MS));
            if !lost || !spaced || p.asks >= NACK_TRIES {
                continue;
            }
            // At most 27 holes of a frame in one NACK; the others at its
            // next ask.
            let room = NACK_ENTRIES_MAX.saturating_sub(entries.len());
            if room == 0 {
                break;
            }
            for (first, count) in p.holes().into_iter().take(room) {
                entries.push(NackEntry {
                    frame: n,
                    first,
                    count,
                });
            }
            asked.push(n);
        }
        if entries.is_empty() {
            return;
        }
        let Ok(nack) = Nack::new(&entries) else {
            return;
        };
        self.send(now, &ToT::Nack(nack));
        self.last_nack = Some(now);
        for n in asked {
            if let Some(p) = self.partial.get_mut(&n) {
                p.asks = p.asks.saturating_add(1);
                p.asked_at = Some(now);
            }
        }
    }

    fn report(&mut self, now: u64) {
        if self.first_dg.is_none() || now < self.next_report {
            return;
        }
        let s = &self.stats;
        let min = s.owd.front().map_or(s.last_owd, |&(_, d)| d);
        let queue =
            u16::try_from((s.last_owd.saturating_sub(min).max(0)) / 100).unwrap_or(u16::MAX);
        let held = u16::try_from(now.saturating_sub(s.last_arrival).saturating_mul(10))
            .unwrap_or(u16::MAX);
        let body = ToT::Report(Report {
            highest: s
                .highest
                .map_or(0, |h| u32::try_from(h & u64::from(u32::MAX)).unwrap_or(0)),
            received: s.received,
            lost: s.lost,
            bytes: s.bytes,
            interval: u16::try_from(now.saturating_sub(s.since)).unwrap_or(u16::MAX),
            queue,
            echo: s.echo,
            held,
            last_frame: self.last_complete,
        });
        self.send(now, &body);
        let s = &mut self.stats;
        s.received = 0;
        s.lost = 0;
        s.bytes = 0;
        s.since = now;
        let k = now.saturating_sub(self.next_report) / REPORT_MS;
        self.next_report = self
            .next_report
            .saturating_add(k.saturating_add(1).saturating_mul(REPORT_MS));
    }

    fn wake(&self, now: u64) -> u64 {
        let mut at = u64::MAX;
        if self.first_dg.is_none() {
            at = at.min(self.next_punch);
            let from = if self.p.waiting {
                self.view_at
            } else {
                Some(self.start)
            };
            if let Some(f) = from {
                at = at.min(f.saturating_add(PUNCH_MAX_MS));
            }
        } else {
            at = at.min(self.next_report);
        }
        for p in self.partial.values() {
            at = at.min(p.first.saturating_add(ABANDON_MS));
            if p.asks < NACK_TRIES {
                let lost_at = p.last.saturating_add(NACK_LOST_MS);
                let spaced = p.asked_at.map_or(0, |t| {
                    t.saturating_add(self.rtt).saturating_add(NACK_MARGIN_MS)
                });
                at = at.min(
                    lost_at.max(spaced).max(
                        self.last_nack
                            .map_or(0, |t| t.saturating_add(NACK_EVERY_MS)),
                    ),
                );
            }
        }
        if let Some((until, _)) = self.held.front() {
            at = at.min(until.saturating_add(1));
        }
        if let Some(t) = self
            .group
            .as_ref()
            .filter(|g| !g.used && !g.acked && g.off_inst.is_some())
            .and_then(|g| g.first_at)
        {
            at = at.min(t.saturating_add(GROUP_LEARN_MS));
        }
        if self.broken && self.first_dg.is_some() {
            let first = if self.cause == reason::FIRST {
                self.first_video
                    .or(self.first_dg)
                    .map_or(now, |f| f.saturating_add(RECOVER_FIRST_MS))
            } else {
                now
            };
            let again = self
                .recover_at
                .map_or(0, |t| t.saturating_add(RECOVER_AGAIN_MS));
            at = at.min(first.max(again));
        }
        at.max(now)
    }
}
