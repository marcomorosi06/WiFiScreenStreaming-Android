// The media machine of T (crate::media_t) against up to four honest media
// machines of R (crate::media_r), over a network written by the stream of
// choices: the datagrams of T are delivered late, out of order or
// lost, those of R lost or held while a path is down; the records (CONFIG,
// AUDIO_PARAMS, AUDIO_ACK) in order, late; viewers that join and leave,
// configurations, rates, pairing windows, audio epochs, VIDEO_WANTED,
// round trips, estimates and PROBEs; the encoder answers every fixed
// instant, rarely with a frame too large; rare breakers send R datagrams
// that do not parse. With the multicast on (most runs), the group: GROUP,
// PATH and GROUP_ACK through the sessions, the datagrams of the group to
// every R (anyone on the LAN records them), revocations. Properties of every
// run:
//
//   N-1  T sends to a viewer only within 2 s of a valid datagram of
//        that viewer delivered to it;
//   N-2  every datagram of T to a viewer opens with the key of that viewer
//        and parses towards R, with D or the A of its epoch; a VIDEO of a
//        configuration whose CONFIG went to that viewer, an AUDIO of an
//        epoch announced to it;
//   N-3  the retransmissions and PROBEs of a viewer within its budget over
//        the last second, those of all within the common one; PROBE and
//        video within the maximum of the viewer; a fragment resent at most
//        twice to a viewer (section 25.5);
//   N-4  two keyframes asked at least 500 ms apart, but the first of a
//        configuration and the one after a frame too large;
//   N-5  no honest side closes the other: no BYE 4 of T to a viewer that
//        no breaker touched, no BYE 4 of an R;
//   N-6  no panic;
//   N-7  every GROUP gives an epoch never
//        used on the group before, so whoever enters decrypts nothing
//        recorded before; nothing goes on the group under an epoch that a
//        revoked viewer holds, also one revoked after it left, nor 2 s or
//        more after a normal exit under an epoch the viewer holds (27.7);
//   N-8  GROUP only to a viewer whose Init said it can join, with the
//        video and, if the group carries it, the audio;
//   N-9  every frame and audio frame given to a decoder has the bytes the
//        encoder made and the instants and position of the session of that
//        viewer, also from the group (section 27.8); an audio frame once;
//   N-10 (27.3) every GROUP has a key of the tags never given before,
//        and a next counter above every counter already used on its group.
//
// Behind the feature `fuzz-api` (and in the tests of the crate).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Fuzz entry point of the media machine of T. Not part of the API of the
//! protocol.

use alloc::boxed::Box;
use alloc::collections::{BTreeMap, BTreeSet, VecDeque};
use alloc::vec;
use alloc::vec::Vec;

use wfss_wire::ctl::{AudioParams, Config};
use wfss_wire::media::{self, GroupFrame, GroupHeader, ToR, flags};
use wfss_wire::video_build::{self, Shape};

use crate::consts::{
    GROUP_OLD_KEY_MS, GROUP_VIDEO_OVERHEAD, RETX_EXTRA_BPS, RETX_MIN_BPS, VIDEO_OVERHEAD,
};
use crate::datagram::UnicastRx;
use crate::fuzz::{Choices, Det};
use crate::media_r::{self, MediaRx, RxParams};
use crate::media_t::{
    Action, EncodedAudio, EncodedFrame, Event, KEY_MIN_MS, MediaTx, Slot, ViewerParams,
};

const STEPS: usize = 600;

/// What a run reached, for the coverage check of the unit test.
#[derive(Clone, Copy, Debug, Default)]
pub struct MediaTReached {
    /// Frames given to the decoders of the viewers.
    pub frames: u32,
    /// Audio frames given.
    pub audio: u32,
    /// Retransmissions of T.
    pub resent: u32,
    /// PROBEs of T.
    pub probes: u32,
    /// Keyframes made.
    pub keyframes: u32,
    /// Switches of the audio epoch.
    pub switches: u32,
    /// BYE 4 of T to a viewer touched by a breaker.
    pub bye4: u32,
    /// Datagrams of the group.
    pub group: u32,
    /// GROUP records.
    pub given: u32,
    /// PATH 1 sent.
    pub path1: u32,
    /// Frames given from the group (the viewer after PATH 1).
    pub group_frames: u32,
    /// Datagrams of the group under the key of a viewer that has left, in
    /// its 2 s.
    pub grace: u32,
}

