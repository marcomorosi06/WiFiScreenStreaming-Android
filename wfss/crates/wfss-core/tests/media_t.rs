// Tests of the media machine of T (sections 23 to 26 of the
// specification), against the media machines of R of the
// crate (crate::media_r) and against an R written by hand: the consent and
// its return with a recovery, the fragments
// of each viewer, CONFIG before the frames, L_max, the fixed instants and
// the pairing window, the keyframes and their spacing, the recoveries of a
// viewer, NACK and the retransmissions, the budgets and
// PROBE, the REPORTs read, the audio epochs (with a viewer that never
// answers), BYE 4 and the rekey.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    clippy::panic,
    clippy::many_single_char_names,
    missing_docs,
    reason = "test code"
)]

mod common;

use std::cell::Cell;
use std::rc::Rc;

use common::TestRng;
use wfss_core::datagram::{GroupRx, UnicastRx, UnicastTx};
use wfss_core::media_r::{self, MediaRx, RxParams};
use wfss_core::media_t::{
    Action, EncodedAudio, EncodedFrame, Event, GROUP_JOIN_MS, MediaTx, Slot, ViewerParams,
};
use wfss_core::secret::Secret;
use wfss_core::session::MediaKeys;
use wfss_wire::ctl::{AudioParams, Config};
use wfss_wire::media::{self, GroupFrame, NackEntry, Recover, Report, ToR, ToT, flags};
use wfss_wire::video_build::{self, Shape};

const CONFIG: Config = Config {
    configuration: 1,
    codec: 1,
    width: 1280,
    height: 720,
    rotation: 0,
    fps: 30,
};
const DESCRIPTOR: [u8; 6] = [1, 0, 0x05, 0x00, 0x02, 0xD0];

fn key(i: u8, dir: u8) -> [u8; 32] {
    [i.wrapping_mul(16).wrapping_add(dir); 32]
}

fn vp(i: u8, d: u16) -> ViewerParams {
    ViewerParams {
        d,
        video: true,
        audio: true,
        peer_index: 100 + u32::from(i),
        own_index: 200 + u32::from(i),
        from: 1000 + u64::from(i),
        origin: 0x1111_0000 * u64::from(i + 1),
        position_origin: 0x2222_0000 * u64::from(i + 1),
        max_bps: 20_000_000,
        can_join: false,
    }
}

fn audio_params(epoch: u8, a: u16) -> AudioParams {
    // 128 kbit/s 10 ms: 216; 64 kbit/s 20 ms: 216 too; 96 kbit/s 20 ms: 296.
    let (bitrate, frame_ms) = match a {
        216 => (128_000, 10),
        296 => (96_000, 20),
        _ => (256_000, 20),
    };
    AudioParams {
        epoch,
        channels: 2,
        frame_ms,
        bitrate,
        a,
        a_group: a + 132,
    }
}

/// A frame of the test encoder for CONFIG, of `len` bytes as R takes it
/// (24.5 and 24.6): for a keyframe the descriptor, the parameter sets
/// and an IDR slice, otherwise one slice; its bytes from `seed`.
fn frame_data(keyframe: bool, droppable: bool, seed: u64, len: usize) -> Vec<u8> {
    let shape = Shape {
        codec: CONFIG.codec,
        width: CONFIG.width,
        height: CONFIG.height,
        fps: CONFIG.fps,
        rotation: CONFIG.rotation,
    };
    let len = len.max(if keyframe { 64 } else { 8 });
    let mut v = vec![0u8; len];
    let n = video_build::frame(&mut v, &shape, keyframe, droppable, seed, len).unwrap();
    v.truncate(n);
    v
}

/// Which datagrams of the group the network loses for each viewer.
type LoseGroup = Box<dyn FnMut(usize, &[u8]) -> bool>;

/// Which datagrams of T the network loses.
type Lose = Box<dyn FnMut(Slot, &[u8]) -> bool>;

/// A viewer as R: the media machine of the crate, with what it gave.
struct Viewer {
    slot: Slot,
    p: ViewerParams,
    r: MediaRx,
    frames: Vec<media_r::Frame>,
    audio: usize,
    /// The capture instant and the position of each audio frame given.
    audio_at: Vec<(u64, u64)>,
    bye4: bool,
    up: bool,
}

/// T with its viewers, the network and an encoder written by hand.
struct Net {
    t: MediaTx,
    vs: Vec<Viewer>,
    now: u64,
    size: usize,
    encoded: Vec<(bool, bool, bool)>,
    key_at: Vec<u64>,
    config: u8,
    lose: Lose,
    t_out: Vec<Action>,
    /// Datagrams of the group, with their instant: anyone records them.
    sent_group: Vec<(u64, Vec<u8>)>,
    /// GROUP records, per viewer, and when each went.
    groups: Vec<(Slot, [u8; media::GROUP_LEN])>,
    group_times: Vec<u64>,
    paths: Vec<(Slot, bool)>,
    path_at: Vec<(u64, Slot, bool)>,
    sent_uni: Vec<(u64, Slot, usize)>,
    can_join: bool,
    lose_group: LoseGroup,
    hold: bool,
    held_groups: Vec<(Slot, [u8; media::GROUP_LEN])>,
}

impl Net {
    fn new() -> Self {
        Self {
            t: MediaTx::new(),
            vs: Vec::new(),
            now: 0,
            size: 3000,
            encoded: Vec::new(),
            key_at: Vec::new(),
            config: 1,
            lose: Box::new(|_, _| false),
            t_out: Vec::new(),
            sent_group: Vec::new(),
            groups: Vec::new(),
            group_times: Vec::new(),
            paths: Vec::new(),
            path_at: Vec::new(),
            sent_uni: Vec::new(),
            can_join: false,
            lose_group: Box::new(|_, _| false),
            hold: false,
            held_groups: Vec::new(),
        }
    }

    /// Deliver the GROUP records held (of one viewer, or all).
    fn release(&mut self, only: Option<Slot>) {
        let held = core::mem::take(&mut self.held_groups);
        for (viewer, b) in held {
            if only.is_some_and(|s| s != viewer) {
                self.held_groups.push((viewer, b));
                continue;
            }
            let i = self.at(viewer);
            let now = self.now;
            let out = self.vs[i].r.handle(now, &media_r::Event::Group(&b));
            self.r_acts(i, out);
        }
    }

    /// The multicast on, IPv4.
    fn group_on(&mut self) {
        self.t
            .enable_group(4, Box::new(TestRng::new(b"media_t group")))
            .unwrap();
        self.can_join = true;
    }

    fn join(&mut self, i: u8, d: u16) -> Slot {
        self.join_as(i, d, true)
    }

    fn join_as(&mut self, i: u8, d: u16, up: bool) -> Slot {
        let p = ViewerParams {
            can_join: self.can_join,
            ..vp(i, d)
        };
        self.join_with(i, p, up)
    }

    fn join_with(&mut self, i: u8, p: ViewerParams, up: bool) -> Slot {
        let d = p.d;
        let (slot, acts) = self.t.add_viewer(p, &key(i, 1), &key(i, 2)).unwrap();
        let rp = RxParams {
            d,
            resp_a: self.t.audio().map_or(0, |a| a.a),
            waiting: false,
            own_index: p.peer_index,
            peer_index: p.own_index,
            origin: 0x3333 * u64::from(i),
            can_join: p.can_join,
        };
        let r = MediaRx::new(rp, &key(i, 1), &key(i, 2), self.now);
        self.vs.push(Viewer {
            slot,
            p,
            r,
            frames: Vec::new(),
            audio: 0,
            audio_at: Vec::new(),
            bye4: false,
            up,
        });
        self.t_acts(acts);
        slot
    }

    fn at(&self, slot: Slot) -> usize {
        self.vs.iter().position(|v| v.slot == slot).unwrap()
    }

    fn t_event(&mut self, ev: &Event<'_>) {
        let acts = self.t.handle(self.now, ev).unwrap();
        self.t_acts(acts);
    }

    fn t_acts(&mut self, acts: Vec<Action>) {
        for a in acts {
            match a {
                Action::Send { viewer, dg } => {
                    self.sent_uni.push((self.now, viewer, dg.len()));
                    if (self.lose)(viewer, &dg) {
                        continue;
                    }
                    let i = self.at(viewer);
                    let now = self.now;
                    let out = self.vs[i].r.handle(now, &media_r::Event::Datagram(&dg));
                    self.r_acts(i, out);
                }
                Action::Config { viewer, config } => {
                    let i = self.at(viewer);
                    let now = self.now;
                    let out = self.vs[i].r.handle(now, &media_r::Event::Config(config));
                    self.r_acts(i, out);
                }
                Action::AudioParams { viewer, params } => {
                    let i = self.at(viewer);
                    let now = self.now;
                    let out = self.vs[i]
                        .r
                        .handle(now, &media_r::Event::AudioParams(params));
                    self.r_acts(i, out);
                }
                Action::Encode {
                    keyframe,
                    still,
                    extra,
                } => {
                    self.encoded.push((keyframe, still, extra));
                    if keyframe {
                        self.key_at.push(self.now);
                    }
                    let data = frame_data(keyframe, extra, self.now, self.size);
                    let f = EncodedFrame {
                        config: self.config,
                        keyframe,
                        droppable: extra,
                        capture: self.now * 1000,
                        data: &data,
                        skip: 0,
                    };
                    let acts = self.t.handle(self.now, &Event::Frame(&f)).unwrap();
                    self.t_acts(acts);
                }
                Action::SendGroup(dg) => {
                    self.sent_group.push((self.now, dg.clone()));
                    for i in 0..self.vs.len() {
                        if (self.lose_group)(i, &dg) {
                            continue;
                        }
                        let now = self.now;
                        let out = self.vs[i]
                            .r
                            .handle(now, &media_r::Event::GroupDatagram(&dg));
                        self.r_acts(i, out);
                    }
                }
                Action::Group { viewer, record } => {
                    self.groups.push((viewer, *record.bytes()));
                    self.group_times.push(self.now);
                    if self.hold {
                        self.held_groups.push((viewer, *record.bytes()));
                        continue;
                    }
                    let i = self.at(viewer);
                    let now = self.now;
                    let out = self.vs[i]
                        .r
                        .handle(now, &media_r::Event::Group(record.bytes()));
                    self.r_acts(i, out);
                }
                Action::Path { viewer, on } => {
                    self.paths.push((viewer, on));
                    self.path_at.push((self.now, viewer, on));
                    let i = self.at(viewer);
                    let now = self.now;
                    let out = self.vs[i]
                        .r
                        .handle(now, &media_r::Event::Path(u8::from(on)));
                    self.r_acts(i, out);
                }
                other => self.t_out.push(other),
            }
        }
    }

    fn r_acts(&mut self, i: usize, acts: Vec<media_r::Action>) {
        for a in acts {
            match a {
                media_r::Action::Send(dg) => {
                    if !self.vs[i].up {
                        continue;
                    }
                    let from = self.vs[i].p.from;
                    let acts = self
                        .t
                        .handle(self.now, &Event::Datagram { from, dg: &dg[..] })
                        .unwrap();
                    self.t_acts(acts);
                }
                media_r::Action::Frame(f) => {
                    let n = f.data.len();
                    self.vs[i].frames.push(*f);
                    let now = self.now;
                    let out = self.vs[i].r.handle(now, &media_r::Event::Decoded(n));
                    self.r_acts(i, out);
                }
                media_r::Action::Audio(a) => {
                    self.vs[i].audio += 1;
                    self.vs[i].audio_at.push((a.capture, a.position));
                }
                media_r::Action::AudioAck(e) => {
                    let viewer = self.vs[i].slot;
                    let acts = self
                        .t
                        .handle(self.now, &Event::AudioAck { viewer, epoch: e })
                        .unwrap();
                    self.t_acts(acts);
                }
                media_r::Action::Bye4 => self.vs[i].bye4 = true,
                media_r::Action::GroupAck { group, epoch } => {
                    let viewer = self.vs[i].slot;
                    let acts = self
                        .t
                        .handle(
                            self.now,
                            &Event::GroupAck {
                                viewer,
                                group,
                                epoch,
                            },
                        )
                        .unwrap();
                    self.t_acts(acts);
                }
                media_r::Action::Firewall
                | media_r::Action::JoinGroup(_)
                | media_r::Action::LeaveGroup
                | media_r::Action::Wake { .. } => {}
            }
        }
    }

    /// Advance to `until` by steps of 1 ms, polling everybody.
    fn run(&mut self, until: u64) {
        while self.now < until {
            self.now += 1;
            let acts = self.t.poll(self.now);
            self.t_acts(acts);
            for i in 0..self.vs.len() {
                let now = self.now;
                let out = self.vs[i].r.poll(now);
                self.r_acts(i, out);
            }
        }
    }

    fn keyframes(&self) -> Vec<usize> {
        self.encoded
            .iter()
            .enumerate()
            .filter(|(_, e)| e.0)
            .map(|(i, _)| i)
            .collect()
    }

    fn taken(&mut self) -> Vec<Action> {
        core::mem::take(&mut self.t_out)
    }
}

fn started(n: usize) -> Net {
    let mut net = Net::new();
    net.t_event(&Event::Config(CONFIG));
    net.t_event(&Event::Rate {
        fps: 30,
        rhythm: false,
    });
    for i in 0..n {
        net.join(u8::try_from(i).unwrap(), 1200);
    }
    net
}

#[test]
fn media_only_with_the_consent_then_the_first_keyframe() {
    let mut net = started(0);
    // R is not yet heard: the encoder runs, nothing leaves for it.
    let s = net.join_as(0, 1200, false);
    net.run(300);
    assert_eq!(net.vs[0].slot, s);
    assert!(net.vs[0].frames.is_empty());
    assert!(!net.t.live(net.vs[0].slot, net.now));
    assert!(
        net.keyframes().is_empty(),
        "no keyframe for a viewer without consent"
    );
    // Its PUNCH arrives: the next fixed instant is a keyframe, then frames.
    net.vs[0].up = true;
    net.run(1000);
    let f = &net.vs[0].frames;
    assert!(f.len() > 15, "{}", f.len());
    assert!(f[0].head.flags & flags::KEYFRAME != 0);
    assert_eq!(f[0].data[..6], DESCRIPTOR);
    assert_eq!(net.keyframes().len(), 1);
    assert!(!net.vs[0].bye4);
}

#[test]
fn the_consent_lapses_after_2_s_and_comes_back_with_a_recovery() {
    let mut net = started(1);
    net.run(1000);
    let before = net.vs[0].frames.len();
    // The path goes down: R's datagrams do not reach T.
    net.vs[0].up = false;
    net.run(3000);
    let slot = net.vs[0].slot;
    assert!(!net.t.live(slot, 3000));
    let sent_late = net.vs[0].frames.len();
    net.run(4000);
    assert_eq!(
        net.vs[0].frames.len(),
        sent_late,
        "no media without consent"
    );
    assert!(sent_late > before);
    // Back: a keyframe, which counts as a recovery of that viewer.
    net.vs[0].up = true;
    net.run(5000);
    assert_eq!(net.keyframes().len(), 2);
    assert!(net.vs[0].frames.len() > sent_late + 10);
}

#[test]
fn each_viewer_its_fragments_and_its_origin() {
    let mut net = started(0);
    net.size = 5000;
    net.join(0, 1200);
    net.join(1, 576);
    net.run(500);
    let a = &net.vs[0].frames;
    let b = &net.vs[1].frames;
    assert!(a.len() > 5 && b.len() > 5);
    let common: Vec<u32> = a
        .iter()
        .map(|f| f.head.frame)
        .filter(|n| b.iter().any(|g| g.head.frame == *n))
        .collect();
    assert!(common.len() > 5, "one frame number for all");
    let fa = a.iter().find(|f| f.head.frame == common[1]).unwrap();
    let fb = b.iter().find(|f| f.head.frame == common[1]).unwrap();
    assert_eq!(fa.data, fb.data);
    // The capture instant with the origin of each session.
    assert_eq!(
        fa.head.capture.wrapping_sub(net.vs[0].p.origin),
        fb.head.capture.wrapping_sub(net.vs[1].p.origin)
    );
    assert_ne!(fa.head.capture, fb.head.capture);
}

#[test]
fn the_datagrams_of_a_frame_for_each_d() {
    let mut t = MediaTx::new();
    t.handle(0, &Event::Config(CONFIG)).unwrap();
    let mut hand = Vec::new();
    for (i, d) in [(0u8, 1200u16), (1, 576)] {
        let (slot, acts) = t.add_viewer(vp(i, d), &key(i, 1), &key(i, 2)).unwrap();
        assert!(acts.contains(&Action::Config {
            viewer: slot,
            config: CONFIG
        }));
        let mut tx = UnicastTx::new(&key(i, 2), 200 + u32::from(i));
        let pt = media::encode_to_t(0, &ToT::Punch).unwrap();
        let mut dg = [0u8; media::TO_T_LEN];
        tx.seal(&pt, &mut dg).unwrap();
        t.handle(
            1,
            &Event::Datagram {
                from: 1000 + u64::from(i),
                dg: &dg,
            },
        )
        .unwrap();
        hand.push((slot, UnicastRx::new(&key(i, 1), 100 + u32::from(i)), d));
    }
    let data = frame_data(true, false, 7, 5000);
    let f = EncodedFrame {
        config: 1,
        keyframe: true,
        droppable: false,
        capture: 42,
        data: &data,
        skip: 0,
    };
    let acts = t.handle(2, &Event::Frame(&f)).unwrap();
    for (slot, rx, d) in &mut hand {
        let dgs: Vec<&Vec<u8>> = acts
            .iter()
            .filter_map(|a| match a {
                Action::Send { viewer, dg } if viewer == slot => Some(dg),
                _ => None,
            })
            .collect();
        let frag = usize::from(*d) - 58;
        assert_eq!(dgs.len(), 5000usize.div_ceil(frag));
        let mut back = Vec::new();
        for (k, dg) in dgs.iter().enumerate() {
            assert_eq!(dg.len(), usize::from(*d));
            let mut pt = vec![0u8; usize::from(*d) - 32];
            assert_eq!(rx.open(dg, &mut pt).unwrap(), u64::try_from(k).unwrap());
            let (_, body) = media::parse_to_r(&pt, Some(frag)).unwrap();
            let ToR::Video(v) = body else { panic!() };
            assert_eq!(usize::from(v.head.fragment), k);
            assert_eq!(
                (v.head.frame, v.head.len, v.head.flags),
                (1, 5000, flags::KEYFRAME)
            );
            back.extend_from_slice(v.data);
        }
        assert_eq!(back, data);
    }
}

#[test]
fn config_before_the_frames_and_the_rules_of_a_frame() {
    let mut t = MediaTx::new();
    let data = frame_data(false, false, 1, 100);
    let key_data = frame_data(true, false, 1, 100);
    let drop_data = frame_data(false, true, 1, 100);
    let p = EncodedFrame {
        config: 1,
        keyframe: false,
        droppable: false,
        capture: 0,
        data: &data,
        skip: 0,
    };
    assert!(t.handle(0, &Event::Frame(&p)).is_err(), "no configuration");
    t.handle(0, &Event::Config(CONFIG)).unwrap();
    assert!(t.handle(0, &Event::Frame(&p)).is_err(), "a P-frame first");
    let k = EncodedFrame {
        keyframe: true,
        data: &key_data,
        ..p
    };
    assert!(
        t.handle(0, &Event::Frame(&EncodedFrame { config: 2, ..k }))
            .is_err()
    );
    assert!(
        t.handle(
            0,
            &Event::Frame(&EncodedFrame {
                droppable: true,
                ..k
            })
        )
        .is_err()
    );
    t.handle(0, &Event::Frame(&k)).unwrap();
    assert!(
        t.handle(0, &Event::Frame(&EncodedFrame { skip: 1, ..p }))
            .is_err()
    );
    t.handle(
        0,
        &Event::Frame(&EncodedFrame {
            skip: 1,
            droppable: true,
            data: &drop_data,
            ..p
        }),
    )
    .unwrap();
    // A new configuration: its CONFIG to every viewer with video, first.
    let (s, acts) = t.add_viewer(vp(0, 1200), &key(0, 1), &key(0, 2)).unwrap();
    assert_eq!(
        acts.iter()
            .filter(|a| matches!(a, Action::Config { .. }))
            .count(),
        1
    );
    let c2 = Config {
        configuration: 2,
        ..CONFIG
    };
    let acts = t.handle(1, &Event::Config(c2)).unwrap();
    assert!(acts.contains(&Action::Config {
        viewer: s,
        config: c2
    }));
    assert!(
        t.handle(1, &Event::Frame(&EncodedFrame { config: 2, ..p }))
            .is_err()
    );
}

#[test]
fn t_sends_no_frame_that_r_would_refuse_before_its_decoder() {
    // 24.5, section 24.6: T checks each frame of its encoder as R will.
    let mut t = MediaTx::new();
    t.handle(0, &Event::Config(CONFIG)).unwrap();
    let frame = |t: &mut MediaTx, keyframe: bool, droppable: bool, data: &[u8]| {
        t.handle(
            1,
            &Event::Frame(&EncodedFrame {
                config: 1,
                keyframe,
                droppable,
                capture: 0,
                data,
                skip: 0,
            }),
        )
    };
    let key = frame_data(true, false, 1, 500);
    // A descriptor that is not that of CONFIG.
    let mut rotated = key.clone();
    rotated[1] = 1;
    assert!(frame(&mut t, true, false, &rotated).is_err());
    // An SEI in a keyframe; then the keyframe as it should be.
    let mut sei = key.clone();
    sei.extend_from_slice(&[0, 0, 0, 1, 0x06, 0x05, 0x01, 0x80]);
    assert!(frame(&mut t, true, false, &sei).is_err());
    frame(&mut t, true, false, &key).unwrap();
    // After it: a P-frame with a delimiter; one marked droppable that is a
    // reference; the right ones.
    let p = frame_data(false, false, 2, 300);
    let mut aud = vec![0, 0, 0, 1, 0x09, 0xF0];
    aud.extend_from_slice(&p);
    assert!(frame(&mut t, false, false, &aud).is_err());
    assert!(frame(&mut t, false, true, &p).is_err());
    frame(&mut t, false, false, &p).unwrap();
    frame(&mut t, false, true, &frame_data(false, true, 3, 300)).unwrap();
}

#[test]
fn a_frame_above_l_max_is_not_sent_and_a_keyframe_comes_at_once() {
    let mut net = started(0);
    net.join(0, 576);
    net.run(700);
    let n = net.vs[0].frames.len();
    let keys = net.keyframes().len();
    // F = 518 with D = 576: L_max = 518 x 8192.
    let big = frame_data(false, false, 9, 518 * 8192 + 1);
    let f = EncodedFrame {
        config: 1,
        keyframe: false,
        droppable: false,
        capture: 0,
        data: &big,
        skip: 0,
    };
    let acts = net.t.handle(net.now, &Event::Frame(&f)).unwrap();
    assert!(acts.contains(&Action::TooLarge));
    assert!(!acts.iter().any(|a| matches!(a, Action::Send { .. })));
    net.run(net.now + 40);
    assert_eq!(
        net.keyframes().len(),
        keys + 1,
        "at once, within the spacing"
    );
    assert!(net.vs[0].frames.len() > n);
}