/// A record of a session, in order.
enum Rec {
    Config(Config),
    Audio(AudioParams),
    Group(Box<[u8; media::GROUP_LEN]>),
    Path(u8),
}

/// Bytes over the last second, as the driver sees them.
#[derive(Default)]
struct Window(VecDeque<(u64, u64)>);

impl Window {
    fn add(&mut self, now: u64, n: u64) {
        self.0.push_back((now, n));
    }

    fn sum(&mut self, now: u64) -> u64 {
        while self.0.front().is_some_and(|&(t, _)| now >= t + 1000) {
            self.0.pop_front();
        }
        self.0.iter().map(|&(_, n)| n).sum()
    }
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "what the driver knows of each viewer"
)]
struct V {
    slot: Slot,
    i: u8,
    p: ViewerParams,
    r: MediaRx,
    rx: UnicastRx,
    up: bool,
    broken: bool,
    gone: bool,
    /// When it stopped being a member (a normal exit).
    out_at: Option<u64>,
    delivered: Option<u64>,
    configs: Vec<u8>,
    epochs: BTreeMap<u8, u16>,
    estimate: u64,
    video: Window,
    retx: Window,
    probe: Window,
    resends: BTreeMap<(u32, u16), u8>,
    records: VecDeque<Rec>,
    member: bool,
    group_in: bool,
    revoked: bool,
    held: BTreeSet<(u32, u32)>,
    dgs: BTreeMap<(u32, u32), u16>,
    audio_seen: BTreeSet<u64>,
}

struct Run<'a> {
    ch: Choices<'a>,
    t: MediaTx,
    vs: Vec<V>,
    now: u64,
    config: Config,
    keyed_config: Option<u8>,
    last_key: Option<u64>,
    exempt: bool,
    epoch: u8,
    audio: Option<AudioParams>,
    to_r: Vec<(usize, Vec<u8>)>,
    encoder: Window,
    retx_all: Window,
    next_i: u8,
    reached: MediaTReached,
    group_audio: bool,
    used: BTreeSet<(u32, u32)>,
    /// The keys of the tags given, and the highest counter of each group.
    tags: BTreeSet<[u8; 32]>,
    counters: BTreeMap<u32, u64>,
    /// The CONFIG of each configuration number that the encoder used.
    configs: BTreeMap<u8, Config>,
    to_g: Vec<(usize, Vec<u8>)>,
    apos: u64,
}

/// A frame of the encoder captured at `ms` for CONFIG `c`, of `len` bytes
/// (at least what its parameter sets need): valid before the decoder
/// (24.5), its slice bytes from `ms`.
fn frame_bytes(c: &Config, keyframe: bool, droppable: bool, ms: u64, len: usize) -> Vec<u8> {
    let shape = Shape {
        codec: c.codec,
        width: c.width,
        height: c.height,
        fps: c.fps,
        rotation: c.rotation,
    };
    let len = len.max(if keyframe { 64 } else { 8 });
    let mut v = vec![0u8; len];
    let n = video_build::frame(&mut v, &shape, keyframe, droppable, ms, len).unwrap_or(0);
    v.truncate(n);
    v
}

fn key(i: u8, dir: u8) -> [u8; 32] {
    [i.wrapping_mul(16).wrapping_add(dir).wrapping_add(1); 32]
}

fn params(epoch: u8, small: bool) -> AudioParams {
    if small {
        AudioParams {
            epoch,
            channels: 2,
            frame_ms: 10,
            bitrate: 128_000,
            a: 216,
            a_group: 348,
        }
    } else {
        AudioParams {
            epoch,
            channels: 2,
            frame_ms: 20,
            bitrate: 96_000,
            a: 296,
            a_group: 428,
        }
    }
}

impl<'a> Run<'a> {
    fn new(data: &'a [u8]) -> Self {
        let ch = Choices { data, at: 0 };
        let config = Config {
            configuration: 1,
            codec: 1,
            width: 640,
            height: 480,
            rotation: 0,
            fps: 30,
        };
        let mut r = Self {
            ch,
            t: MediaTx::new(),
            vs: Vec::new(),
            now: 0,
            config,
            keyed_config: None,
            last_key: None,
            exempt: true,
            epoch: 0,
            audio: None,
            to_r: Vec::new(),
            encoder: Window::default(),
            retx_all: Window::default(),
            next_i: 0,
            reached: MediaTReached::default(),
            group_audio: false,
            used: BTreeSet::new(),
            tags: BTreeSet::new(),
            counters: BTreeMap::new(),
            configs: BTreeMap::new(),
            to_g: Vec::new(),
            apos: 0,
        };
        if r.b8(4) != 0 {
            let family = if r.b8(2) == 0 { 4 } else { 6 };
            if let Ok(rng) = Det::new(b"media_t group") {
                let _ = r.t.enable_group(family, Box::new(rng));
            }
        }
        r.t_event(&Event::Config(config));
        r.t_event(&Event::Rate {
            fps: 30,
            rhythm: false,
        });
        r
    }