#[test]
fn the_fixed_instants_and_the_pairing_window() {
    let mut t = MediaTx::new();
    t.handle(0, &Event::Config(CONFIG)).unwrap();
    t.add_viewer(vp(0, 1200), &key(0, 1), &key(0, 2)).unwrap();
    let mut tx = UnicastTx::new(&key(0, 2), 200);
    let pt = media::encode_to_t(0, &ToT::Punch).unwrap();
    let mut dg = vec![0u8; media::TO_T_LEN];
    tx.seal(&pt, &mut dg).unwrap();
    t.handle(
        0,
        &Event::Datagram {
            from: 1000,
            dg: &dg,
        },
    )
    .unwrap();
    // The encoder answers every instant; what was asked, and when.
    let mut got: Vec<(u64, bool, bool, bool)> = Vec::new();
    let mut answer = |t: &mut MediaTx, now: u64, acts: Vec<Action>| {
        for a in acts {
            if let Action::Encode {
                keyframe,
                still,
                extra,
            } = a
            {
                got.push((now, keyframe, still, extra));
                let data = frame_data(keyframe, extra, now, 100);
                let f = EncodedFrame {
                    config: 1,
                    keyframe,
                    droppable: extra,
                    capture: 0,
                    data: &data,
                    skip: 0,
                };
                t.handle(now, &Event::Frame(&f)).unwrap();
            }
        }
    };
    let acts = t
        .handle(
            0,
            &Event::Rate {
                fps: 30,
                rhythm: false,
            },
        )
        .unwrap();
    answer(&mut t, 0, acts);
    for now in 1..=200 {
        let acts = t.poll(now);
        answer(&mut t, now, acts);
    }
    // Keep the consent.
    tx.seal(&pt, &mut dg).unwrap();
    t.handle(
        900,
        &Event::Datagram {
            from: 1000,
            dg: &dg,
        },
    )
    .unwrap();
    // 4 fps with bit 2: a frame every 100 ms at least, the extra
    // ones marked; 24.4: still frames while a pairing window is open.
    let acts = t.handle(1000, &Event::Pairing(true)).unwrap();
    answer(&mut t, 1000, acts);
    let acts = t
        .handle(
            1000,
            &Event::Rate {
                fps: 4,
                rhythm: true,
            },
        )
        .unwrap();
    answer(&mut t, 1000, acts);
    for now in 1001..=1600 {
        let acts = t.poll(now);
        answer(&mut t, now, acts);
    }
    let first: Vec<u64> = got.iter().filter(|x| x.0 <= 200).map(|x| x.0).collect();
    assert_eq!(first, vec![0, 33, 66, 100, 133, 166, 200]);
    assert!(got[0].1, "the first frame of a configuration is a keyframe");
    assert!(got[1..].iter().all(|x| !x.1));
    let late: Vec<&(u64, bool, bool, bool)> = got.iter().filter(|x| x.0 >= 1000).collect();
    let times: Vec<u64> = late.iter().map(|x| x.0).collect();
    assert_eq!(times, vec![1000, 1100, 1200, 1250, 1350, 1450, 1500, 1600]);
    let extra: Vec<bool> = late.iter().map(|x| x.3).collect();
    assert_eq!(
        extra,
        vec![false, true, true, false, true, true, false, true]
    );
    assert!(late.iter().all(|x| x.2), "still");
    assert!(got.iter().filter(|x| x.0 < 1000).all(|x| !x.2));
}

fn recover_dg(tx: &mut UnicastTx, last_good: u32) -> Vec<u8> {
    let body = ToT::Recover(Recover {
        config: 1,
        reason: 1,
        last_good,
    });
    let pt = media::encode_to_t(0, &body).unwrap();
    let mut dg = vec![0u8; media::TO_T_LEN];
    tx.seal(&pt, &mut dg).unwrap();
    dg
}

/// T with one viewer played by hand, live, past its first keyframe.
struct Hand {
    t: MediaTx,
    s: Slot,
    tx: UnicastTx,
    rx: UnicastRx,
    now: u64,
    keys: Vec<u64>,
    frames: u32,
    size: usize,
}

impl Hand {
    fn new() -> Self {
        Self::with(vp(0, 1200), 2000)
    }

    fn with(p: ViewerParams, size: usize) -> Self {
        let mut t = MediaTx::new();
        t.handle(0, &Event::Config(CONFIG)).unwrap();
        let (s, _) = t.add_viewer(p, &key(0, 1), &key(0, 2)).unwrap();
        t.handle(
            0,
            &Event::Rate {
                fps: 50,
                rhythm: false,
            },
        )
        .unwrap();
        let mut h = Self {
            t,
            s,
            tx: UnicastTx::new(&key(0, 2), 200),
            rx: UnicastRx::new(&key(0, 1), 100),
            now: 0,
            keys: Vec::new(),
            frames: 0,
            size,
        };
        h.send(&ToT::Punch);
        h.run(100);
        assert_eq!(h.keys, vec![20]);
        h
    }

    fn send(&mut self, body: &ToT) -> Vec<Action> {
        let pt = media::encode_to_t(0, body).unwrap();
        let mut dg = vec![0u8; media::TO_T_LEN];
        self.tx.seal(&pt, &mut dg).unwrap();
        let acts = self
            .t
            .handle(
                self.now,
                &Event::Datagram {
                    from: 1000,
                    dg: &dg,
                },
            )
            .unwrap();
        self.answer(acts)
    }

    fn answer(&mut self, acts: Vec<Action>) -> Vec<Action> {
        let mut rest = Vec::new();
        for a in acts {
            if let Action::Encode { keyframe, .. } = a {
                let data = frame_data(keyframe, false, self.now, self.size);
                if keyframe {
                    self.keys.push(self.now);
                }
                self.frames += 1;
                let f = EncodedFrame {
                    config: 1,
                    keyframe,
                    droppable: false,
                    capture: 0,
                    data: &data,
                    skip: 0,
                };
                let more = self.t.handle(self.now, &Event::Frame(&f)).unwrap();
                rest.extend(self.answer(more));
            } else {
                rest.push(a);
            }
        }
        rest
    }

    /// Keep the consent with a PUNCH every 50 ms.
    fn run(&mut self, until: u64) -> Vec<Action> {
        let mut out = Vec::new();
        while self.now < until {
            self.now += 1;
            if self.now.is_multiple_of(50) {
                out.extend(self.send(&ToT::Punch));
            }
            let acts = self.t.poll(self.now);
            out.extend(self.answer(acts));
        }
        out
    }

    fn recover(&mut self, last_good: u32) -> Vec<Action> {
        let dg = recover_dg(&mut self.tx, last_good);
        let acts = self
            .t
            .handle(
                self.now,
                &Event::Datagram {
                    from: 1000,
                    dg: &dg,
                },
            )
            .unwrap();
        self.answer(acts)
    }

    fn resent(&mut self, acts: &[Action]) -> Vec<(u32, u16)> {
        let mut out = Vec::new();
        for a in acts {
            if let Action::Send { dg, .. } = a {
                let mut pt = vec![0u8; dg.len() - 32];
                self.rx.open(dg, &mut pt).unwrap();
                if let Ok((_, ToR::Video(v))) = media::parse_to_r(&pt, Some(1142))
                    && v.head.flags & flags::RETRANSMISSION != 0
                {
                    out.push((v.head.frame, v.head.fragment));
                }
            }
        }
        out
    }
}

#[test]
fn keyframes_one_for_all_with_their_spacing() {
    let mut h = Hand::new();
    // Recoveries asked all the time: keyframes at 0.5 s, then 1 s, then
    // every 2 s (section 23.2).
    for _ in 0..100 {
        let n = h.now + 50;
        h.run(n);
        h.recover(u32::MAX);
    }
    let gaps: Vec<u64> = h.keys.windows(2).map(|w| w[1] - w[0]).collect();
    assert!(gaps.len() >= 3);
    assert!((500..520).contains(&gaps[0]), "{gaps:?}");
    assert!((1000..1020).contains(&gaps[1]), "{gaps:?}");
    assert!(
        gaps[2..].iter().all(|g| (2000..2020).contains(g)),
        "{gaps:?}"
    );
    // After more than 2 s without one, 0.5 s again: first make the
    // spacing grow (keyframes at 20, 520 and 1520), then wait.
    let mut h = Hand::new();
    for at in [100, 600, 1100] {
        h.run(at);
        h.recover(u32::MAX);
    }
    h.run(6000);
    h.recover(u32::MAX);
    h.run(6100);
    h.recover(u32::MAX);
    h.run(7000);
    let gaps: Vec<u64> = h.keys.windows(2).map(|w| w[1] - w[0]).collect();
    // The ask at 1100 waits with the one of 600 (the same recovery).
    assert_eq!(gaps.len(), 4, "{gaps:?}");
    assert!((1000..1020).contains(&gaps[1]), "{gaps:?}");
    assert!(gaps[2] > 2000, "{gaps:?}");
    assert!((500..520).contains(&gaps[3]), "{gaps:?}");
}

#[test]
fn a_recover_repeated_while_the_keyframe_travels_is_one_recovery() {
    let mut h = Hand::new();
    // R lost frame 3 and asks; T makes a keyframe (frame n).
    h.run(1000);
    h.recover(3);
    h.run(1100);
    assert_eq!(h.keys.len(), 2);
    // Its RECOVERs at 500 ms, still without the keyframe: the same one.
    h.run(1500);
    h.recover(3);
    h.run(2600);
    assert_eq!(h.keys.len(), 2);
    // 1 s after the keyframe, still asking: a new recovery.
    h.recover(3);
    h.run(2700);
    assert_eq!(h.keys.len(), 3);
    // R had the keyframe and asks again: new at once.
    h.run(5000);
    h.recover(u32::MAX);
    h.run(5100);
    assert_eq!(h.keys.len(), 4);
}

#[test]
fn a_viewer_with_more_than_10_recoveries_in_60_s() {
    let mut net = started(2);
    net.run(1000);
    let a = net.vs[0].slot;
    let b = net.vs[1].slot;
    // The decoder of viewer 0 fails every 100 ms: after every keyframe it
    // asks again (RECOVER 2).
    let mut marked_at = None;
    while net.now < 40_000 {
        let n = net.now + 100;
        net.run(n);
        let now = net.now;
        let out = net.vs[0].r.handle(now, &media_r::Event::DecoderError);
        net.r_acts(0, out);
        for x in net.taken() {
            if x == (Action::Marked {
                viewer: a,
                on: true,
            }) {
                marked_at.get_or_insert(net.now);
            }
        }
    }
    let marked_at = marked_at.unwrap();
    assert!(net.t.marked(a) && !net.t.marked(b));
    let before = net.key_at.iter().filter(|&&t| t <= marked_at).count();
    // 1 at the entry, then 10 recoveries; the 11th marks it and is the
    // first served at most every 5 s.
    assert_eq!(before, 11, "{:?}", net.key_at);
    // From the mark on, at most one keyframe every 5 s.
    let late: Vec<u64> = net
        .key_at
        .iter()
        .copied()
        .filter(|&t| t > marked_at)
        .collect();
    assert!(late.len() >= 4, "{late:?}");
    assert!(late.windows(2).all(|w| w[1] - w[0] >= 5000), "{late:?}");
    // The other viewer does not feel it: its own recovery is served within
    // the spacing, not after 5 s.
    let last = *net.key_at.last().unwrap();
    net.run(last + 600);
    let x = net.now;
    let out = net.vs[1].r.handle(x, &media_r::Event::DecoderError);
    net.r_acts(1, out);
    net.run(x + 2100);
    assert!(
        net.key_at.iter().any(|&t| t > x && t <= x + 2100),
        "{:?}",
        net.key_at
    );
}

#[test]
fn nack_and_the_retransmissions() {
    let mut h = Hand::new();
    h.t.handle(
        h.now,
        &Event::Rtt {
            viewer: h.s,
            ms: 40,
        },
    )
    .unwrap();
    h.t.handle(
        h.now,
        &Event::Estimate {
            viewer: h.s,
            bps: 10_000_000,
        },
    )
    .unwrap();
    h.run(200);
    // Frame 4 (2000 bytes, two fragments) was sent at 80 ms.
    let nack = |entries: &[NackEntry]| ToT::Nack(media::Nack::new(entries).unwrap());
    let e = |frame, first, count| NackEntry {
        frame,
        first,
        count,
    };
    let acts = h.send(&nack(&[e(4, 0, 0xFFFF), e(4, 1, 1)]));
    let got = h.resent(&acts);
    assert_eq!(
        got,
        vec![(4, 0), (4, 1)],
        "FFFF to the end; the second ask of 1 too soon"
    );
    // Not again within half a round trip (20 ms).
    let acts = h.send(&nack(&[e(4, 0, 2)]));
    assert!(h.resent(&acts).is_empty());
    h.run(221);
    let acts = h.send(&nack(&[e(4, 0, 2)]));
    assert_eq!(h.resent(&acts), vec![(4, 0), (4, 1)]);
    // At most twice.
    h.run(260);
    let acts = h.send(&nack(&[e(4, 0, 2)]));
    assert!(h.resent(&acts).is_empty());
    // A fragment beyond the frame, a frame not sent, a frame gone.
    let acts = h.send(&nack(&[e(5, 5, 3), e(900, 0, 1)]));
    assert!(h.resent(&acts).is_empty());
    h.run(700);
    let acts = h.send(&nack(&[e(6, 0, 1)]));
    assert!(
        h.resent(&acts).is_empty(),
        "frame 6 left 500 ms after it was sent"
    );
    // The last frame went out within half a round trip: the one before.
    let n = h.frames - 1;
    let acts = h.send(&nack(&[e(n, 0, 1)]));
    assert_eq!(h.resent(&acts), vec![(n, 0)]);
}

#[test]
fn at_most_1024_nack_entries_kept() {
    let mut h = Hand::with(vp(0, 1200), 5000);
    h.run(1000);
    // The first NACK spends the budget of the viewer (52 datagrams); the
    // entries of the next ones wait, at most 1024.
    let entries: Vec<NackEntry> = (3..27)
        .map(|i| NackEntry {
            frame: h.frames - i,
            first: 0,
            count: 0xFFFF,
        })
        .collect();
    h.send(&ToT::Nack(media::Nack::new(&entries).unwrap()));
    let one: Vec<NackEntry> = (0..27)
        .map(|i| NackEntry {
            frame: h.frames - 3,
            first: 4,
            count: 1 + i,
        })
        .collect();
    let nack = ToT::Nack(media::Nack::new(&one).unwrap());
    for _ in 0..40 {
        let acts = h.send(&nack);
        assert!(h.resent(&acts).is_empty());
    }
    assert_eq!(h.t.wants(h.s), 1024);
}

#[test]
fn the_budget_of_a_viewer() {
    // Half its estimate, at least 500 kbit/s, never above the video sent
    // for it in the last second. Frames of 44 fragments, so that the
    // pace of the common budget (100 ms of 2.5 MB/s) does not count here.
    let mut h = Hand::with(vp(0, 1200), 44 * 1142);
    h.run(1000);
    let s = h.s;
    // The frames kept, all their fragments, but the last three, sent within
    // half a round trip.
    let entries: Vec<NackEntry> = (3..27)
        .map(|i| NackEntry {
            frame: h.frames - i,
            first: 0,
            count: 0xFFFF,
        })
        .collect();
    let acts = h.send(&ToT::Nack(media::Nack::new(&entries).unwrap()));
    // 500 kbit/s = 62,500 bytes: 52 datagrams of 1200.
    assert_eq!(h.resent(&acts).len(), 52);
    // Half of 1 Mbit/s is still the minimum.
    let acts =
        h.t.handle(
            h.now,
            &Event::Estimate {
                viewer: s,
                bps: 1_000_000,
            },
        )
        .unwrap();
    assert!(h.resent(&acts).is_empty());
    // Half of 2 Mbit/s: 125,000 bytes, 104 datagrams in the second.
    let acts =
        h.t.handle(
            h.now,
            &Event::Estimate {
                viewer: s,
                bps: 2_000_000,
            },
        )
        .unwrap();
    assert_eq!(h.resent(&acts).len(), 52);
    // Never above the video of the last second: a viewer that no longer
    // wants video has no budget once its video has left the second.
    h.t.handle(
        h.now,
        &Event::VideoWanted {
            viewer: s,
            on: false,
        },
    )
    .unwrap();
    h.t.handle(
        h.now,
        &Event::Estimate {
            viewer: s,
            bps: 100_000_000,
        },
    )
    .unwrap();
    h.run(2100);
    let acts =
        h.t.handle(
            h.now,
            &Event::Probe {
                viewer: s,
                bytes: 100_000,
            },
        )
        .unwrap();
    assert!(!acts.iter().any(|a| matches!(a, Action::Send { .. })));
}

#[test]
fn the_common_budget_is_divided_among_who_asks() {
    // Two viewers ask every fragment again every 10 ms; a third asks
    // two fragments every 50 ms, far less than its part, and gets them.
    let mut r = Room::new(3, 5000);
    r.run(1000);
    for s in r.slots.clone() {
        r.t.handle(
            r.now,
            &Event::Estimate {
                viewer: s,
                bps: 100_000_000,
            },
        )
        .unwrap();
    }
    let mut asked = 0;
    let mut window: Vec<(u64, usize)> = Vec::new();
    while r.now < 4000 {
        let n = r.now + 10;
        let acts = r.run(n);
        window.extend(acts.iter().filter(|x| x.1 == usize::MAX).map(|x| (x.0, 1)));
        for i in [0usize, 2] {
            let entries: Vec<NackEntry> = (3..25)
                .map(|k| NackEntry {
                    frame: r.frames - k,
                    first: 0,
                    count: 0xFFFF,
                })
                .collect();
            r.nack(i, &entries);
        }
        if r.now.is_multiple_of(50) {
            asked += 2;
            r.nack(
                1,
                &[NackEntry {
                    frame: r.frames - 3,
                    first: 1,
                    count: 2,
                }],
            );
        }
    }
    let got = r.resent[1];
    assert!(
        got * 10 >= asked * 9,
        "{got} of {asked}, the others {:?}",
        r.resent
    );
    // The common budget: the encoder (250,000 bytes a second) plus 62,500,
    // 260 datagrams of 1200 a second at most, for all.
    let total: usize = r.resent.iter().sum();
    assert!(total <= 260 * 3 + 30, "{total}");
    assert!(r.resent[0] > 100 && r.resent[2] > 100);
}

/// T with viewers played by hand, live, with frames of `size` bytes at
/// 50 fps.
struct Room {
    t: MediaTx,
    txs: Vec<UnicastTx>,
    rxs: Vec<UnicastRx>,
    slots: Vec<Slot>,
    now: u64,
    frames: u32,
    size: usize,
    resent: Vec<usize>,
}

impl Room {
    fn new(n: u8, size: usize) -> Self {
        let mut t = MediaTx::new();
        t.handle(0, &Event::Config(CONFIG)).unwrap();
        let mut slots = Vec::new();
        for i in 0..n {
            slots.push(t.add_viewer(vp(i, 1200), &key(i, 1), &key(i, 2)).unwrap().0);
        }
        let mut r = Self {
            t,
            txs: (0..n)
                .map(|i| UnicastTx::new(&key(i, 2), 200 + u32::from(i)))
                .collect(),
            rxs: (0..n)
                .map(|i| UnicastRx::new(&key(i, 1), 100 + u32::from(i)))
                .collect(),
            slots,
            now: 0,
            frames: 0,
            size,
            resent: vec![0; usize::from(n)],
        };
        for i in 0..usize::from(n) {
            r.send(i, &ToT::Punch);
        }
        let acts =
            r.t.handle(
                0,
                &Event::Rate {
                    fps: 50,
                    rhythm: false,
                },
            )
            .unwrap();
        r.answer(acts);
        r
    }

    fn send(&mut self, i: usize, body: &ToT) {
        let pt = media::encode_to_t(0, body).unwrap();
        let mut dg = vec![0u8; media::TO_T_LEN];
        self.txs[i].seal(&pt, &mut dg).unwrap();
        let from = 1000 + u64::try_from(i).unwrap();
        let acts = self
            .t
            .handle(self.now, &Event::Datagram { from, dg: &dg })
            .unwrap();
        self.answer(acts);
    }

    fn nack(&mut self, i: usize, entries: &[NackEntry]) {
        self.send(i, &ToT::Nack(media::Nack::new(entries).unwrap()));
    }

    /// The retransmissions of the actions, counted per viewer; returns
    /// their instants (with `usize::MAX`).
    fn answer(&mut self, acts: Vec<Action>) -> Vec<(u64, usize)> {
        let mut out = Vec::new();
        for a in acts {
            match a {
                Action::Encode { keyframe, .. } => {
                    let data = frame_data(keyframe, false, self.now, self.size);
                    self.frames += 1;
                    let f = EncodedFrame {
                        config: 1,
                        keyframe,
                        droppable: false,
                        capture: 0,
                        data: &data,
                        skip: 0,
                    };
                    let more = self.t.handle(self.now, &Event::Frame(&f)).unwrap();
                    out.extend(self.answer(more));
                }
                Action::Send { viewer, dg } => {
                    let i = self.slots.iter().position(|s| *s == viewer).unwrap();
                    let mut pt = vec![0u8; dg.len() - 32];
                    self.rxs[i].open(&dg, &mut pt).unwrap();
                    if let Ok((_, ToR::Video(v))) = media::parse_to_r(&pt, Some(1142))
                        && v.head.flags & flags::RETRANSMISSION != 0
                    {
                        self.resent[i] += 1;
                        out.push((self.now, usize::MAX));
                    }
                }
                _ => {}
            }
        }
        out
    }

    fn run(&mut self, until: u64) -> Vec<(u64, usize)> {
        let mut out = Vec::new();
        while self.now < until {
            self.now += 1;
            if self.now.is_multiple_of(50) {
                for i in 0..self.slots.len() {
                    self.send(i, &ToT::Punch);
                }
            }
            let acts = self.t.poll(self.now);
            out.extend(self.answer(acts));
        }
        out
    }
}

#[test]
fn probe_in_the_budget_and_under_the_maximum() {
    // Frames of one datagram at 50 fps: 60,000 bytes of video in a second.
    let probes = |p: ViewerParams| {
        let mut h = Hand::with(p, 1000);
        h.run(1000);
        let s = h.s;
        h.t.handle(
            h.now,
            &Event::Estimate {
                viewer: s,
                bps: 100_000_000,
            },
        )
        .unwrap();
        let mut acts =
            h.t.handle(
                h.now,
                &Event::Probe {
                    viewer: s,
                    bytes: 1_000_000,
                },
            )
            .unwrap();
        acts.extend(h.run(1999));
        // The video datagrams of the frames are counted apart: PROBE has
        // the type 3.
        let mut n = 0;
        for a in &acts {
            if let Action::Send { dg, .. } = a {
                let mut pt = vec![0u8; dg.len() - 32];
                h.rx.open(dg, &mut pt).unwrap();
                if matches!(media::parse_to_r(&pt, Some(1142)), Ok((_, ToR::Probe))) {
                    n += 1;
                }
            }
        }
        n
    };
    assert_eq!(
        probes(vp(0, 1200)),
        50,
        "the budget: the video of the last second"
    );
    // With a maximum of 800 kbit/s (100,000 bytes), video and PROBE
    // together: (100,000 - 60,000) / 1200, one more when a frame has just
    // left the second of the video.
    let mut p = vp(0, 1200);
    p.max_bps = 800_000;
    assert!((33..=34).contains(&probes(p)));
    // A viewer without the consent gets no PROBE.
    let mut h = Hand::new();
    let (s2, _) = h.t.add_viewer(vp(1, 1200), &key(1, 1), &key(1, 2)).unwrap();
    let acts =
        h.t.handle(
            h.now,
            &Event::Probe {
                viewer: s2,
                bytes: 100_000,
            },
        )
        .unwrap();
    assert!(
        !acts
            .iter()
            .any(|a| matches!(a, Action::Send { viewer, .. } if *viewer == s2))
    );
}

#[test]
fn at_most_8_reports_read_every_100_ms() {
    let mut h = Hand::new();
    let rep = Report {
        highest: 1,
        received: 1,
        lost: 0,
        bytes: 1200,
        interval: 50,
        queue: 0,
        echo: 0,
        held: 0,
        last_frame: 0,
    };
    let mut read = 0;
    for _ in 0..12 {
        let acts = h.send(&ToT::Report(rep));
        read += acts
            .iter()
            .filter(|a| matches!(a, Action::Report { .. }))
            .count();
    }
    assert_eq!(read, 8);
    h.run(h.now + 100);
    let acts = h.send(&ToT::Report(rep));
    assert_eq!(
        acts.iter()
            .filter(|a| matches!(a, Action::Report { .. }))
            .count(),
        1
    );
    // The round trip of the media: our instant minus the echo and the time
    // held.
    let here = u32::try_from((h.now * 1000 + vp(0, 1200).origin) & 0xFFFF_FFFF).unwrap();
    let r = Report {
        echo: here.wrapping_sub(30_000),
        held: 100,
        ..rep
    };
    let acts = h.send(&ToT::Report(r));
    assert!(acts.iter().any(|a| matches!(
        a,
        Action::Report {
            rtt_us: Some(20_000),
            ..
        }
    )));
}