    fn b8(&mut self, n: u8) -> u8 {
        self.ch.byte() % n.max(1)
    }

    fn t_event(&mut self, ev: &Event<'_>) {
        if let Ok(acts) = self.t.handle(self.now, ev) {
            self.t_acts(acts);
        }
    }

    fn at(&self, slot: Slot) -> Option<usize> {
        self.vs.iter().position(|v| v.slot == slot && !v.gone)
    }

    fn join(&mut self) {
        let live = self.vs.iter().filter(|v| !v.gone).count();
        if live >= 4 || self.next_i >= 40 {
            return;
        }
        let i = self.next_i;
        self.next_i += 1;
        let d = if self.b8(3) == 0 { 576 } else { 1200 };
        let p = ViewerParams {
            d,
            video: self.b8(6) != 0,
            audio: self.b8(3) != 0,
            peer_index: 1000 + u32::from(i),
            own_index: 2000 + u32::from(i),
            from: 3000 + u64::from(i),
            origin: u64::from(self.ch.byte()) << 24,
            position_origin: u64::from(self.ch.byte()) << 30,
            max_bps: 1_000_000 + u64::from(self.ch.byte()) * 50_000,
            can_join: self.b8(4) != 0,
        };
        let Ok((slot, acts)) = self.t.add_viewer(p, &key(i, 1), &key(i, 2)) else {
            return;
        };
        let rp = RxParams {
            d: if p.video { d } else { 0 },
            resp_a: if p.audio {
                self.t.audio().map_or(0, |a| a.a)
            } else {
                0
            },
            waiting: false,
            own_index: p.peer_index,
            peer_index: p.own_index,
            origin: u64::from(i) << 40,
            can_join: p.can_join,
        };
        let up = self.b8(5) != 0;
        self.vs.push(V {
            slot,
            i,
            p,
            r: MediaRx::new(rp, &key(i, 1), &key(i, 2), self.now),
            rx: UnicastRx::new(&key(i, 1), p.peer_index),
            up,
            broken: false,
            gone: false,
            out_at: None,
            delivered: None,
            configs: Vec::new(),
            epochs: BTreeMap::new(),
            estimate: 0,
            video: Window::default(),
            retx: Window::default(),
            probe: Window::default(),
            resends: BTreeMap::new(),
            records: VecDeque::new(),
            member: false,
            group_in: false,
            revoked: false,
            held: BTreeSet::new(),
            dgs: BTreeMap::new(),
            audio_seen: BTreeSet::new(),
        });
        self.t_acts(acts);
    }

    fn t_acts(&mut self, acts: Vec<Action>) {
        // The encoder answers after the datagrams T sent before its frame,
        // as they leave in that order.
        let mut encode = None;
        for a in acts {
            match a {
                Action::Send { viewer, dg } => self.check_send(viewer, dg),
                Action::Config { viewer, config } => {
                    if let Some(k) = self.at(viewer)
                        && let Some(v) = self.vs.get_mut(k)
                    {
                        v.configs.push(config.configuration);
                        v.records.push_back(Rec::Config(config));
                    }
                }
                Action::AudioParams { viewer, params } => {
                    if let Some(k) = self.at(viewer)
                        && let Some(v) = self.vs.get_mut(k)
                    {
                        v.epochs.insert(params.epoch, params.a);
                        v.records.push_back(Rec::Audio(params));
                    }
                }
                Action::AudioEpoch(a) => {
                    self.audio = Some(a);
                    self.reached.switches += 1;
                }
                Action::Encode {
                    keyframe, extra, ..
                } => encode = Some((keyframe, extra)),
                Action::TooLarge => self.exempt = true,
                Action::Bye4(viewer) => {
                    let k = self.at(viewer);
                    let touched = k.and_then(|k| self.vs.get(k)).is_some_and(|v| v.broken);
                    assert!(touched, "N-5: BYE 4 of T to an honest viewer");
                    self.reached.bye4 += 1;
                    if let Some(k) = k {
                        self.leave(k);
                    }
                }
                Action::SendGroup(dg) => self.on_send_group(&dg),
                Action::Group { viewer, record } => self.on_group(viewer, record.bytes()),
                Action::Path { viewer, on } => {
                    if let Some(k) = self.at(viewer)
                        && let Some(v) = self.vs.get_mut(k)
                    {
                        v.records.push_back(Rec::Path(u8::from(on)));
                        v.group_in = on;
                        if on {
                            self.reached.path1 += 1;
                        } else {
                            v.member = false;
                            v.out_at.get_or_insert(self.now);
                        }
                    }
                }
                Action::Report { .. } | Action::Marked { .. } | Action::Wake { .. } => {}
            }
        }
        if let Some((keyframe, extra)) = encode {
            self.encode(keyframe, extra);
        }
    }