#[test]
fn the_audio_epochs() {
    let mut net = started(0);
    net.join(0, 1200);
    net.join(1, 1200);
    // The third never answers AUDIO_PARAMS (viewer 3 of WFSSMedia).
    let lazy = net.join(2, 1200);
    net.run(200);
    let acts = net
        .t
        .handle(net.now, &Event::Announce(audio_params(0, 216)))
        .unwrap();
    assert!(
        acts.contains(&Action::AudioEpoch(audio_params(0, 216))),
        "the first at once"
    );
    net.t_acts(acts);
    let send_audio = |net: &mut Net, epoch: u8, a: usize| -> bool {
        let opus = vec![1u8; a - 56];
        let f = EncodedAudio {
            epoch,
            position: 0,
            capture: 0,
            opus: &opus,
        };
        match net.t.handle(net.now, &Event::Audio(&f)) {
            Ok(acts) => {
                net.t_acts(acts);
                true
            }
            Err(_) => false,
        }
    };
    assert!(send_audio(&mut net, 0, 216));
    assert!(net.vs.iter().all(|v| v.audio == 1));
    // Not of another size, nor of another epoch.
    assert!(!send_audio(&mut net, 0, 296));
    assert!(!send_audio(&mut net, 1, 216));
    // A new epoch, announced to every viewer: the lazy one never answers.
    net.vs[2].r = MediaRx::new(
        RxParams {
            d: 1200,
            resp_a: 216,
            waiting: false,
            own_index: 102,
            peer_index: 202,
            origin: 0,
            can_join: false,
        },
        &key(2, 1),
        &key(2, 2),
        net.now,
    );
    let i = net.at(lazy);
    net.vs[i].up = true;
    let acts = net
        .t
        .handle(net.now, &Event::Announce(audio_params(1, 296)))
        .unwrap();
    // The answers of the lazy one are dropped by the test.
    let mut kept = Vec::new();
    for a in acts {
        match a {
            Action::AudioParams { viewer, .. } if viewer == lazy => {}
            other => kept.push(other),
        }
    }
    net.t_acts(kept);
    assert!(
        net.t
            .handle(net.now, &Event::Announce(audio_params(2, 216)))
            .is_err(),
        "one at a time"
    );
    assert_eq!(net.t.audio().unwrap().epoch, 0);
    let t0 = net.now;
    net.run(t0 + 1999);
    assert_eq!(
        net.t.audio().unwrap().epoch,
        0,
        "the lazy one holds it for 2 s"
    );
    net.run(t0 + 2000);
    assert_eq!(net.t.audio().unwrap().epoch, 1);
    assert!(
        net.taken()
            .contains(&Action::AudioEpoch(audio_params(1, 296)))
    );
    assert!(send_audio(&mut net, 1, 296));
    assert!(net.vs.iter().all(|v| !v.bye4), "no BYE 4 of an honest R");
    // An AUDIO_ACK of an epoch never announced to that session: BYE 4.
    let s = net.vs[0].slot;
    let acts = net
        .t
        .handle(
            net.now,
            &Event::AudioAck {
                viewer: s,
                epoch: 9,
            },
        )
        .unwrap();
    assert!(acts.contains(&Action::Bye4(s)));
}

#[test]
fn a_viewer_that_joins_during_a_change_answers_both() {
    let mut net = started(1);
    net.t_event(&Event::Announce(audio_params(0, 216)));
    net.run(100);
    // The answers of viewer 0 are held back by the test.
    let acts = net
        .t
        .handle(net.now, &Event::Announce(audio_params(1, 296)))
        .unwrap();
    let late: Vec<Action> = acts;
    net.join(1, 1200);
    assert_eq!(net.t.audio().unwrap().epoch, 0, "viewer 0 has not answered");
    net.t_acts(late);
    net.run(net.now + 1);
    assert_eq!(net.t.audio().unwrap().epoch, 1);
    // The new viewer gets both epochs, and the change waits for its answer
    // too.
    let mut t = MediaTx::new();
    t.handle(0, &Event::Announce(audio_params(0, 216))).unwrap();
    let (a, _) = t.add_viewer(vp(0, 1200), &key(0, 1), &key(0, 2)).unwrap();
    t.handle(0, &Event::Announce(audio_params(1, 296))).unwrap();
    let (b, acts) = t.add_viewer(vp(1, 1200), &key(1, 1), &key(1, 2)).unwrap();
    let told: Vec<u8> = acts
        .iter()
        .filter_map(|x| match x {
            Action::AudioParams { params, .. } => Some(params.epoch),
            _ => None,
        })
        .collect();
    assert_eq!(told, vec![0, 1]);
    t.handle(
        10,
        &Event::AudioAck {
            viewer: a,
            epoch: 1,
        },
    )
    .unwrap();
    assert_eq!(t.audio().unwrap().epoch, 0);
    t.handle(
        20,
        &Event::AudioAck {
            viewer: b,
            epoch: 0,
        },
    )
    .unwrap();
    assert_eq!(t.audio().unwrap().epoch, 0, "an answer to the old epoch");
    let acts = t
        .handle(
            30,
            &Event::AudioAck {
                viewer: b,
                epoch: 1,
            },
        )
        .unwrap();
    assert!(acts.contains(&Action::AudioEpoch(audio_params(1, 296))));
    // A viewer whose D cannot hold the A in use is not told that epoch.
    let mut t = MediaTx::new();
    t.handle(0, &Event::Announce(audio_params(0, 696))).unwrap();
    let (_, acts) = t.add_viewer(vp(5, 600), &key(5, 1), &key(5, 2)).unwrap();
    assert!(!acts.iter().any(|a| matches!(a, Action::AudioParams { .. })));
    assert!(
        t.handle(0, &Event::Announce(audio_params(1, 696))).is_err(),
        "the parameters must fit every viewer with audio"
    );
}

#[test]
fn bye_4_and_the_datagrams_dropped_before_the_tag() {
    let mut h = Hand::new();
    let pt = media::encode_to_t(0, &ToT::Punch).unwrap();
    let mut dg = vec![0u8; media::TO_T_LEN];
    h.tx.seal(&pt, &mut dg).unwrap();
    // Another source, with a plaintext that would close: dropped.
    let mut bad = [0u8; media::TO_T_PLAIN];
    bad[0] = 9;
    let mut wrong = vec![0u8; media::TO_T_LEN];
    h.tx.seal(&bad, &mut wrong).unwrap();
    let acts =
        h.t.handle(
            h.now,
            &Event::Datagram {
                from: 77,
                dg: &wrong,
            },
        )
        .unwrap();
    assert!(!acts.iter().any(|a| matches!(a, Action::Bye4(_))));
    // Another size: dropped.
    let acts =
        h.t.handle(
            h.now,
            &Event::Datagram {
                from: 1000,
                dg: &dg[..255],
            },
        )
        .unwrap();
    assert!(!acts.iter().any(|a| matches!(a, Action::Bye4(_))));
    // After the tag, a type that does not exist: BYE 4.
    let mut bad = [0u8; media::TO_T_PLAIN];
    bad[0] = 9;
    h.tx.seal(&bad, &mut dg).unwrap();
    let acts =
        h.t.handle(
            h.now,
            &Event::Datagram {
                from: 1000,
                dg: &dg,
            },
        )
        .unwrap();
    assert!(acts.contains(&Action::Bye4(h.s)));
    let acts = h.run(h.now + 200);
    assert!(
        !acts.iter().any(|a| matches!(a, Action::Send { .. })),
        "nothing after BYE 4"
    );
}

#[test]
fn the_rekey_of_a_viewer() {
    let mut net = started(1);
    net.run(500);
    let s = net.vs[0].slot;
    let keys = MediaKeys {
        tx_index: 301,
        tx_key: Secret::new(key(9, 1)),
        rx_index: 401,
        rx_key: Secret::new(key(9, 2)),
    };
    net.t_event(&Event::MediaKeys {
        viewer: s,
        keys: &keys,
    });
    // R switches too (its own keys are the other way round).
    let rk = MediaKeys {
        tx_index: 401,
        tx_key: Secret::new(key(9, 2)),
        rx_index: 301,
        rx_key: Secret::new(key(9, 1)),
    };
    let now = net.now;
    let out = net.vs[0].r.handle(now, &media_r::Event::MediaKeys(&rk));
    net.r_acts(0, out);
    let n = net.vs[0].frames.len();
    net.run(1500);
    assert!(net.vs[0].frames.len() > n + 20);
    assert!(!net.vs[0].bye4);
}

#[test]
fn losses_repaired_by_nack_between_the_two_machines() {
    let mut net = started(1);
    let s = net.vs[0].slot;
    net.size = 6000;
    net.run(500);
    net.t_event(&Event::Rtt { viewer: s, ms: 10 });
    net.t_event(&Event::Estimate {
        viewer: s,
        bps: 50_000_000,
    });
    // One datagram of video in 20 is lost, retransmissions too.
    let mut k = 0u32;
    net.lose = Box::new(move |_, dg| {
        k += 1;
        dg.len() == 1200 && k.is_multiple_of(20)
    });
    let before = net.vs[0].frames.len();
    net.run(5000);
    let f = &net.vs[0].frames;
    let got = f.len() - before;
    // 4.5 s at 30 fps: about 135 frames; the losses are repaired.
    assert!(got > 125, "{got}");
    assert!(f.windows(2).all(|w| w[1].head.frame > w[0].head.frame));
    assert_eq!(net.keyframes().len(), 1, "no recovery needed");
}

#[test]
fn a_viewer_that_enters_causes_a_keyframe() {
    let mut net = started(1);
    net.run(3000);
    assert_eq!(net.keyframes().len(), 1);
    let b = net.join(1, 1200);
    net.run(3100);
    assert_eq!(net.keyframes().len(), 2, "the entry, within the spacing");
    let k = net.at(b);
    assert!(
        net.vs[k]
            .frames
            .first()
            .is_some_and(|f| f.head.flags & flags::KEYFRAME != 0)
    );
    assert!(net.vs[k].frames.len() >= 2);
}

#[test]
fn the_consent_and_the_audio_of_each_viewer() {
    let mut net = started(0);
    let a = net.join_as(0, 1200, true);
    let b = net.join_as(1, 1200, false);
    net.run(500);
    let (ka, kb) = (net.at(a), net.at(b));
    assert!(net.vs[ka].frames.len() > 10);
    assert!(net.vs[kb].frames.is_empty(), "the consent, per viewer");
    // Audio: to the viewer with the consent and the epoch, not to the
    // others; a D that cannot hold the A in use is not told it.
    let mut t = MediaTx::new();
    t.handle(0, &Event::Announce(audio_params(0, 696))).unwrap();
    let mut tx = Vec::new();
    let mut slots = Vec::new();
    for (i, d) in [(0u8, 1200u16), (1, 600), (2, 1200)] {
        let (s, _) = t.add_viewer(vp(i, d), &key(i, 1), &key(i, 2)).unwrap();
        slots.push(s);
        tx.push(UnicastTx::new(&key(i, 2), 200 + u32::from(i)));
    }
    let pt = media::encode_to_t(0, &ToT::Punch).unwrap();
    for i in [0usize, 1] {
        let mut dg = vec![0u8; media::TO_T_LEN];
        tx[i].seal(&pt, &mut dg).unwrap();
        let from = 1000 + u64::try_from(i).unwrap();
        t.handle(1, &Event::Datagram { from, dg: &dg }).unwrap();
    }
    let opus = vec![1u8; 696 - 56];
    let f = EncodedAudio {
        epoch: 0,
        position: 0,
        capture: 0,
        opus: &opus,
    };
    let acts = t.handle(2, &Event::Audio(&f)).unwrap();
    let to: Vec<Slot> = acts
        .iter()
        .filter_map(|x| match x {
            Action::Send { viewer, .. } => Some(*viewer),
            _ => None,
        })
        .collect();
    assert_eq!(
        to,
        vec![slots[0]],
        "not to 1 (A above D), not to 2 (no consent)"
    );
}

#[test]
fn a_new_configuration_starts_with_a_keyframe_for_all() {
    let mut net = started(2);
    net.run(3000);
    assert_eq!(net.keyframes().len(), 1);
    let c2 = Config {
        configuration: 2,
        ..CONFIG
    };
    net.config = 2;
    net.t_event(&Event::Config(c2));
    net.run(3100);
    assert_eq!(net.keyframes().len(), 2, "at once, outside the spacing");
    for v in &net.vs {
        let f: Vec<&media_r::Frame> = v.frames.iter().filter(|f| f.head.config == 2).collect();
        assert!(
            f.first()
                .is_some_and(|f| f.head.flags & flags::KEYFRAME != 0)
        );
        assert!(f.len() >= 2);
        assert!(!v.bye4);
    }
}

#[test]
fn video_wanted_again_is_a_recovery() {
    let mut h = Hand::new();
    h.run(1000);
    let s = h.s;
    h.t.handle(
        h.now,
        &Event::VideoWanted {
            viewer: s,
            on: false,
        },
    )
    .unwrap();
    let acts = h.run(2000);
    assert!(
        !acts.iter().any(|a| matches!(a, Action::Send { .. })),
        "no video"
    );
    assert_eq!(h.keys.len(), 1);
    let acts =
        h.t.handle(
            h.now,
            &Event::VideoWanted {
                viewer: s,
                on: true,
            },
        )
        .unwrap();
    h.answer(acts);
    h.run(2100);
    assert_eq!(
        h.keys.len(),
        2,
        "a keyframe for it, counted as its recovery"
    );
}