    fn on_group(&mut self, viewer: Slot, b: &[u8; media::GROUP_LEN]) {
        let parsed = GroupFrame::parse(b).map(|g| ((g.group, g.epoch), g.dg, *g.tag_key, g.next));
        assert!(parsed.is_ok(), "N-8: a GROUP that parses");
        let Ok((epoch, dg, tag, next)) = parsed else {
            return;
        };
        assert!(
            self.tags.insert(tag),
            "N-10: a key of the tags given twice (N-15)"
        );
        assert!(
            self.counters.get(&epoch.0).is_none_or(|&c| next > c),
            "N-10: GROUP with a counter already used on the group"
        );
        assert!(
            !self.used.contains(&epoch),
            "N-7: GROUP of an epoch already used on the group (G-2)"
        );
        let anyone = self.vs.iter().any(|v| !v.gone && v.member);
        if !anyone {
            // A new group: it carries the audio if T shares it now.
            self.group_audio = self.audio.is_some();
        }
        let audio = self.group_audio;
        let Some(k) = self.at(viewer) else {
            return;
        };
        let Some(v) = self.vs.get_mut(k) else {
            return;
        };
        if !v.member {
            assert!(
                v.p.can_join && v.p.video && (!audio || v.p.audio),
                "N-8: GROUP to a viewer that may not enter (G-3)"
            );
            v.member = true;
        }
        v.held.insert(epoch);
        v.dgs.insert(epoch, dg);
        self.reached.given += 1;
        v.records.push_back(Rec::Group(Box::new(*b)));
    }

    fn on_send_group(&mut self, dg: &[u8]) {
        let now = self.now;
        let header = GroupHeader::parse(dg);
        assert!(
            header.is_ok(),
            "N-7: a datagram of the group with its header"
        );
        let Ok(h) = header else {
            return;
        };
        let epoch = (h.group, h.epoch);
        self.used.insert(epoch);
        let top = self.counters.entry(h.group).or_insert(h.counter);
        *top = (*top).max(h.counter);
        self.reached.group += 1;
        for v in &self.vs {
            let held = v.held.contains(&epoch);
            assert!(
                !(v.revoked && held),
                "N-7: the group under an epoch of a revoked viewer (G-1)"
            );
            assert!(
                !(held && v.out_at.is_some_and(|t| now >= t + GROUP_OLD_KEY_MS)),
                "N-7: the group under the epoch of a viewer 2 s after its exit"
            );
            if held && v.out_at.is_some() {
                self.reached.grace += 1;
            }
        }
        let bytes = u64::try_from(dg.len()).unwrap_or(0);
        for (k, v) in self.vs.iter_mut().enumerate() {
            if v.gone {
                continue;
            }
            if v.group_in
                && v.dgs
                    .get(&epoch)
                    .is_some_and(|&d| usize::from(d) == dg.len())
            {
                v.video.add(now, bytes);
            }
            self.to_g.push((k, dg.to_vec()));
        }
    }

    fn check_send(&mut self, viewer: Slot, dg: Vec<u8>) {
        let now = self.now;
        let at = self.at(viewer);
        assert!(at.is_some(), "N-2: a datagram to a viewer not there");
        let Some(k) = at else {
            return;
        };
        let Some(view) = self.vs.get_mut(k) else {
            return;
        };
        assert!(
            view.delivered
                .is_some_and(|t| now.saturating_sub(t) <= 2000),
            "N-1: media without a valid datagram in the last 2 s"
        );
        let mut pt = vec![0u8; dg.len().saturating_sub(32)];
        assert!(
            view.rx.open(&dg, &mut pt).is_ok(),
            "N-2: the key of the viewer"
        );
        let size = usize::from(view.p.d);
        let frag = (dg.len() == size).then(|| size - VIDEO_OVERHEAD);
        let mut parsed = media::parse_to_r(&pt, frag);
        if parsed.is_err() && frag.is_some() {
            // A retransmission of a frame of the group, with its Fg.
            for &d in view.dgs.values() {
                let fg = usize::from(d).saturating_sub(GROUP_VIDEO_OVERHEAD);
                if media::parse_to_r(&pt, Some(fg)).is_ok() {
                    parsed = media::parse_to_r(&pt, Some(fg));
                    break;
                }
            }
        }
        assert!(parsed.is_ok(), "N-2: a datagram towards R");
        let bytes = u64::try_from(dg.len()).unwrap_or(0);
        match parsed.map(|p| p.1) {
            Ok(ToR::Video(video)) => {
                assert_eq!(dg.len(), size, "N-2: D");
                assert!(
                    view.configs.contains(&video.head.config),
                    "N-2: CONFIG first"
                );
                if video.head.flags & flags::RETRANSMISSION != 0 {
                    let count = view
                        .resends
                        .entry((video.head.frame, video.head.fragment))
                        .or_insert(0);
                    *count += 1;
                    assert!(*count <= 2, "N-3: a fragment resent at most twice");
                    self.retx(k, bytes, false);
                    self.reached.resent += 1;
                } else {
                    view.video.add(now, bytes);
                }
            }
            Ok(ToR::Audio(audio)) => {
                assert_eq!(
                    view.epochs.get(&audio.epoch).map(|&a| usize::from(a)),
                    Some(dg.len()),
                    "N-2: an epoch announced, its A"
                );
            }
            Ok(ToR::Probe) => {
                assert_eq!(dg.len(), size, "N-2: D");
                self.retx(k, bytes, true);
                self.reached.probes += 1;
            }
            Err(_) => {}
        }
        self.to_r.push((k, dg));
    }

    fn retx(&mut self, k: usize, n: u64, probe: bool) {
        let now = self.now;
        let common = self.encoder.sum(now) + RETX_EXTRA_BPS / 8;
        self.retx_all.add(now, n);
        assert!(self.retx_all.sum(now) <= common, "N-3: the common budget");
        let Some(v) = self.vs.get_mut(k) else {
            return;
        };
        v.retx.add(now, n);
        let cap = ((v.estimate / 2).max(RETX_MIN_BPS) / 8).min(v.video.sum(now));
        assert!(v.retx.sum(now) <= cap, "N-3: the budget of the viewer");
        if probe {
            v.probe.add(now, n);
            assert!(
                v.video.sum(now) + v.probe.sum(now) <= v.p.max_bps / 8,
                "N-3: PROBE and video within the maximum"
            );
        }
    }

    fn encode(&mut self, keyframe: bool, extra: bool) {
        if keyframe {
            let first = self.keyed_config != Some(self.config.configuration);
            if let Some(t) = self.last_key
                && !first
                && !self.exempt
            {
                assert!(
                    self.now >= t + KEY_MIN_MS,
                    "N-4: keyframes at least 500 ms apart"
                );
            }
            self.last_key = Some(self.now);
            self.exempt = false;
        }
        let big = self.b8(200) == 0;
        let len = if big {
            518 * 8192 + 1
        } else {
            1 + usize::from(self.ch.byte()) * (1 + usize::from(self.b8(30)))
        }
        .max(6);
        let data = frame_bytes(&self.config, keyframe, extra, self.now, len);
        let len = data.len();
        self.configs.insert(self.config.configuration, self.config);
        let skip = if extra { u16::from(self.ch.byte()) } else { 0 };
        let f = EncodedFrame {
            config: self.config.configuration,
            keyframe,
            droppable: extra,
            capture: self.now * 1000,
            data: &data,
            skip,
        };
        let res = self.t.handle(self.now, &Event::Frame(&f));
        assert!(res.is_ok(), "N-6: the encoder answered what T asked");
        if let Ok(acts) = res {
            let large = acts.contains(&Action::TooLarge);
            if !large {
                self.encoder.add(self.now, u64::try_from(len).unwrap_or(0));
                if keyframe {
                    self.keyed_config = Some(self.config.configuration);
                    self.reached.keyframes += 1;
                }
            }
            self.t_acts(acts);
        }
    }