/// As the fuzz driver checks: the bytes and the instants of the session.
fn check_frames(v: &Viewer) {
    for f in &v.frames {
        let raw = f.head.capture.wrapping_sub(v.p.origin);
        assert_eq!(raw % 1000, 0, "the capture instant of the session");
        let ms = raw / 1000;
        let key = f.head.flags & flags::KEYFRAME != 0;
        let droppable = f.head.flags & flags::DROPPABLE != 0;
        assert!(
            f.data == frame_data(key, droppable, ms, f.data.len()),
            "the bytes of frame {}",
            f.head.frame
        );
    }
}

fn group_net(n: u8) -> Net {
    let mut net = Net::new();
    net.group_on();
    net.t_event(&Event::Config(CONFIG));
    net.t_event(&Event::Rate {
        fps: 30,
        rhythm: false,
    });
    for i in 0..n {
        net.join(i, 1200);
    }
    net
}

#[test]
fn the_group_from_the_entry_to_path_1() {
    let mut net = group_net(2);
    net.run(2000);
    let (a, b) = (net.vs[0].slot, net.vs[1].slot);
    assert!(
        net.paths.contains(&(a, true)) && net.paths.contains(&(b, true)),
        "{:?}",
        net.paths
    );
    assert!(net.t.in_group(a) && net.t.in_group(b));
    assert!(net.vs[0].r.in_group() && net.vs[1].r.in_group());
    assert!(!net.sent_group.is_empty());
    // Every frame given has its bytes and the instant of its session, the
    // ones from the group too (section 27.8).
    for v in &net.vs {
        assert!(v.frames.len() > 50, "{}", v.frames.len());
        assert!(
            v.frames
                .windows(2)
                .all(|w| w[1].head.frame > w[0].head.frame)
        );
        check_frames(v);
        assert!(!v.bye4);
    }
    // A keyframe follows each PATH 1 (section 27.8), within the spacing.
    for &(t1, _, on) in &net.path_at {
        if on {
            assert!(
                net.key_at.iter().any(|&k| (t1..=t1 + 2100).contains(&k)),
                "{t1} {:?}",
                net.key_at
            );
        }
    }
    // After PATH 1 no unicast VIDEO goes to them: only what the group does
    // not carry.
    let late = net
        .sent_uni
        .iter()
        .filter(|&&(t, _, n)| t > 1000 && n == 1200)
        .count();
    assert_eq!(late, 0);
}

/// The receivers of every GROUP a viewer got.
fn receivers(net: &Net, s: Slot) -> Vec<GroupRx> {
    net.groups
        .iter()
        .filter(|(v, _)| *v == s)
        .map(|(_, b)| GroupRx::from_frame(&GroupFrame::parse(b).unwrap()))
        .collect()
}

fn opens(rxs: &mut [GroupRx], dg: &[u8]) -> bool {
    rxs.iter_mut().any(|rx| {
        let mut pt = vec![0u8; dg.len() - 164];
        rx.open(dg, &mut pt).is_ok()
    })
}

#[test]
fn who_enters_decrypts_nothing_recorded_before() {
    let mut net = group_net(1);
    net.run(1500);
    let before: Vec<Vec<u8>> = net.sent_group.iter().map(|(_, d)| d.clone()).collect();
    assert!(before.len() > 20);
    let b = net.join(1, 1200);
    let entry = net.now;
    net.run(3000);
    assert!(net.t.in_group(b));
    let mut rxs = receivers(&net, b);
    assert!(before.iter().all(|dg| !opens(&mut rxs, dg)));
    // What came after its entry it does read.
    let after: Vec<Vec<u8>> = net
        .sent_group
        .iter()
        .filter(|(t, _)| *t > entry + 100)
        .map(|(_, d)| d.clone())
        .collect();
    let mut rxs = receivers(&net, b);
    assert!(after.iter().take(20).all(|dg| opens(&mut rxs, dg)));
}

#[test]
fn a_revocation_drops_the_epochs_waiting() {
    // Not the epoch of an entry that the revoked viewer had already
    // received (section 27.7).
    let mut net = group_net(2);
    net.run(1500);
    let (a, b) = (net.vs[0].slot, net.vs[1].slot);
    assert!(net.t.in_group(a) && net.t.in_group(b));
    // Viewer 2 enters: its epoch goes to 0, 1 and 2; only 0 reads it before
    // the revocation of 0.
    net.hold = true;
    let c = net.join(2, 1200);
    net.run(1520);
    net.release(Some(a));
    let revoked_at = net.now;
    net.t_event(&Event::Revoke(a));
    let acts = net.t.remove_viewer(net.now, a);
    net.t_acts(acts);
    net.hold = false;
    net.release(None);
    net.run(5000);
    assert!(net.t.in_group(b) && net.t.in_group(c));
    // Nothing on the group after the revocation that 0 can read.
    let mut rxs = receivers(&net, a);
    let after: Vec<&Vec<u8>> = net
        .sent_group
        .iter()
        .filter(|(t, _)| *t >= revoked_at)
        .map(|(_, d)| d)
        .collect();
    assert!(after.len() > 20);
    assert!(
        after.iter().all(|dg| !opens(&mut rxs, dg)),
        "the revoked viewer opens nothing"
    );
    for v in &net.vs[1..] {
        check_frames(v);
        assert!(!v.bye4);
    }
}

#[test]
fn only_who_has_every_flow_of_the_group() {
    // A group that carries the audio; a viewer without it, and
    // one whose Init did not say it can join, stay in unicast.
    let mut net = Net::new();
    net.group_on();
    net.t_event(&Event::Config(CONFIG));
    net.t_event(&Event::Announce(audio_params(0, 216)));
    net.t_event(&Event::Rate {
        fps: 30,
        rhythm: false,
    });
    let ok = net.join(0, 1200);
    let no_audio = net.join_with(
        1,
        ViewerParams {
            audio: false,
            can_join: true,
            ..vp(1, 1200)
        },
        true,
    );
    let no_join = net.join_with(
        2,
        ViewerParams {
            can_join: false,
            ..vp(2, 1200)
        },
        true,
    );
    net.run(2000);
    let to: Vec<Slot> = net.groups.iter().map(|(s, _)| *s).collect();
    assert!(to.contains(&ok));
    assert!(!to.contains(&no_audio) && !to.contains(&no_join));
    assert!(net.t.in_group(ok));
    for v in &net.vs {
        assert!(v.frames.len() > 30);
        check_frames(v);
    }
}

#[test]
fn the_slot_of_the_tag_at_random_among_the_free_ones() {
    // The first free slot would tell the newcomer how many are in.
    let mut first = [0u32; 16];
    let mut third = [0u32; 16];
    for seed in 0..400u32 {
        let mut t = MediaTx::new();
        t.enable_group(4, Box::new(TestRng::new(&seed.to_be_bytes())))
            .unwrap();
        t.handle(0, &Event::Config(CONFIG)).unwrap();
        let mut slots = Vec::new();
        for i in 0..3u8 {
            let p = ViewerParams {
                can_join: true,
                ..vp(i, 1200)
            };
            let (s, _) = t.add_viewer(p, &key(i, 1), &key(i, 2)).unwrap();
            let mut tx = UnicastTx::new(&key(i, 2), 200 + u32::from(i));
            let pt = media::encode_to_t(0, &ToT::Punch).unwrap();
            let mut dg = vec![0u8; media::TO_T_LEN];
            tx.seal(&pt, &mut dg).unwrap();
            let from = 1000 + u64::from(i);
            let acts = t.handle(1, &Event::Datagram { from, dg: &dg }).unwrap();
            let mine = acts
                .iter()
                .find_map(|a| match a {
                    Action::Group { viewer, record } if *viewer == s => {
                        Some(GroupFrame::parse(record.bytes()).unwrap().slot)
                    }
                    _ => None,
                })
                .unwrap();
            slots.push(mine);
        }
        let mut sorted = slots.clone();
        sorted.dedup();
        assert_eq!(sorted.len(), 3, "a slot is never given twice");
        first[usize::from(slots[0])] += 1;
        third[usize::from(slots[2])] += 1;
    }
    // With 0 and with 2 members in, every slot is possible.
    assert!(first.iter().all(|&n| n > 5), "{first:?}");
    assert!(third.iter().all(|&n| n > 5), "{third:?}");
}

#[test]
fn more_than_2_percent_of_losses_for_5_s_back_to_unicast() {
    let mut net = group_net(2);
    let mut k = 0u32;
    // Viewer 1 loses one datagram of the group in 10.
    net.lose_group = Box::new(move |i, _| {
        k += 1;
        i == 1 && k.is_multiple_of(10)
    });
    net.run(1500);
    let b = net.vs[1].slot;
    assert!(net.t.in_group(b));
    net.run(8000);
    assert!(net.paths.contains(&(b, false)), "PATH 0");
    assert!(!net.t.in_group(b) && !net.vs[1].r.in_group());
    let given = net.groups.iter().filter(|(s, _)| *s == b).count();
    net.run(12_000);
    assert_eq!(
        net.groups.iter().filter(|(s, _)| *s == b).count(),
        given,
        "it does not come back"
    );
    assert!(net.t.in_group(net.vs[0].slot));
    let late = net.vs[1]
        .frames
        .iter()
        .filter(|f| f.head.frame > 300)
        .count();
    assert!(late > 50, "{late}");
    check_frames(&net.vs[1]);
}

#[test]
fn a_viewer_that_never_answers_group_ack_leaves() {
    let mut net = group_net(2);
    // Nothing of the group reaches viewer 1.
    net.lose_group = Box::new(|i, _| i == 1);
    net.run(9000);
    let b = net.vs[1].slot;
    assert!(net.paths.contains(&(b, false)));
    assert!(!net.paths.contains(&(b, true)));
    // It left 5 s after its epoch was in use (at once: no member in yet).
    let at = net.path_at.iter().find(|x| x.1 == b && !x.2).unwrap().0;
    assert!((GROUP_JOIN_MS..GROUP_JOIN_MS + 100).contains(&at), "{at}");
    assert!(net.vs[1].frames.len() > 200);
    check_frames(&net.vs[1]);
    assert!(net.t.in_group(net.vs[0].slot));
}

#[test]
fn the_old_key_after_a_normal_exit_lasts_until_the_switch() {
    let mut net = group_net(2);
    net.run(1500);
    let (a, b) = (net.vs[0].slot, net.vs[1].slot);
    // Viewer 1 does not answer the new epoch: T moves after 2 s.
    net.hold = true;
    let left = net.now;
    let acts = net.t.remove_viewer(net.now, a);
    net.t_acts(acts);
    net.run(5000);
    net.hold = false;
    net.release(None);
    net.run(6000);
    let mut rxs = receivers(&net, a);
    let readable: Vec<u64> = net
        .sent_group
        .iter()
        .filter(|(t, _)| *t > left)
        .filter(|(_, d)| opens(&mut rxs, d))
        .map(|(t, _)| *t)
        .collect();
    assert!(!readable.is_empty());
    assert!(
        readable.iter().all(|&t| t <= left + 2000),
        "at most 2 s more"
    );
    // Viewer 1 got its key late: the group lost it, and it may have gone
    // back to unicast, but it saw every frame right.
    let _ = b;
    check_frames(&net.vs[1]);
}

#[test]
fn a_revocation_after_a_normal_exit_stops_the_key_at_once() {
    // A revocation also for a viewer that has left the group (here a
    // joiner that never answered, back to unicast) and still has the key
    // in use.
    let mut net = group_net(2);
    net.lose_group = Box::new(|i, _| i == 1);
    net.run(1500);
    let b = net.vs[1].slot;
    // Viewer 0 does not answer the epoch of the exit: the old key stays.
    net.hold = true;
    net.run(GROUP_JOIN_MS + 300);
    assert!(net.paths.contains(&(b, false)));
    let gone = net.path_at.iter().find(|x| x.1 == b && !x.2).unwrap().0;
    let mut rxs = receivers(&net, b);
    assert!(
        net.sent_group
            .iter()
            .any(|(t, d)| *t > gone && opens(&mut rxs, d)),
        "the 2 s of the exit"
    );
    let revoked = net.now;
    let mark = net.sent_group.len();
    net.t_event(&Event::Revoke(b));
    let acts = net.t.remove_viewer(net.now, b);
    net.t_acts(acts);
    net.run(revoked + 1000);
    net.hold = false;
    net.release(None);
    net.run(revoked + 4000);
    let mut rxs = receivers(&net, b);
    let after = &net.sent_group[mark..];
    assert!(after.len() > 20, "the group again for viewer 0");
    // Nothing until viewer 0 has the new epoch.
    assert!(after.iter().all(|(t, _)| *t >= revoked + 1000));
    assert!(after.iter().all(|(_, d)| !opens(&mut rxs, d)));
    let mut rxs = receivers(&net, net.vs[0].slot);
    assert!(after.iter().all(|(_, d)| opens(&mut rxs, d)));
    check_frames(&net.vs[0]);
}

#[test]
fn the_2_s_of_an_exit_hold_when_its_epoch_is_dropped() {
    // Two joiners wait (c, then d) when viewer 0 leaves; then d is revoked,
    // which drops the epoch of the exit: the new epoch is 2 s away again,
    // but the key of the one that left stops at the end of its 2 s, and no
    // epoch made before the exit, that it has, comes in use (27.7,
    // section 27.8).
    let mut net = group_net(2);
    net.run(1500);
    let (a, b) = (net.vs[0].slot, net.vs[1].slot);
    net.hold = true;
    net.join(2, 1200);
    net.run(1700);
    let d = net.join(3, 1200);
    net.run(1800);
    let left = net.now;
    let acts = net.t.remove_viewer(net.now, a);
    net.t_acts(acts);
    net.run(left + 200);
    let revoked = net.now;
    net.t_event(&Event::Revoke(d));
    let acts = net.t.remove_viewer(net.now, d);
    net.t_acts(acts);
    net.run(left + 3000);
    net.hold = false;
    net.release(Some(b));
    net.run(left + 6000);
    let mut rxs = receivers(&net, a);
    let readable: Vec<u64> = net
        .sent_group
        .iter()
        .filter(|(t, _)| *t > left)
        .filter(|(_, dg)| opens(&mut rxs, dg))
        .map(|(t, _)| *t)
        .collect();
    assert!(!readable.is_empty());
    assert!(
        readable.iter().all(|&t| t < left + 2000),
        "at most 2 s more: {readable:?}"
    );
    // Nothing at all from the end of the 2 s to the new epoch, 2 s after
    // the revocation, then the group again (viewer 1 had its key late, and
    // may go back to unicast for the losses).
    let times: Vec<u64> = net.sent_group.iter().map(|(t, _)| *t).collect();
    assert!(
        !times
            .iter()
            .any(|&t| (left + 2000..revoked + 2000).contains(&t))
    );
    assert!(times.iter().filter(|&&t| t >= revoked + 2000).count() > 20);
    check_frames(&net.vs[1]);
}

/// Steps of 1 ms as `Net::run`, with an audio frame of `a` bytes of epoch
/// 0 every 20 ms, its capture instant and position on the clock of T.
fn run_audio(net: &mut Net, until: u64, a: usize) {
    while net.now < until {
        net.now += 1;
        if net.now.is_multiple_of(20) {
            let opus = vec![0x5Au8; a - 56];
            let f = EncodedAudio {
                epoch: 0,
                position: net.now * 48,
                capture: net.now * 1000,
                opus: &opus,
            };
            let acts = net.t.handle(net.now, &Event::Audio(&f)).unwrap();
            net.t_acts(acts);
        }
        let acts = net.t.poll(net.now);
        net.t_acts(acts);
        for i in 0..net.vs.len() {
            let now = net.now;
            let out = net.vs[i].r.poll(now);
            net.r_acts(i, out);
        }
    }
}

#[test]
fn the_audio_of_the_group_once_and_only_from_the_group_after_path_1() {
    // A group that carries the audio: whoever joins learns the difference
    // of the positions too, and after PATH 1 every audio frame comes from
    // the group, once, with the instants and positions of its session.
    let mut net = Net::new();
    net.group_on();
    net.t_event(&Event::Config(CONFIG));
    net.t_event(&Event::Announce(audio_params(0, 296)));
    net.t_event(&Event::Rate {
        fps: 30,
        rhythm: false,
    });
    net.join(0, 1200);
    net.join(1, 1200);
    run_audio(&mut net, 3000, 296);
    for v in &net.vs {
        let t1 = net
            .path_at
            .iter()
            .find(|x| x.1 == v.slot && x.2)
            .map(|x| x.0)
            .unwrap();
        assert!(
            !net.sent_uni
                .iter()
                .any(|&(t, s, n)| s == v.slot && t > t1 && n == 296),
            "no unicast AUDIO after PATH 1"
        );
        let after: Vec<u64> = v
            .audio_at
            .iter()
            .filter_map(|&(c, p)| {
                let raw = c.wrapping_sub(v.p.origin);
                assert_eq!(raw % 1000, 0, "the capture of the session");
                let ms = raw / 1000;
                assert_eq!(
                    p.wrapping_sub(v.p.position_origin),
                    ms * 48,
                    "the position of the session"
                );
                (ms > t1 + 100).then_some(ms)
            })
            .collect();
        let want: Vec<u64> = (t1 + 101..=3000).filter(|m| m % 20 == 0).collect();
        assert_eq!(after, want);
    }
}

#[test]
fn the_group_has_origins_of_its_own() {
    // Section 27.8: neither the instants nor the
    // positions on the group are those of the clock of T.
    let mut net = Net::new();
    net.group_on();
    net.t_event(&Event::Config(CONFIG));
    net.t_event(&Event::Announce(audio_params(0, 296)));
    net.t_event(&Event::Rate {
        fps: 30,
        rhythm: false,
    });
    net.join(0, 1200);
    run_audio(&mut net, 1500, 296);
    let mut rxs = receivers(&net, net.vs[0].slot);
    let mut seen = 0;
    for (t, dg) in &net.sent_group {
        let mut pt = vec![0u8; dg.len() - 164];
        let Some(_) = rxs.iter_mut().find_map(|rx| rx.open(dg, &mut pt).ok()) else {
            continue;
        };
        let fg = (dg.len() == 1200).then_some(1200 - 190);
        let (sent, body) = media::parse_to_r(&pt, fg).unwrap();
        assert_ne!(u64::from(sent), *t * 1000 % (1 << 32));
        match body {
            ToR::Video(v) => {
                let raw = v.head.capture;
                assert!(raw % 1000 != 0 || raw / 1000 > 10_000_000);
                seen += 1;
            }
            ToR::Audio(a) => {
                assert!(a.capture / 1000 > 10_000_000 && a.position / 48 > 10_000_000);
                seen += 1;
            }
            ToR::Probe => {}
        }
    }
    assert!(seen > 50);
}

#[test]
fn the_losses_of_the_last_5_s_only() {
    // 8 s clean, then one datagram of the group in 25 lost for viewer 1:
    // PATH 0 when the losses of the last 5 s pass 2%, not those since
    // PATH 1 (27.1 and 27.8).
    let mut net = group_net(2);
    let on = Rc::new(Cell::new(false));
    let lossy = Rc::clone(&on);
    let mut k = 0u32;
    net.lose_group = Box::new(move |i, _| {
        if i != 1 || !lossy.get() {
            return false;
        }
        k += 1;
        k.is_multiple_of(25)
    });
    net.run(8000);
    let b = net.vs[1].slot;
    assert!(net.t.in_group(b));
    on.set(true);
    net.run(16_000);
    let at = net.path_at.iter().find(|x| x.1 == b && !x.2).unwrap().0;
    assert!((10_000..12_000).contains(&at), "{at}");
    check_frames(&net.vs[1]);
}

#[test]
fn retransmissions_to_a_member_with_the_fg_of_the_group() {
    // Viewer 1 loses one datagram of the group in 80 (below 2%): it stays
    // in, and gets them again in unicast with the Fg of the group, within
    // its budget (section 27.8), so it gives every frame viewer 0 gives.
    let mut net = group_net(2);
    let mut k = 0u32;
    net.lose_group = Box::new(move |i, _| {
        k += 1;
        i == 1 && k.is_multiple_of(80)
    });
    net.run(5000);
    let b = net.vs[1].slot;
    assert!(net.t.in_group(b));
    let t1 = net.path_at.iter().find(|x| x.1 == b && x.2).unwrap().0;
    assert!(
        net.sent_uni
            .iter()
            .filter(|&&(t, s, n)| s == b && t > t1 && n == 1200)
            .count()
            > 5
    );
    let got = |v: &Viewer| -> Vec<u32> {
        v.frames
            .iter()
            .map(|f| f.head.frame)
            .filter(|&n| n > 30 && n < 140)
            .collect()
    };
    assert_eq!(got(&net.vs[1]), got(&net.vs[0]));
    check_frames(&net.vs[1]);
}

#[test]
fn a_new_key_of_the_tags_in_every_group_and_the_counter_of_the_group() {
    let mut net = group_net(3);
    net.run(1500);
    net.join(3, 1200);
    net.run(2500);
    let acts = net.t.remove_viewer(net.now, net.vs[0].slot);
    net.t_acts(acts);
    net.run(4000);
    let frames: Vec<GroupFrame> = net
        .groups
        .iter()
        .map(|(_, b)| GroupFrame::parse(b).unwrap())
        .collect();
    assert!(frames.len() > 8);
    let mut tags: Vec<[u8; 32]> = frames.iter().map(|f| *f.tag_key).collect();
    tags.sort_unstable();
    tags.dedup();
    assert_eq!(tags.len(), frames.len(), "never the same key of the tags");
    let headers: Vec<(u64, media::GroupHeader)> = net
        .sent_group
        .iter()
        .map(|(t, d)| (*t, media::GroupHeader::parse(d).unwrap()))
        .collect();
    for (f, &at) in frames.iter().zip(&net.group_times) {
        // The next counter is above every counter used before it, and the
        // datagrams of its epoch start there.
        let used = headers
            .iter()
            .filter(|(t, _)| *t < at)
            .map(|(_, h)| h.counter)
            .max();
        assert!(used.is_none_or(|u| f.next > u), "{} {used:?}", f.next);
        assert!(
            headers
                .iter()
                .filter(|(_, h)| h.epoch == f.epoch)
                .all(|(_, h)| h.counter >= f.next)
        );
    }
}

/// A PUNCH of viewer `i` to T.
fn punch(t: &mut MediaTx, tx: &mut UnicastTx, i: u8, now: u64) -> Vec<Action> {
    let pt = media::encode_to_t(0, &ToT::Punch).unwrap();
    let mut dg = vec![0u8; media::TO_T_LEN];
    tx.seal(&pt, &mut dg).unwrap();
    t.handle(
        now,
        &Event::Datagram {
            from: 1000 + u64::from(i),
            dg: &dg,
        },
    )
    .unwrap()
}

/// The GROUP records in `acts`: to whom, and the group and epoch.
fn records(acts: &[Action]) -> Vec<(Slot, u32, u32)> {
    acts.iter()
        .filter_map(|a| match a {
            Action::Group { viewer, record } => {
                let f = GroupFrame::parse(record.bytes()).unwrap();
                Some((*viewer, f.group, f.epoch))
            }
            _ => None,
        })
        .collect()
}