    fn leave(&mut self, k: usize) {
        let Some(v) = self.vs.get_mut(k) else {
            return;
        };
        if v.gone {
            return;
        }
        v.gone = true;
        v.out_at.get_or_insert(self.now);
        v.member = false;
        v.group_in = false;
        let slot = v.slot;
        self.to_r.retain(|(x, _)| *x != k);
        self.to_g.retain(|(x, _)| *x != k);
        let acts = self.t.remove_viewer(self.now, slot);
        self.t_acts(acts);
    }

    /// A revocation (BYE 3 or 7): the key of the group stops at once.
    fn revoke(&mut self, k: usize) {
        let Some(v) = self.vs.get_mut(k) else {
            return;
        };
        v.revoked = true;
        v.member = false;
        v.group_in = false;
        let viewer = v.slot;
        self.t_event(&Event::Revoke(viewer));
        self.leave(k);
    }

    /// N-9: the bytes and the instants of a frame given to the decoder.
    fn check_frame(configs: &BTreeMap<u8, Config>, v: &V, f: &media_r::Frame) {
        let raw = f.head.capture.wrapping_sub(v.p.origin);
        let ms = raw / 1000;
        assert_eq!(raw % 1000, 0, "N-9: the capture instant of the session");
        let key = f.head.flags & flags::KEYFRAME != 0;
        let droppable = f.head.flags & flags::DROPPABLE != 0;
        let ok = configs
            .get(&f.head.config)
            .is_some_and(|c| frame_bytes(c, key, droppable, ms, f.data.len()) == f.data);
        assert!(ok, "N-9: the bytes of a frame");
    }

    fn r_acts(&mut self, k: usize, acts: Vec<media_r::Action>) {
        for a in acts {
            assert!(
                !matches!(a, media_r::Action::Bye4),
                "N-5: BYE 4 of an honest R"
            );
            let Some(v) = self.vs.get_mut(k) else {
                return;
            };
            if v.gone {
                return;
            }
            match a {
                media_r::Action::Send(dg) => {
                    if !v.up || self.ch.byte().is_multiple_of(12) {
                        continue;
                    }
                    v.delivered = Some(self.now);
                    let from = v.p.from;
                    let ev = Event::Datagram { from, dg: &dg[..] };
                    self.t_event(&ev);
                }
                media_r::Action::Frame(f) => {
                    Self::check_frame(&self.configs, v, &f);
                    self.reached.frames += 1;
                    if v.r.in_group() {
                        self.reached.group_frames += 1;
                    }
                    let n = f.data.len();
                    let now = self.now;
                    let out = v.r.handle(now, &media_r::Event::Decoded(n));
                    self.r_acts(k, out);
                }
                media_r::Action::Audio(a) => {
                    let pos = a.position.wrapping_sub(v.p.position_origin);
                    let cap = a.capture.wrapping_sub(v.p.origin);
                    assert_eq!(pos / 48 * 1000, cap, "N-9: the instants of an audio frame");
                    assert!(v.audio_seen.insert(pos), "N-9: an audio frame once");
                    self.reached.audio += 1;
                }
                media_r::Action::AudioAck(e) => {
                    let viewer = v.slot;
                    self.t_event(&Event::AudioAck { viewer, epoch: e });
                }
                media_r::Action::GroupAck { group, epoch } => {
                    let viewer = v.slot;
                    self.t_event(&Event::GroupAck {
                        viewer,
                        group,
                        epoch,
                    });
                }
                media_r::Action::Bye4
                | media_r::Action::Firewall
                | media_r::Action::JoinGroup(_)
                | media_r::Action::LeaveGroup
                | media_r::Action::Wake { .. } => {}
            }
        }
    }

    fn deliver_group(&mut self) {
        if self.to_g.is_empty() {
            return;
        }
        let i = usize::from(self.ch.byte()) % self.to_g.len();
        let (k, dg) = self.to_g.swap_remove(i);
        if self.b8(16) == 0 {
            return;
        }
        let now = self.now;
        let Some(v) = self.vs.get_mut(k) else {
            return;
        };
        let out = v.r.handle(now, &media_r::Event::GroupDatagram(&dg));
        self.r_acts(k, out);
    }

    fn deliver_to_r(&mut self) {
        if self.to_r.is_empty() {
            return;
        }
        let i = usize::from(self.ch.byte()) % self.to_r.len();
        let (k, dg) = self.to_r.swap_remove(i);
        if self.b8(10) == 0 {
            return;
        }
        let now = self.now;
        let Some(v) = self.vs.get_mut(k) else {
            return;
        };
        let out = v.r.handle(now, &media_r::Event::Datagram(&dg));
        self.r_acts(k, out);
    }

    fn record(&mut self) {
        let live: Vec<usize> = (0..self.vs.len())
            .filter(|&k| {
                self.vs
                    .get(k)
                    .is_some_and(|v| !v.gone && !v.records.is_empty())
            })
            .collect();
        let Some(&k) = live.get(usize::from(self.ch.byte()) % live.len().max(1)) else {
            return;
        };
        let now = self.now;
        let Some(v) = self.vs.get_mut(k) else {
            return;
        };
        let out = match v.records.pop_front() {
            Some(Rec::Config(c)) => v.r.handle(now, &media_r::Event::Config(c)),
            Some(Rec::Audio(a)) => v.r.handle(now, &media_r::Event::AudioParams(a)),
            Some(Rec::Group(b)) => v.r.handle(now, &media_r::Event::Group(&b)),
            Some(Rec::Path(x)) => v.r.handle(now, &media_r::Event::Path(x)),
            None => return,
        };
        self.r_acts(k, out);
    }

    fn pick(&mut self) -> Option<usize> {
        let live: Vec<usize> = (0..self.vs.len())
            .filter(|&k| self.vs.get(k).is_some_and(|v| !v.gone))
            .collect();
        live.get(usize::from(self.ch.byte()) % live.len().max(1))
            .copied()
    }

    fn tick(&mut self, ms: u64) {
        // What T sent arrives, in any order, some of it lost.
        while !self.to_r.is_empty() || !self.to_g.is_empty() {
            self.deliver_to_r();
            self.deliver_group();
        }
        self.now += ms;
        let acts = self.t.poll(self.now);
        self.t_acts(acts);
        for k in 0..self.vs.len() {
            let now = self.now;
            let Some(v) = self.vs.get_mut(k) else {
                continue;
            };
            if v.gone {
                continue;
            }
            let out = v.r.poll(now);
            self.r_acts(k, out);
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per kind of event")]
    fn step(&mut self) {
        match self.b8(24) {
            0..=5 => {
                let ms = 1 + u64::from(self.b8(30));
                self.tick(ms);
            }
            6..=8 => self.deliver_to_r(),
            9 | 10 => self.deliver_group(),
            11..=13 => self.record(),
            14 => self.join(),
            15 => {
                if self.b8(4) == 0
                    && let Some(k) = self.pick()
                {
                    if self.b8(3) == 0 {
                        self.revoke(k);
                    } else {
                        self.leave(k);
                    }
                }
            }
            16 => {
                if let Some(k) = self.pick()
                    && let Some(v) = self.vs.get_mut(k)
                {
                    v.up = !v.up;
                }
            }
            17 => {
                if self.b8(4) != 0 {
                    return;
                }
                // A new configuration (CONFIG at most every 2 s is the
                // business of the caller).
                let c = Config {
                    configuration: self.config.configuration.wrapping_add(1).max(1),
                    width: if self.b8(2) == 0 { 640 } else { 1280 },
                    height: if self.b8(2) == 0 { 480 } else { 720 },
                    ..self.config
                };
                self.config = c;
                self.t_event(&Event::Config(c));
            }
            18 => {
                // Audio: announce, or a frame of the epoch in use.
                if self.b8(3) == 0 {
                    self.epoch = self.epoch.wrapping_add(1);
                    let small = self.vs.iter().any(|v| !v.gone && v.p.d < 300) || self.b8(2) == 0;
                    let a = params(self.epoch, small);
                    self.t_event(&Event::Announce(a));
                } else if let Some(a) = self.audio {
                    let opus = vec![7u8; usize::from(a.a) - 56];
                    // Positions only grow, 10 ms a frame.
                    self.apos = self.apos.max(self.now * 48) + 480;
                    let f = EncodedAudio {
                        epoch: a.epoch,
                        position: self.apos,
                        capture: self.apos / 48 * 1000,
                        opus: &opus,
                    };
                    self.t_event(&Event::Audio(&f));
                }
            }
            19 => {
                if let Some(k) = self.pick()
                    && let Some(v) = self.vs.get(k)
                {
                    let viewer = v.slot;
                    let ev = match self.b8(5) {
                        0 => Event::VideoWanted {
                            viewer,
                            on: self.b8(2) == 0,
                        },
                        1 => Event::Rtt {
                            viewer,
                            ms: u64::from(self.ch.byte()),
                        },
                        2 => {
                            let bps = u64::from(self.ch.byte()) * 100_000;
                            if let Some(v) = self.vs.get_mut(k) {
                                v.estimate = bps;
                            }
                            Event::Estimate { viewer, bps }
                        }
                        3 => Event::Probe {
                            viewer,
                            bytes: u64::from(self.ch.byte()) * 1000,
                        },
                        _ => {
                            let now = self.now;
                            let out = self
                                .vs
                                .get_mut(k)
                                .map(|v| v.r.handle(now, &media_r::Event::DecoderError));
                            if let Some(out) = out {
                                self.r_acts(k, out);
                            }
                            return;
                        }
                    };
                    self.t_event(&ev);
                }
            }
            20 => {
                let rate = Event::Rate {
                    fps: 1 + u16::from(self.b8(60)),
                    rhythm: self.b8(2) == 0,
                };
                self.t_event(&rate);
            }
            21 => {
                let on = self.b8(2) == 0;
                self.t_event(&Event::Pairing(on));
            }
            22 => {
                let ms = 200 + u64::from(self.ch.byte()) * 8;
                self.tick(ms);
            }
            _ => self.breaker(),
        }
    }

    /// Rarely: a datagram with the key of a viewer that does not parse.
    fn breaker(&mut self) {
        if self.b8(32) != 0 {
            return;
        }
        let Some(k) = self.pick() else {
            return;
        };
        let Some(v) = self.vs.get_mut(k) else {
            return;
        };
        v.broken = true;
        // Far ahead of the counter of R.
        let mut tx = crate::datagram::UnicastTx::starting_at(&key(v.i, 2), v.p.own_index, 1 << 20);
        let mut pt = [0u8; media::TO_T_PLAIN];
        pt[0] = 0x7F;
        let mut dg = vec![0u8; media::TO_T_LEN];
        let _ = tx.seal(&pt, &mut dg);
        let from = v.p.from;
        self.t_event(&Event::Datagram { from, dg: &dg });
    }
}

/// Run the stream and return what it reached.
///
/// # Panics
///
/// When a property fails: that is the finding of the fuzzer.
#[must_use]
pub fn run(data: &[u8]) -> MediaTReached {
    let mut r = Run::new(data);
    r.join();
    let mut steps = 0;
    while r.ch.left() && steps < STEPS {
        r.step();
        steps += 1;
    }
    r.reached
}

/// The fuzz target.
///
/// # Panics
///
/// When a property fails: that is the finding of the fuzzer.
pub fn media_t(data: &[u8]) {
    let _ = run(data);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "test code")]
mod tests {
    use alloc::vec::Vec;