#[test]
fn path_1_only_for_an_epoch_in_use_and_no_epoch_for_an_ended_viewer() {
    let mut t = MediaTx::new();
    t.enable_group(4, Box::new(TestRng::new(b"path 1")))
        .unwrap();
    t.handle(0, &Event::Config(CONFIG)).unwrap();
    let add = |t: &mut MediaTx, i: u8| {
        let p = ViewerParams {
            can_join: true,
            ..vp(i, 1200)
        };
        let (s, _) = t.add_viewer(p, &key(i, 1), &key(i, 2)).unwrap();
        (s, UnicastTx::new(&key(i, 2), 200 + u32::from(i)))
    };
    let ack = |t: &mut MediaTx, now: u64, viewer: Slot, group: u32, epoch: u32| {
        t.handle(
            now,
            &Event::GroupAck {
                viewer,
                group,
                epoch,
            },
        )
        .unwrap()
    };
    let path1 = |acts: &[Action], viewer: Slot| acts.contains(&Action::Path { viewer, on: true });
    let (a, mut ta) = add(&mut t, 0);
    let r = records(&punch(&mut t, &mut ta, 0, 1));
    assert_eq!(r.len(), 1);
    let g = r[0].1;
    assert!(path1(&ack(&mut t, 2, a, g, 1), a));
    // B enters: epoch 2 waits for A, which does not answer. GROUP_ACK of B
    // for it is no PATH 1 while it is not in use.
    let (b, mut tb) = add(&mut t, 1);
    let r = records(&punch(&mut t, &mut tb, 1, 10));
    assert_eq!(r, vec![(a, g, 2), (b, g, 2)]);
    assert!(!path1(&ack(&mut t, 20, b, g, 2), b));
    // A frame 2.5 s later, with no poll before it: the switch comes first,
    // and the frame goes under epoch 2.
    let data = frame_data(true, false, 7, 2000);
    let f = EncodedFrame {
        config: 1,
        keyframe: true,
        droppable: false,
        capture: 2_500_000,
        data: &data,
        skip: 0,
    };
    let acts = t.handle(2500, &Event::Frame(&f)).unwrap();
    let epochs: Vec<u32> = acts
        .iter()
        .filter_map(|a| match a {
            Action::SendGroup(dg) => Some(media::GroupHeader::parse(dg).unwrap().epoch),
            _ => None,
        })
        .collect();
    assert!(
        !epochs.is_empty() && epochs.iter().all(|&e| e == 2),
        "{epochs:?}"
    );
    assert!(path1(&ack(&mut t, 2510, b, g, 2), b));
    // BYE 4 for B; C enters before B is removed: no epoch for B.
    assert!(ack(&mut t, 2520, b, g, 9).contains(&Action::Bye4(b)));
    let (c, mut tc) = add(&mut t, 2);
    let r = records(&punch(&mut t, &mut tc, 2, 2530));
    assert_eq!(r, vec![(a, g, 3), (c, g, 3)]);
}

/// A datagram of viewer `i` to T with `body`.
fn to_t(t: &mut MediaTx, tx: &mut UnicastTx, i: u8, now: u64, body: &ToT) -> Vec<Action> {
    let pt = media::encode_to_t(0, body).unwrap();
    let mut dg = vec![0u8; media::TO_T_LEN];
    tx.seal(&pt, &mut dg).unwrap();
    t.handle(
        now,
        &Event::Datagram {
            from: 1000 + u64::from(i),
            dg: &dg,
        },
    )
    .unwrap()
}

#[test]
fn a_frame_is_resent_only_to_a_viewer_that_had_one_copy_of_it() {
    // Section 27.8 (found by the fuzz target media_t): B joins and has the
    // key in use, so a frame reaches it by both paths, and R may have
    // begun it from either; T does not resend it to B. To A, in the group,
    // it goes with the Fg of the group; to C, out of it, with F.
    let mut t = MediaTx::new();
    t.enable_group(4, Box::new(TestRng::new(b"one copy")))
        .unwrap();
    t.handle(0, &Event::Config(CONFIG)).unwrap();
    let add = |t: &mut MediaTx, i: u8, can_join: bool| {
        let p = ViewerParams {
            can_join,
            ..vp(i, 1200)
        };
        let (s, _) = t.add_viewer(p, &key(i, 1), &key(i, 2)).unwrap();
        (s, UnicastTx::new(&key(i, 2), 200 + u32::from(i)))
    };
    let (a, mut ta) = add(&mut t, 0, true);
    let g = records(&punch(&mut t, &mut ta, 0, 1))[0].1;
    let ack = |t: &mut MediaTx, now: u64, viewer: Slot, epoch: u32| {
        t.handle(
            now,
            &Event::GroupAck {
                viewer,
                group: g,
                epoch,
            },
        )
        .unwrap()
    };
    assert!(ack(&mut t, 2, a, 1).contains(&Action::Path {
        viewer: a,
        on: true
    }));
    let (b, mut tb) = add(&mut t, 1, true);
    assert_eq!(records(&punch(&mut t, &mut tb, 1, 10)).len(), 2);
    // A answers epoch 2: it is in use, and B has its key.
    ack(&mut t, 11, a, 2);
    let (c, mut tc) = add(&mut t, 2, false);
    punch(&mut t, &mut tc, 2, 12);
    let data = frame_data(true, false, 7, 2000);
    let f = EncodedFrame {
        config: 1,
        keyframe: true,
        droppable: false,
        capture: 20_000,
        data: &data,
        skip: 0,
    };
    let acts = t.handle(20, &Event::Frame(&f)).unwrap();
    assert!(acts.iter().any(|x| matches!(x, Action::SendGroup(_))));
    // The first frame of T is number 1.
    let number = 1;
    let nack = ToT::Nack(
        media::Nack::new(&[NackEntry {
            frame: number,
            first: 0,
            count: 0xFFFF,
        }])
        .unwrap(),
    );
    // What T resends to viewer `i`: the fragments, parsed with `frag`.
    let resent = |acts: &[Action], s: Slot, i: u8, frag: usize| -> Vec<u16> {
        let mut rx = UnicastRx::new(&key(i, 1), 100 + u32::from(i));
        acts.iter()
            .filter_map(|x| match x {
                Action::Send { viewer, dg } if *viewer == s => {
                    let mut pt = vec![0u8; dg.len() - 32];
                    rx.open(dg, &mut pt).ok()?;
                    match media::parse_to_r(&pt, Some(frag)).unwrap().1 {
                        ToR::Video(v) if v.head.flags & flags::RETRANSMISSION != 0 => {
                            assert_eq!(
                                v.data,
                                &data[usize::from(v.head.fragment) * frag..][..v.data.len()]
                            );
                            Some(v.head.fragment)
                        }
                        _ => None,
                    }
                }
                _ => None,
            })
            .collect()
    };
    // Asked more than half a round trip (50 ms before the first) after.
    let mut acts = to_t(&mut t, &mut tb, 1, 100, &nack);
    acts.extend(to_t(&mut t, &mut ta, 0, 101, &nack));
    acts.extend(to_t(&mut t, &mut tc, 2, 102, &nack));
    for now in 103..400 {
        acts.extend(t.poll(now));
    }
    assert!(
        resent(&acts, b, 1, 1142).is_empty(),
        "both copies: not resent"
    );
    assert_eq!(resent(&acts, a, 0, 1010), vec![0, 1]);
    assert_eq!(resent(&acts, c, 2, 1142), vec![0, 1]);
}

#[test]
fn a_frame_above_the_l_max_of_the_group_is_too_large() {
    // 24.1 with Fg: a frame within F x 8192 but above Fg x 8192 is not sent.
    let mut net = group_net(1);
    net.run(1500);
    assert!(net.t.in_group(net.vs[0].slot));
    let data = frame_data(false, false, 9, 8_400_000);
    let f = EncodedFrame {
        config: 1,
        keyframe: false,
        droppable: false,
        capture: net.now * 1000,
        data: &data,
        skip: 0,
    };
    let acts = net.t.handle(net.now, &Event::Frame(&f)).unwrap();
    assert!(acts.contains(&Action::TooLarge));
    assert!(!acts.iter().any(|a| matches!(a, Action::SendGroup(_))));
}

#[test]
fn a_new_epoch_every_10_minutes_and_bye_4_for_an_epoch_never_given() {
    let mut t = MediaTx::new();
    t.enable_group(6, Box::new(TestRng::new(b"rotation")))
        .unwrap();
    t.handle(0, &Event::Config(CONFIG)).unwrap();
    let p = ViewerParams {
        can_join: true,
        ..vp(0, 1200)
    };
    let (s, _) = t.add_viewer(p, &key(0, 1), &key(0, 2)).unwrap();
    let mut tx = UnicastTx::new(&key(0, 2), 200);
    let pt = media::encode_to_t(0, &ToT::Punch).unwrap();
    let mut dg = vec![0u8; media::TO_T_LEN];
    tx.seal(&pt, &mut dg).unwrap();
    let acts = t
        .handle(
            1,
            &Event::Datagram {
                from: 1000,
                dg: &dg,
            },
        )
        .unwrap();
    let g = acts
        .iter()
        .find_map(|a| match a {
            Action::Group { record, .. } => Some(GroupFrame::parse(record.bytes()).unwrap().group),
            _ => None,
        })
        .unwrap();
    let acts = t
        .handle(
            2,
            &Event::GroupAck {
                viewer: s,
                group: g,
                epoch: 1,
            },
        )
        .unwrap();
    assert!(acts.contains(&Action::Path {
        viewer: s,
        on: true
    }));
    assert!(
        t.poll(599_999)
            .iter()
            .all(|a| !matches!(a, Action::Group { .. }))
    );
    let acts = t.poll(600_001);
    let e: Vec<u32> = acts
        .iter()
        .filter_map(|a| match a {
            Action::Group { record, .. } => Some(GroupFrame::parse(record.bytes()).unwrap().epoch),
            _ => None,
        })
        .collect();
    assert_eq!(e, vec![2]);
    let acts = t
        .handle(
            600_002,
            &Event::GroupAck {
                viewer: s,
                group: g,
                epoch: 9,
            },
        )
        .unwrap();
    assert!(acts.contains(&Action::Bye4(s)));
}

/// A source that fails once `off` is set.
struct Switch {
    inner: TestRng,
    off: Rc<Cell<bool>>,
}

impl wfss_core::rng::Rng for Switch {
    fn fill(&mut self, out: &mut [u8]) -> Result<(), wfss_core::Error> {
        if self.off.get() {
            return Err(wfss_core::Error::Random);
        }
        self.inner.fill(out)
    }
}

#[test]
fn a_revocation_without_its_epoch_ends_the_group() {
    // A revocation fails closed: when its epoch cannot be made (its
    // random bytes fail), the key in use, which the revoked viewer holds,
    // carries nothing more; every member goes back to unicast.
    let mut net = Net::new();
    let off = Rc::new(Cell::new(false));
    net.t
        .enable_group(
            4,
            Box::new(Switch {
                inner: TestRng::new(b"switch"),
                off: Rc::clone(&off),
            }),
        )
        .unwrap();
    net.can_join = true;
    net.t_event(&Event::Config(CONFIG));
    net.t_event(&Event::Rate {
        fps: 30,
        rhythm: false,
    });
    for i in 0..3 {
        net.join(i, 1200);
    }
    net.run(2000);
    let (a, b, c) = (net.vs[0].slot, net.vs[1].slot, net.vs[2].slot);
    assert!(net.t.in_group(a) && net.t.in_group(b) && net.t.in_group(c));
    off.set(true);
    let mark = net.sent_group.len();
    let frames_a = net.vs[0].frames.len();
    let at = net.now;
    let keys = net.key_at.len();
    let given = |net: &Net| {
        net.groups
            .iter()
            .filter(|(s, _)| *s == a || *s == c)
            .count()
    };
    let given_before = given(&net);
    net.t_event(&Event::Revoke(b));
    let acts = net.t.remove_viewer(net.now, b);
    net.t_acts(acts);
    assert!(net.paths.contains(&(a, false)) && net.paths.contains(&(c, false)));
    assert!(!net.t.in_group(a) && !net.t.in_group(c));
    let t = net.now + 2000;
    net.run(t);
    // The unicast starts again from a keyframe, at the next tick.
    assert!(
        net.key_at[keys..].iter().any(|&k| k <= at + 100),
        "{:?}",
        &net.key_at[keys..]
    );
    assert_eq!(net.sent_group.len(), mark, "nothing more under the old key");
    assert!(net.vs[0].frames.len() > frames_a + 20, "by unicast");
    check_frames(&net.vs[0]);
    assert!(!net.vs[0].bye4 && !net.vs[2].bye4);
    // The old group, and its key, are gone: a viewer that joins later is
    // given a new group.
    let old: Vec<u32> = net
        .groups
        .iter()
        .map(|(_, g)| GroupFrame::parse(g).unwrap().group)
        .collect();
    off.set(false);
    // The slot of b is free again: the new viewer may take it.
    net.vs.retain(|v| v.slot != b);
    let d = net.join(3, 1200);
    let t = net.now + 2000;
    net.run(t);
    assert!(net.t.in_group(d));
    let new = net
        .groups
        .iter()
        .filter(|(s, _)| *s == d)
        .map(|(_, g)| GroupFrame::parse(g).unwrap().group)
        .next_back()
        .unwrap();
    assert!(!old.contains(&new), "a new group");
    // The members it ended stay out of the group, like any that left: no
    // GROUP is given to them again.
    assert!(!net.t.in_group(a) && !net.t.in_group(c));
    assert_eq!(given(&net), given_before);
}