    use super::{MediaTReached, run};
    use wfas3_sys::tp;

    fn stream(i: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut j = 0u32;
        let mut d = [0u8; 32];
        while out.len() < 1500 {
            let mut m = [0u8; 15];
            m[..7].copy_from_slice(b"media_t");
            m[7..11].copy_from_slice(&i.to_be_bytes());
            m[11..].copy_from_slice(&j.to_be_bytes());
            tp::sha256(&m, &mut d).unwrap();
            out.extend_from_slice(&d);
            j += 1;
        }
        out
    }

    #[test]
    fn deterministic_media_t_streams() {
        let mut all = MediaTReached::default();
        for i in 0..200 {
            let r = run(&stream(i));
            all.frames += r.frames;
            all.audio += r.audio;
            all.resent += r.resent;
            all.probes += r.probes;
            all.keyframes += r.keyframes;
            all.switches += r.switches;
            all.bye4 += r.bye4;
            all.group += r.group;
            all.given += r.given;
            all.path1 += r.path1;
            all.group_frames += r.group_frames;
            all.grace += r.grace;
        }
        assert!(all.frames > 3000 && all.audio > 800, "{all:?}");
        assert!(all.resent > 200 && all.probes > 3000, "{all:?}");
        assert!(all.keyframes > 1000 && all.switches > 300, "{all:?}");
        assert!(all.bye4 > 30, "{all:?}");
        assert!(all.group > 20_000 && all.given > 300, "{all:?}");
        assert!(all.path1 > 60 && all.group_frames > 200, "{all:?}");
        assert!(all.grace > 0, "{all:?}");
    }
}
