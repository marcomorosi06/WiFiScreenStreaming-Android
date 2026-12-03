// Tests of the media machine of R (sections 23 to 25 of the
// specification), against a T written by hand: PUNCH and
// the firewall message, then REPORT; the sizes before the tag; the epochs
// of the audio (an AUDIO before its AUDIO_PARAMS); frames
// rebuilt and given in order, their consistency and the descriptor; NACK
// with its timing; the abandon, RECOVER and the stop until a keyframe; the
// limits of the incomplete frames and of those waiting; the configuration
// not yet seen; the old index of a rekey; the group of section 27 and
// section 27.8 against a group written by hand (the checks of GROUP and
// PATH, the origins learned while joining, GROUP_ACK, the epochs kept, the
// sizes, the audio by both paths, the counts of REPORT).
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

use common::TestRng;
use wfss_core::datagram::{GroupTx, UnicastRx, UnicastTx};
use wfss_core::media_r::{Action, Event, MediaRx, RxParams};
use wfss_core::secret::Secret;
use wfss_core::session::MediaKeys;
use wfss_wire::ctl::{AudioParams, Config};
use wfss_wire::media::{
    Audio, GroupAddr, GroupFrame, ToT, VideoHead, encode_audio, encode_probe, encode_video, flags,
    parse_to_t,
};
use wfss_wire::video_build::{self, Shape};

const D: u16 = 1200;
const F: usize = 1200 - 58;
const T2R: [u8; 32] = [0x71; 32];
const R2T: [u8; 32] = [0x72; 32];
const R_INDEX: u32 = 11;
const T_INDEX: u32 = 22;

const CONFIG: Config = Config {
    configuration: 1,
    codec: 1,
    width: 1280,
    height: 720,
    rotation: 0,
    fps: 30,
};

fn params(waiting: bool) -> RxParams {
    RxParams {
        d: D,
        resp_a: 216,
        waiting,
        own_index: R_INDEX,
        peer_index: T_INDEX,
        origin: 0x1234_5678,
        can_join: false,
    }
}

/// T played by hand: it seals datagrams for R and reads those of R.
struct FakeT {
    tx: UnicastTx,
    rx: UnicastRx,
}

impl FakeT {
    fn new() -> Self {
        Self {
            tx: UnicastTx::new(&T2R, R_INDEX),
            rx: UnicastRx::new(&R2T, T_INDEX),
        }
    }

    fn seal(&mut self, pt: &[u8]) -> Vec<u8> {
        let mut dg = vec![0u8; pt.len() + 32];
        self.tx.seal(pt, &mut dg).unwrap();
        dg
    }

    fn probe(&mut self) -> Vec<u8> {
        self.probe_at(1)
    }

    fn probe_at(&mut self, sent: u32) -> Vec<u8> {
        let mut pt = vec![0u8; usize::from(D) - 32];
        encode_probe(sent, &mut pt).unwrap();
        self.seal(&pt)
    }

    fn audio(&mut self, epoch: u8, size: usize) -> Vec<u8> {
        self.audio_at(epoch, size, 0, 0)
    }

    fn audio_at(&mut self, epoch: u8, size: usize, capture: u64, position: u64) -> Vec<u8> {
        let opus = vec![0x0Au8; size - 56];
        let mut pt = vec![0u8; size - 32];
        encode_audio(
            1,
            &Audio {
                epoch,
                position,
                capture,
                opus: &opus,
            },
            &mut pt,
        )
        .unwrap();
        self.seal(&pt)
    }

    /// The datagrams of a frame of `len` bytes, valid for CONFIG (24.5):
    /// its bytes are `data_of(fl, len)`.
    fn frame(&mut self, n: u32, len: usize, fl: u8, config: u8) -> Vec<Vec<u8>> {
        self.frame_of(n, &data_of(fl, len), fl, config)
    }

    /// The datagrams of a frame made of `data`.
    fn frame_of(&mut self, n: u32, data: &[u8], fl: u8, config: u8) -> Vec<Vec<u8>> {
        let len = data.len();
        let count = len.div_ceil(F);
        (0..count)
            .map(|k| {
                let h = VideoHead {
                    config,
                    flags: fl,
                    frame: n,
                    fragment: u16::try_from(k).unwrap(),
                    len: u32::try_from(len).unwrap(),
                    capture: u64::from(n) * 33_333,
                };
                let chunk = &data[k * F..((k + 1) * F).min(len)];
                let mut pt = vec![0u8; usize::from(D) - 32];
                encode_video(1, &h, chunk, F, &mut pt).unwrap();
                self.seal(&pt)
            })
            .collect()
    }

    fn read(&mut self, acts: &[Action]) -> Vec<ToT> {
        acts.iter()
            .filter_map(|a| match a {
                Action::Send(dg) => {
                    let mut pt = [0u8; 224];
                    self.rx.open(&dg[..], &mut pt).unwrap();
                    Some(parse_to_t(&pt).unwrap().1)
                }
                _ => None,
            })
            .collect()
    }
}

/// The bytes of a frame of `len` bytes with the flags `fl`, as T sends it
/// for CONFIG (24.5 and 24.6): for a keyframe the descriptor, the
/// parameter sets and an IDR slice; otherwise one slice, not a reference
/// when droppable.
fn data_of(fl: u8, len: usize) -> Vec<u8> {
    let shape = Shape {
        codec: CONFIG.codec,
        width: CONFIG.width,
        height: CONFIG.height,
        fps: CONFIG.fps,
        rotation: CONFIG.rotation,
    };
    let mut v = vec![0u8; len];
    let key = fl & flags::KEYFRAME != 0;
    let n = video_build::frame(&mut v, &shape, key, fl & flags::DROPPABLE != 0, 0, len).unwrap();
    assert_eq!(n, len);
    v
}

fn frames(acts: &[Action]) -> Vec<u32> {
    acts.iter()
        .filter_map(|a| match a {
            Action::Frame(f) => Some(f.head.frame),
            _ => None,
        })
        .collect()
}

fn has(acts: &[Action], want: &Action) -> bool {
    acts.contains(want)
}

/// R with CONFIG 1 and a keyframe delivered, at 10 ms.
fn running() -> (MediaRx, FakeT) {
    let mut r = MediaRx::new(params(false), &T2R, &R2T, 0);
    let mut t = FakeT::new();
    r.handle(1, &Event::Config(CONFIG));
    for dg in t.frame(1, 3000, flags::KEYFRAME, 1) {
        r.handle(5, &Event::Datagram(&dg));
    }
    let acts = r.poll(10);
    assert!(acts.iter().all(|a| !matches!(a, Action::Bye4)));
    (r, t)
}

#[test]
fn punch_until_the_first_datagram_then_reports() {
    let mut r = MediaRx::new(params(false), &T2R, &R2T, 0);
    let mut t = FakeT::new();
    let mut punches = 0;
    for now in (0..350).step_by(10) {
        let acts = r.poll(now);
        punches += t
            .read(&acts)
            .iter()
            .filter(|x| matches!(x, ToT::Punch))
            .count();
    }
    assert_eq!(punches, 4, "at 0, 100, 200 and 300");
    let p = t.probe();
    r.handle(350, &Event::Datagram(&p));
    let mut reports = Vec::new();
    for now in (350..700).step_by(5) {
        for x in t.read(&r.poll(now)) {
            assert!(
                !matches!(x, ToT::Punch),
                "no PUNCH after the first datagram"
            );
            if let ToT::Report(rep) = x {
                reports.push((now, rep));
            }
        }
    }
    let at: Vec<u64> = reports.iter().map(|(n, _)| *n).collect();
    assert_eq!(at, vec![400, 450, 500, 550, 600, 650]);
    assert_eq!(reports[0].1.received, 1);
    assert_eq!(reports[0].1.bytes, 1200);
    assert_eq!(reports[0].1.highest, 0);
    assert_eq!(reports[0].1.interval, 50);
    assert_eq!(reports[1].1.received, 0, "every 50 ms, also without media");
}

#[test]
fn the_firewall_message_after_12_s() {
    let mut r = MediaRx::new(params(false), &T2R, &R2T, 0);
    assert!(!has(&r.poll(11_999), &Action::Firewall));
    assert!(has(&r.poll(12_000), &Action::Firewall));
    assert!(r.ended());
    // With outcome 4 the 12 s count from VIEW_STATE 1, PUNCH from the start.
    let mut r = MediaRx::new(params(true), &T2R, &R2T, 0);
    let mut t = FakeT::new();
    assert!(!has(&r.poll(20_000), &Action::Firewall));
    let acts = r.handle(25_000, &Event::ViewOpen);
    assert!(
        t.read(&acts).contains(&ToT::Punch),
        "PUNCH goes on while the question is shown"
    );
    r.handle(30_000, &Event::ViewOpen);
    assert!(!has(&r.poll(36_999), &Action::Firewall));
    assert!(
        has(&r.poll(37_000), &Action::Firewall),
        "from the first VIEW_STATE 1"
    );
}

#[test]
fn the_fields_of_report() {
    let mut r = MediaRx::new(params(false), &T2R, &R2T, 0);
    let mut t = FakeT::new();
    // R's clock in us plus its origin, low 32 bits.
    let here = |now: u64| u32::try_from((now * 1000 + 0x1234_5678) & 0xFFFF_FFFF).unwrap();
    let a = t.probe_at(here(100) - 5000);
    r.handle(100, &Event::Datagram(&a));
    // One datagram sealed and lost: counter 1.
    let _ = t.probe();
    // Sent 17 ms later, arrived 20 ms later: 3 ms more of queue.
    let b = t.probe_at(here(120) - 8000);
    r.handle(120, &Event::Datagram(&b));
    let reps: Vec<_> = t
        .read(&r.poll(150))
        .into_iter()
        .filter_map(|x| match x {
            ToT::Report(rep) => Some(rep),
            _ => None,
        })
        .collect();
    let rep = reps[0];
    assert_eq!(
        (rep.highest, rep.received, rep.lost, rep.bytes),
        (2, 2, 1, 2400)
    );
    assert_eq!(rep.queue, 30, "units of 100 us");
    assert_eq!(rep.echo, here(120) - 8000);
    assert_eq!(rep.held, 300, "30 ms since the last arrival");
    assert_eq!(rep.interval, 50);
}

#[test]
fn sizes_before_the_tag() {
    let mut r = MediaRx::new(params(false), &T2R, &R2T, 0);
    let mut t = FakeT::new();
    // 300 bytes: neither D nor the A of the Resp nor a known A.
    let dg = t.audio(0, 300);
    r.handle(10, &Event::Datagram(&dg));
    // Still no datagram for R: PUNCH goes on.
    assert!(t.read(&r.poll(100)).contains(&ToT::Punch));
    // 216 bytes, the A of the Resp: it passes the tag, so it is the first
    // datagram of T, also with an epoch not yet announced.
    let mut r2 = MediaRx::new(params(false), &T2R, &R2T, 0);
    let mut t2 = FakeT::new();
    let dg = t2.audio(0, 216);
    let acts = r2.handle(10, &Event::Datagram(&dg));
    assert!(
        !acts
            .iter()
            .any(|x| matches!(x, Action::Audio(_) | Action::Bye4))
    );
    let seen = t2.read(&r2.poll(100));
    assert!(!seen.contains(&ToT::Punch));
    assert!(seen.iter().any(|x| matches!(x, ToT::Report(_))));
    // The same with a known epoch of A 300: accepted.
    let a = AudioParams {
        epoch: 0,
        channels: 1,
        frame_ms: 20,
        bitrate: 96_000,
        a: 296,
        a_group: 428,
    };
    r.handle(110, &Event::AudioParams(a));
    let dg = t.audio(0, 296);
    let acts = r.handle(120, &Event::Datagram(&dg));
    assert!(
        acts.iter()
            .any(|x| matches!(x, Action::Audio(f) if f.params == a))
    );
}

fn ap(epoch: u8, a: u16) -> AudioParams {
    // 128 kbit/s and 10 ms give 216; 256 kbit/s and 20 ms give 696.
    let (bitrate, frame_ms) = if a == 216 {
        (128_000, 10)
    } else {
        (256_000, 20)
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

#[test]
fn the_epochs_of_the_audio() {
    // An AUDIO before any AUDIO_PARAMS is dropped silently, and so is an
    // AUDIO of a new epoch whose A is D (696 with D = 696) that arrives
    // before its AUDIO_PARAMS.
    let mut r = MediaRx::new(
        RxParams {
            d: 696,
            ..params(false)
        },
        &T2R,
        &R2T,
        0,
    );
    let mut t = FakeT::new();
    let early = t.audio(0, 216);
    let acts = r.handle(10, &Event::Datagram(&early));
    assert!(
        !acts
            .iter()
            .any(|x| matches!(x, Action::Audio(_) | Action::Bye4))
    );
    let acts = r.handle(20, &Event::AudioParams(ap(0, 216)));
    assert!(has(&acts, &Action::AudioAck(0)));
    let ok = t.audio(0, 216);
    assert!(
        r.handle(30, &Event::Datagram(&ok))
            .iter()
            .any(|x| matches!(x, Action::Audio(_)))
    );
    let new = t.audio(1, 696);
    let acts = r.handle(40, &Event::Datagram(&new));
    assert!(
        !acts
            .iter()
            .any(|x| matches!(x, Action::Audio(_) | Action::Bye4)),
        "an AUDIO of an epoch not yet announced"
    );
    r.handle(50, &Event::AudioParams(ap(1, 696)));
    let new = t.audio(1, 696);
    assert!(
        r.handle(60, &Event::Datagram(&new))
            .iter()
            .any(|x| matches!(x, Action::Audio(_)))
    );
    // A known epoch in a datagram of another allowed size: BYE 4.
    let wrong = t.audio(1, 216);
    assert!(has(&r.handle(70, &Event::Datagram(&wrong)), &Action::Bye4));
    // The last two epochs: after 2 and 3, epoch 1 is forgotten.
    let mut r = MediaRx::new(params(false), &T2R, &R2T, 0);
    for e in 1..=3 {
        r.handle(10, &Event::AudioParams(ap(e, 216)));
    }
    let old = t.audio(1, 216);
    let acts = r.handle(20, &Event::Datagram(&old));
    assert!(
        !acts
            .iter()
            .any(|x| matches!(x, Action::Audio(_) | Action::Bye4))
    );
    let cur = t.audio(2, 216);
    assert!(
        r.handle(30, &Event::Datagram(&cur))
            .iter()
            .any(|x| matches!(x, Action::Audio(_)))
    );
}

#[test]
fn frames_rebuilt_and_given_in_order() {
    let mut r = MediaRx::new(params(false), &T2R, &R2T, 0);
    let mut t = FakeT::new();
    r.handle(1, &Event::Config(CONFIG));
    let mut key = t.frame(1, 3000, flags::KEYFRAME, 1);
    key.reverse();
    let p2 = t.frame(2, 500, 0, 1);
    let p3 = t.frame(3, 2 * F, 0, 1);
    // Frame 3 complete before frame 2 begins: given after 1, and 2 only
    // when it completes (it had begun before 3 was given? no: it begins
    // after, so 3 goes first).
    let mut out = Vec::new();
    for dg in key.iter().chain(&p3) {
        out.extend(r.handle(5, &Event::Datagram(dg)));
    }
    out.extend(r.poll(6));
    assert_eq!(frames(&out), vec![1, 3]);
    let f1 = out
        .iter()
        .find_map(|a| match a {
            Action::Frame(f) if f.head.frame == 1 => Some(f.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(f1.data.len(), 3000);
    assert_eq!(f1.data, data_of(flags::KEYFRAME, 3000));
    // Frame 2 after 3: older than what was given, ignored.
    let late: Vec<Action> = p2
        .iter()
        .flat_map(|dg| r.handle(7, &Event::Datagram(dg)))
        .collect();
    assert!(frames(&late).is_empty());
    // A frame begun waits for the ones after it.
    let p4 = t.frame(4, 2 * F, 0, 1);
    let p5 = t.frame(5, 100, 0, 1);
    let mut out = r.handle(8, &Event::Datagram(&p4[0]));
    out.extend(r.handle(8, &Event::Datagram(&p5[0])));
    out.extend(r.poll(8));
    assert!(frames(&out).is_empty(), "5 waits for 4");
    out = r.handle(9, &Event::Datagram(&p4[1]));
    out.extend(r.poll(9));
    assert_eq!(frames(&out), vec![4, 5]);
}

#[test]
fn inconsistencies_close_with_bye_4() {
    // A fragment that changes L.
    let (mut r, mut t) = running();
    let a = t.frame(2, 2 * F, 0, 1);
    let b = t.frame(2, 2 * F + 1, 0, 1);
    r.handle(20, &Event::Datagram(&a[0]));
    assert!(has(&r.handle(21, &Event::Datagram(&b[1])), &Action::Bye4));
    // Only the flag 08 may change.
    let (mut r, mut t) = running();
    let a = t.frame(2, 2 * F, 0, 1);
    let b = t.frame(2, 2 * F, flags::RETRANSMISSION, 1);
    r.handle(20, &Event::Datagram(&a[0]));
    let acts = r.handle(21, &Event::Datagram(&b[1]));
    assert_eq!(frames(&acts), vec![2]);
    let b = t.frame(3, 2 * F, flags::DROPPABLE, 1);
    let a = t.frame(3, 2 * F, 0, 1);
    r.handle(22, &Event::Datagram(&a[0]));
    assert!(has(&r.handle(23, &Event::Datagram(&b[1])), &Action::Bye4));
    // A descriptor that is not that of CONFIG.
    let mut r = MediaRx::new(params(false), &T2R, &R2T, 0);
    r.handle(
        1,
        &Event::Config(Config {
            width: 1920,
            ..CONFIG
        }),
    );
    let mut t = FakeT::new();
    let acts: Vec<Action> = t
        .frame(1, 100, flags::KEYFRAME, 1)
        .iter()
        .flat_map(|dg| r.handle(5, &Event::Datagram(dg)))
        .collect();
    assert!(has(&acts, &Action::Bye4));
    // A VIDEO whose format fails after the tag (flags 01 and 04).
    let (mut r, mut t) = running();
    let h = VideoHead {
        config: 1,
        flags: flags::KEYFRAME | flags::DROPPABLE,
        frame: 9,
        fragment: 0,
        len: 10,
        capture: 0,
    };
    let mut pt = vec![0u8; usize::from(D) - 32];
    encode_video(1, &VideoHead { flags: 0, ..h }, &[1; 10], F, &mut pt).unwrap();
    pt[7] = h.flags;
    let dg = t.seal(&pt);
    assert!(has(&r.handle(30, &Event::Datagram(&dg)), &Action::Bye4));
}

fn nacks(t: &mut FakeT, acts: &[Action]) -> Vec<Vec<(u32, u16, u16)>> {
    t.read(acts)
        .into_iter()
        .filter_map(|x| match x {
            ToT::Nack(n) => Some(
                n.entries()
                    .iter()
                    .map(|e| (e.frame, e.first, e.count))
                    .collect(),
            ),
            _ => None,
        })
        .collect()
}

#[test]
fn nack_and_its_timing() {
    let (mut r, mut t) = running();
    r.handle(11, &Event::Rtt(40));
    let f = t.frame(2, 5 * F, 0, 1);
    r.handle(100, &Event::Datagram(&f[0]));
    r.handle(100, &Event::Datagram(&f[2]));
    assert!(nacks(&mut t, &r.poll(104)).is_empty(), "not before 5 ms");
    let n = nacks(&mut t, &r.poll(105));
    assert_eq!(n, vec![vec![(2, 1, 1), (2, 3, 2)]]);
    // Not again before the RTT plus 5 ms; then once more, and no more.
    assert!(nacks(&mut t, &r.poll(149)).is_empty());
    assert_eq!(nacks(&mut t, &r.poll(150)).len(), 1);
    assert!(nacks(&mut t, &r.poll(300)).is_empty(), "at most twice");
    // The retransmissions complete it.
    let mut out = Vec::new();
    for k in [1usize, 3, 4] {
        out.extend(r.handle(310, &Event::Datagram(&f[k])));
    }
    assert_eq!(frames(&out), vec![2]);
    // Three datagrams later, before 5 ms.
    let g = t.frame(3, 3 * F, 0, 1);
    let h = t.frame(4, 4 * F, 0, 1);
    let mut out = r.handle(400, &Event::Datagram(&g[0]));
    for dg in &h[..3] {
        out.extend(r.handle(401, &Event::Datagram(dg)));
    }
    let n = nacks(&mut t, &out);
    assert_eq!(n, vec![vec![(3, 1, 2)]], "after the third datagram");
}

#[test]
fn at_most_27_entries_and_one_nack_every_5_ms() {
    let (mut r, mut t) = running();
    // Frame 2: 30 holes (fragments 1, 3, ..., 59 lost); frame 3: one.
    let f = t.frame(2, 60 * F, 0, 1);
    for dg in f.iter().step_by(2) {
        r.handle(100, &Event::Datagram(dg));
    }
    let g = t.frame(3, 2 * F, 0, 1);
    r.handle(100, &Event::Datagram(&g[0]));
    let n = nacks(&mut t, &r.poll(105));
    assert_eq!(n.len(), 1);
    assert_eq!(n[0].len(), 27);
    assert!(n[0].iter().all(|e| e.0 == 2 && e.2 == 1));
    assert!(nacks(&mut t, &r.poll(109)).is_empty(), "one every 5 ms");
    assert_eq!(nacks(&mut t, &r.poll(110)), vec![vec![(3, 1, 1)]]);
}

#[test]
fn abandon_recover_and_the_next_keyframe() {
    let (mut r, mut t) = running();
    // A start of the reports: the first datagram was the keyframe.
    let lost = t.frame(2, 3 * F, 0, 1);
    r.handle(100, &Event::Datagram(&lost[0]));
    let after = t.frame(3, 100, 0, 1);
    let acts = r.handle(110, &Event::Datagram(&after[0]));
    assert!(frames(&acts).is_empty(), "3 waits for 2");
    r.handle(900, &Event::Datagram(&lost[1]));
    // At 1 s from its first fragment (not from its last) frame 2 is
    // abandoned: RECOVER 1, and frame 3, which may refer to it, is not
    // given; REPORT says 3 is the last complete frame.
    let acts = r.poll(1100);
    assert!(frames(&acts).is_empty());
    let seen = t.read(&acts);
    assert!(
        seen.iter()
            .any(|x| matches!(x, ToT::Report(rep) if rep.last_frame == 3))
    );
    let rec: Vec<ToT> = seen
        .into_iter()
        .filter(|x| matches!(x, ToT::Recover(_)))
        .collect();
    assert_eq!(rec.len(), 1);
    let ToT::Recover(c) = rec[0] else { panic!() };
    assert_eq!((c.reason, c.last_good, c.config), (1, 1, 1));
    // Again at most every 500 ms while it lasts.
    let again = |r: &mut MediaRx, t: &mut FakeT, now| {
        t.read(&r.poll(now))
            .iter()
            .filter(|x| matches!(x, ToT::Recover(_)))
            .count()
    };
    assert_eq!(again(&mut r, &mut t, 1599), 0);
    assert_eq!(again(&mut r, &mut t, 1600), 1);
    // P-frames are dropped until a keyframe.
    let p = t.frame(4, 100, 0, 1);
    assert!(frames(&r.handle(1700, &Event::Datagram(&p[0]))).is_empty());
    let mut out = Vec::new();
    for dg in t.frame(5, 2000, flags::KEYFRAME, 1) {
        out.extend(r.handle(1800, &Event::Datagram(&dg)));
    }
    let p = t.frame(6, 100, 0, 1);
    out.extend(r.handle(1810, &Event::Datagram(&p[0])));
    assert_eq!(frames(&out), vec![5, 6]);
    assert_eq!(again(&mut r, &mut t, 3000), 0, "no more RECOVER");
    // A droppable frame lost breaks nothing.
    let d = t.frame(7, 2 * F, flags::DROPPABLE, 1);
    r.handle(3000, &Event::Datagram(&d[0]));
    r.poll(4000);
    let p = t.frame(8, 100, 0, 1);
    assert_eq!(frames(&r.handle(4010, &Event::Datagram(&p[0]))), vec![8]);
}

#[test]
fn recover_3_for_the_first_keyframe() {
    let mut r = MediaRx::new(params(false), &T2R, &R2T, 0);
    let mut t = FakeT::new();
    r.handle(1, &Event::Config(CONFIG));
    let p = t.frame(1, 100, 0, 1);
    let acts = r.handle(100, &Event::Datagram(&p[0]));
    assert!(frames(&acts).is_empty(), "no P-frame before a keyframe");
    let count = |r: &mut MediaRx, t: &mut FakeT, now| {
        t.read(&r.poll(now))
            .into_iter()
            .filter(|x| matches!(x, ToT::Recover(c) if c.reason == 3))
            .count()
    };
    assert_eq!(count(&mut r, &mut t, 499), 0, "not before 400 ms");
    assert_eq!(count(&mut r, &mut t, 500), 1);
}

#[test]
fn the_limits_of_the_incomplete_frames() {
    let (mut r, mut t) = running();
    // 256 frames begun; the 257th is dropped at its first fragment.
    for n in 2..258u32 {
        let f = t.frame(n, 2 * F, flags::DROPPABLE, 1);
        r.handle(20, &Event::Datagram(&f[0]));
    }
    assert_eq!(r.incomplete(), (256, 256 * 2 * F));
    let f = t.frame(258, 2 * F, flags::DROPPABLE, 1);
    r.handle(21, &Event::Datagram(&f[0]));
    assert_eq!(r.incomplete(), (256, 256 * 2 * F));
    // Counted for L: six frames of L_max fit in 64,000,000 bytes, not seven.
    let (mut r, mut t) = running();
    let lmax = F * 8192;
    for n in 2..10u32 {
        let h = VideoHead {
            config: 1,
            flags: flags::DROPPABLE,
            frame: n,
            fragment: 0,
            len: u32::try_from(lmax).unwrap(),
            capture: 0,
        };
        let mut pt = vec![0u8; usize::from(D) - 32];
        encode_video(1, &h, &vec![1u8; F], F, &mut pt).unwrap();
        let dg = t.seal(&pt);
        r.handle(20, &Event::Datagram(&dg));
    }
    assert_eq!(r.incomplete(), (6, 6 * lmax));
}

#[test]
fn the_frames_waiting_for_the_decoder() {
    let (mut r, mut t) = running();
    assert_eq!(r.waiting(), (1, 3000));
    let mut given = 0;
    for n in 2..200u32 {
        let f = t.frame(n, 10, 0, 1);
        given += frames(&r.handle(20, &Event::Datagram(&f[0]))).len();
    }
    assert_eq!(given, 179, "180 waiting at most");
    // The decoder takes two; one more passes, but 181 broke the chain.
    r.handle(30, &Event::Decoded(3000));
    r.handle(30, &Event::Decoded(10));
    let f = t.frame(200, 10, 0, 1);
    assert!(
        frames(&r.handle(31, &Event::Datagram(&f[0]))).is_empty(),
        "until a keyframe"
    );
    let mut out = Vec::new();
    for dg in t.frame(201, 100, flags::KEYFRAME, 1) {
        out.extend(r.handle(32, &Event::Datagram(&dg)));
    }
    assert_eq!(frames(&out), vec![201]);
}

#[test]
fn a_configuration_not_yet_seen_waits_500_ms() {
    let (mut r, mut t) = running();
    let k = t.frame(2, 100, flags::KEYFRAME, 2);
    let acts = r.handle(100, &Event::Datagram(&k[0]));
    assert!(frames(&acts).is_empty());
    let acts = r.handle(
        400,
        &Event::Config(Config {
            configuration: 2,
            ..CONFIG
        }),
    );
    assert_eq!(frames(&acts), vec![2]);
    // Another one whose CONFIG comes too late: dropped, no BYE.
    let k = t.frame(3, 100, flags::KEYFRAME, 3);
    r.handle(1000, &Event::Datagram(&k[0]));
    let acts = r.poll(1501);
    assert!(frames(&acts).is_empty() && !has(&acts, &Action::Bye4));
    let acts = r.handle(
        1600,
        &Event::Config(Config {
            configuration: 3,
            ..CONFIG
        }),
    );
    assert!(frames(&acts).is_empty());
    // A frame of a configuration no longer in force: dropped.
    let p = t.frame(4, 100, 0, 2);
    assert!(frames(&r.handle(1700, &Event::Datagram(&p[0]))).is_empty());
}

#[test]
fn the_old_index_of_a_rekey() {
    let (mut r, mut t) = running();
    let keys = MediaKeys {
        tx_index: 33,
        tx_key: Secret::new([0x91; 32]),
        rx_index: 44,
        rx_key: Secret::new([0x92; 32]),
    };
    r.handle(100, &Event::MediaKeys(&keys));
    // Old datagrams still pass.
    let p = t.frame(2, 10, 0, 1);
    assert_eq!(frames(&r.handle(200, &Event::Datagram(&p[0]))), vec![2]);
    // The first with the new index ends the old one.
    let mut new_t = FakeT {
        tx: UnicastTx::new(&[0x92; 32], 44),
        rx: UnicastRx::new(&[0x91; 32], 33),
    };
    let p = new_t.frame(3, 10, 0, 1);
    assert_eq!(frames(&r.handle(300, &Event::Datagram(&p[0]))), vec![3]);
    let p = t.frame(4, 10, 0, 1);
    assert!(frames(&r.handle(310, &Event::Datagram(&p[0]))).is_empty());
    // R's datagrams go with the new key to the new index.
    let reps = new_t.read(&r.poll(400));
    assert!(!reps.is_empty());
    // And without a new datagram the old one ends after 2 s.
    let (mut r, mut t) = running();
    r.handle(100, &Event::MediaKeys(&keys));
    let p = t.frame(2, 10, 0, 1);
    assert!(frames(&r.handle(2101, &Event::Datagram(&p[0]))).is_empty());
}

#[test]
fn a_new_configuration_starts_with_a_keyframe() {
    let (mut r, mut t) = running();
    r.handle(
        20,
        &Event::Config(Config {
            configuration: 2,
            ..CONFIG
        }),
    );
    let p = t.frame(2, 100, 0, 2);
    let acts = r.handle(30, &Event::Datagram(&p[0]));
    assert!(frames(&acts).is_empty());
    let rec: Vec<ToT> = t
        .read(&acts)
        .into_iter()
        .filter(|x| matches!(x, ToT::Recover(_)))
        .collect();
    assert!(matches!(rec[..], [ToT::Recover(c)] if c.reason == 1 && c.config == 2));
    let mut out = Vec::new();
    for dg in t.frame(3, 100, flags::KEYFRAME, 2) {
        out.extend(r.handle(40, &Event::Datagram(&dg)));
    }
    let p = t.frame(4, 100, 0, 2);
    out.extend(r.handle(41, &Event::Datagram(&p[0])));
    assert_eq!(frames(&out), vec![3, 4]);
}

#[test]
fn a_held_frame_never_goes_after_a_later_one() {
    let (mut r, mut t) = running();
    let k = t.frame(2, 100, flags::KEYFRAME, 2);
    assert!(frames(&r.handle(20, &Event::Datagram(&k[0]))).is_empty());
    let p = t.frame(3, 100, 0, 1);
    assert_eq!(frames(&r.handle(30, &Event::Datagram(&p[0]))), vec![3]);
    let acts = r.handle(
        40,
        &Event::Config(Config {
            configuration: 2,
            ..CONFIG
        }),
    );
    assert!(frames(&acts).is_empty());
    assert_eq!(r.held(), (0, 0));
    assert_eq!(r.waiting(), (2, 3100));
}

#[test]
fn a_decoder_error_asks_for_a_keyframe() {
    let (mut r, mut t) = running();
    let acts = r.handle(50, &Event::DecoderError);
    let rec: Vec<ToT> = t
        .read(&acts)
        .into_iter()
        .filter(|x| matches!(x, ToT::Recover(_)))
        .collect();
    assert!(matches!(rec[..], [ToT::Recover(c)] if c.reason == 2 && c.last_good == 1));
    let p = t.frame(2, 100, 0, 1);
    assert!(frames(&r.handle(60, &Event::Datagram(&p[0]))).is_empty());
    let k = t.frame(3, 100, flags::KEYFRAME, 1);
    assert_eq!(frames(&r.handle(70, &Event::Datagram(&k[0]))), vec![3]);
}

const GK: [u8; 32] = [0x55; 32];
const TK: [u8; 32] = [0x66; 32];
const GID: u32 = 0x0102_0304;
const ADDR: GroupAddr = GroupAddr::V4([239, 255, 7, 9]);
/// The origin of the instants of the group, against that of the session
/// (`FakeT` uses 0): R learns it while it joins.
const G_ORIGIN: u64 = 0x7777_0000_0000;

fn group_record(group: u32, epoch: u32, dg: u16, addr: GroupAddr) -> [u8; 100] {
    let g = GroupFrame {
        group,
        epoch,
        next: 0,
        key: &GK,
        tag_key: &TK,
        slot: 3,
        addr,
        dg,
    };
    *g.encode().unwrap()
}

/// The group of T played by hand: one epoch, Dg 1100.
struct FakeGroup {
    tx: GroupTx,
    rng: TestRng,
}

impl FakeGroup {
    fn new(epoch: u32) -> Self {
        let mut tx = GroupTx::new(GID, epoch, &GK, 0);
        tx.set_slot(3, Some(&TK)).unwrap();
        Self {
            tx,
            rng: TestRng::new(b"group"),
        }
    }

    /// The datagrams of a frame on the group (Fg = 1100 - 190), with the
    /// capture instant of the group.
    fn frame(&mut self, n: u32, len: usize, fl: u8) -> Vec<Vec<u8>> {
        let fg = 1100 - 190;
        let data = data_of(fl, len);
        (0..len.div_ceil(fg))
            .map(|k| {
                let h = VideoHead {
                    config: 1,
                    flags: fl,
                    frame: n,
                    fragment: u16::try_from(k).unwrap(),
                    len: u32::try_from(len).unwrap(),
                    capture: u64::from(n) * 33_333 + G_ORIGIN,
                };
                let mut pt = vec![0u8; 1100 - 164];
                encode_video(1, &h, &data[k * fg..((k + 1) * fg).min(len)], fg, &mut pt).unwrap();
                self.seal(&pt)
            })
            .collect()
    }

    fn seal(&mut self, pt: &[u8]) -> Vec<u8> {
        let mut dg = vec![0u8; pt.len() + 164];
        self.tx.seal(pt, &mut self.rng, &mut dg).unwrap();
        dg
    }

    /// An AUDIO of the group of `size` bytes, with the instant and the
    /// position of the group.
    fn audio(&mut self, epoch: u8, size: usize, capture: u64, position: u64) -> Vec<u8> {
        let opus = vec![0x0Bu8; size - 188];
        let mut pt = vec![0u8; size - 164];
        encode_audio(
            1,
            &Audio {
                epoch,
                position: position.wrapping_add(P_ORIGIN),
                capture: capture.wrapping_add(G_ORIGIN),
                opus: &opus,
            },
            &mut pt,
        )
        .unwrap();
        self.seal(&pt)
    }
}

/// The origin of the positions of the group, against that of the session.
const P_ORIGIN: u64 = 0x0505_0000_0000;

fn joiner() -> (MediaRx, FakeT) {
    let mut r = MediaRx::new(
        RxParams {
            can_join: true,
            ..params(false)
        },
        &T2R,
        &R2T,
        0,
    );
    let mut t = FakeT::new();
    r.handle(1, &Event::Config(CONFIG));
    for dg in t.frame(1, 3000, flags::KEYFRAME, 1) {
        r.handle(5, &Event::Datagram(&dg));
    }
    (r, t)
}

#[test]
fn group_checks_that_close_with_bye_4() {
    let ok = group_record(GID, 1, 1100, ADDR);
    // An R that did not say it can join.
    let (mut r, _) = running();
    assert!(r.handle(10, &Event::Group(&ok)).contains(&Action::Bye4));
    // Dg above the D of the session (sections 23.5 and 27.3), by one; D itself is
    // allowed.
    let (mut r, _) = joiner();
    assert!(
        r.handle(10, &Event::Group(&group_record(GID, 1, D + 1, ADDR)))
            .contains(&Action::Bye4)
    );
    let (mut r, _) = joiner();
    assert!(
        r.handle(10, &Event::Group(&group_record(GID, 1, D, ADDR)))
            .contains(&Action::JoinGroup(ADDR))
    );
    // Another id; the same id at another address; an epoch that
    // does not grow.
    let (mut r, _) = joiner();
    assert!(
        r.handle(10, &Event::Group(&ok))
            .contains(&Action::JoinGroup(ADDR))
    );
    assert!(
        r.handle(11, &Event::Group(&group_record(GID + 1, 2, 1100, ADDR)))
            .contains(&Action::Bye4)
    );
    let (mut r, _) = joiner();
    r.handle(10, &Event::Group(&ok));
    let other = GroupAddr::V4([239, 255, 7, 10]);
    assert!(
        r.handle(11, &Event::Group(&group_record(GID, 2, 1100, other)))
            .contains(&Action::Bye4)
    );
    let (mut r, _) = joiner();
    r.handle(10, &Event::Group(&group_record(GID, 2, 1100, ADDR)));
    assert!(r.handle(11, &Event::Group(&ok)).contains(&Action::Bye4));
    let (mut r, _) = joiner();
    r.handle(10, &Event::Group(&ok));
    assert!(
        r.handle(11, &Event::Group(&ok)).contains(&Action::Bye4),
        "the same epoch again"
    );
    // PATH 1 before GROUP_ACK; PATH 0 without a group is nothing.
    let (mut r, _) = joiner();
    assert!(!r.handle(10, &Event::Path(0)).contains(&Action::Bye4));
    r.handle(11, &Event::Group(&ok));
    assert!(r.handle(12, &Event::Path(1)).contains(&Action::Bye4));
}

#[test]
fn joining_learns_the_origins_then_group_ack_then_path_1() {
    let (mut r, mut t) = joiner();
    let mut g = FakeGroup::new(1);
    r.handle(10, &Event::Group(&group_record(GID, 1, 1100, ADDR)));
    // Frame 2 by both paths: while it joins, only the unicast one counts.
    let mut out = Vec::new();
    for dg in g.frame(2, 2500, 0) {
        out.extend(r.handle(20, &Event::GroupDatagram(&dg)));
    }
    assert!(
        frames(&out).is_empty(),
        "the group is not used before PATH 1"
    );
    for dg in t.frame(2, 2500, 0, 1) {
        out.extend(r.handle(21, &Event::Datagram(&dg)));
    }
    assert_eq!(frames(&out), vec![2]);
    assert!(
        !out.iter().any(|a| matches!(a, Action::GroupAck { .. })),
        "not before 100 ms"
    );
    // 100 ms after its first datagram of the group: GROUP_ACK.
    let dg = g.frame(3, 100, flags::DROPPABLE);
    let acts = r.handle(130, &Event::GroupDatagram(&dg[0]));
    assert!(acts.contains(&Action::GroupAck {
        group: GID,
        epoch: 1
    }));
    assert!(
        frames(&acts).is_empty(),
        "nothing of the group before PATH 1, also with the origins known"
    );
    // PATH 1: from now the group, with the capture of the session.
    r.handle(140, &Event::Path(1));
    assert!(r.in_group());
    let mut out = Vec::new();
    for dg in g.frame(4, 2500, 0) {
        out.extend(r.handle(150, &Event::GroupDatagram(&dg)));
    }
    let got: Vec<_> = out
        .iter()
        .filter_map(|a| match a {
            Action::Frame(f) => Some(f),
            _ => None,
        })
        .collect();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].head.frame, 4);
    assert_eq!(
        got[0].head.capture,
        4 * 33_333,
        "in the origin of the session"
    );
    assert_eq!(got[0].data, data_of(0, 2500));
    // PATH 0: back to unicast, the group no longer read nor joined again.
    let acts = r.handle(160, &Event::Path(0));
    assert!(acts.contains(&Action::LeaveGroup));
    let dg = g.frame(5, 100, 0);
    assert!(frames(&r.handle(170, &Event::GroupDatagram(&dg[0]))).is_empty());
    let acts = r.handle(180, &Event::Group(&group_record(GID, 2, 1100, ADDR)));
    assert!(!acts.contains(&Action::Bye4) && !acts.contains(&Action::JoinGroup(ADDR)));
}

#[test]
fn a_retransmission_of_a_frame_not_begun_is_dropped() {
    let (mut r, mut t) = running();
    let f = t.frame(2, 2 * F, flags::RETRANSMISSION, 1);
    let acts = r.handle(20, &Event::Datagram(&f[1]));
    assert!(frames(&acts).is_empty() && !acts.contains(&Action::Bye4));
    assert_eq!(r.incomplete(), (0, 0));
    // A first copy begins it, and then a retransmission completes it.
    let g = t.frame(3, 2 * F, 0, 1);
    r.handle(30, &Event::Datagram(&g[0]));
    let h = t.frame(3, 2 * F, flags::RETRANSMISSION, 1);
    assert_eq!(frames(&r.handle(31, &Event::Datagram(&h[1]))), vec![3]);
}

/// An R in the group: GROUP of epoch 1 (Dg 1100), the origins learned from
/// frame 2 by both paths, `GROUP_ACK`, PATH 1 at 140; with audio of epoch 0
/// (A 216, Ag 348) if asked.
fn member(audio: bool) -> (MediaRx, FakeT, FakeGroup) {
    let (mut r, mut t) = joiner();
    let mut g = FakeGroup::new(1);
    if audio {
        r.handle(6, &Event::AudioParams(ap(0, 216)));
    }
    r.handle(10, &Event::Group(&group_record(GID, 1, 1100, ADDR)));
    for dg in g.frame(2, 2500, 0) {
        r.handle(20, &Event::GroupDatagram(&dg));
    }
    for dg in t.frame(2, 2500, 0, 1) {
        r.handle(21, &Event::Datagram(&dg));
    }
    if audio {
        r.handle(22, &Event::GroupDatagram(&g.audio(0, 348, 40_000, 960)));
        r.handle(23, &Event::Datagram(&t.audio_at(0, 216, 40_000, 960)));
    }
    let dg = g.frame(3, 100, flags::DROPPABLE);
    let acts = r.handle(130, &Event::GroupDatagram(&dg[0]));
    assert!(acts.iter().any(|a| matches!(a, Action::GroupAck { .. })));
    assert!(!r.handle(140, &Event::Path(1)).contains(&Action::Bye4));
    assert!(r.in_group());
    (r, t, g)
}

fn audio_given(acts: &[Action]) -> Vec<(u64, u64)> {
    acts.iter()
        .filter_map(|a| match a {
            Action::Audio(f) => Some((f.capture, f.position)),
            _ => None,
        })
        .collect()
}

#[test]
fn group_ack_waits_for_both_differences() {
    // Without a frame by both paths R knows no difference of the instants,
    // and does not answer (section 27.8).
    let (mut r, mut t) = joiner();
    let mut g = FakeGroup::new(1);
    r.handle(10, &Event::Group(&group_record(GID, 1, 1100, ADDR)));
    let mut acts = Vec::new();
    for n in 2..8u32 {
        for dg in g.frame(n, 500, flags::DROPPABLE) {
            acts.extend(r.handle(40 * u64::from(n) - 60, &Event::GroupDatagram(&dg)));
        }
    }
    acts.extend(r.poll(300));
    assert!(!acts.iter().any(|a| matches!(a, Action::GroupAck { .. })));
    // One of them by unicast too: now it knows it.
    let mut acts = Vec::new();
    for dg in t.frame(7, 500, flags::DROPPABLE, 1) {
        acts.extend(r.handle(310, &Event::Datagram(&dg)));
    }
    acts.extend(r.poll(311));
    assert!(acts.iter().any(|a| matches!(a, Action::GroupAck { .. })));
    // With AUDIO seen on the group, also the difference of the positions.
    let (mut r, mut t) = joiner();
    let mut g = FakeGroup::new(1);
    r.handle(6, &Event::AudioParams(ap(0, 216)));
    r.handle(10, &Event::Group(&group_record(GID, 1, 1100, ADDR)));
    for dg in g.frame(2, 2500, 0) {
        r.handle(20, &Event::GroupDatagram(&dg));
    }
    for dg in t.frame(2, 2500, 0, 1) {
        r.handle(21, &Event::Datagram(&dg));
    }
    let mut acts = r.handle(30, &Event::GroupDatagram(&g.audio(0, 348, 40_000, 960)));
    let dg = g.frame(3, 100, flags::DROPPABLE);
    acts.extend(r.handle(130, &Event::GroupDatagram(&dg[0])));
    acts.extend(r.poll(200));
    assert!(!acts.iter().any(|a| matches!(a, Action::GroupAck { .. })));
    let mut acts = r.handle(210, &Event::Datagram(&t.audio_at(0, 216, 40_000, 960)));
    acts.extend(r.poll(211));
    assert!(acts.iter().any(|a| matches!(a, Action::GroupAck { .. })));
}

#[test]
fn the_audio_by_both_paths_once_with_the_positions_of_the_session() {
    // Before PATH 1 the audio of the group is not given, only the unicast
    // one; after it, the group one with the positions of the session, and
    // a unicast copy of the same frame is not given again.
    let (mut r, mut t) = joiner();
    let mut g = FakeGroup::new(1);
    r.handle(6, &Event::AudioParams(ap(0, 216)));
    r.handle(10, &Event::Group(&group_record(GID, 1, 1100, ADDR)));
    for dg in g.frame(2, 2500, 0) {
        r.handle(20, &Event::GroupDatagram(&dg));
    }
    for dg in t.frame(2, 2500, 0, 1) {
        r.handle(21, &Event::Datagram(&dg));
    }
    r.handle(22, &Event::GroupDatagram(&g.audio(0, 348, 40_000, 960)));
    let acts = r.handle(23, &Event::Datagram(&t.audio_at(0, 216, 40_000, 960)));
    assert_eq!(audio_given(&acts), vec![(40_000, 960)]);
    let acts = r.handle(60, &Event::GroupDatagram(&g.audio(0, 348, 60_000, 1920)));
    assert!(audio_given(&acts).is_empty(), "the group before PATH 1");
    let dg = g.frame(3, 100, flags::DROPPABLE);
    r.handle(130, &Event::GroupDatagram(&dg[0]));
    r.handle(140, &Event::Path(1));
    let acts = r.handle(150, &Event::GroupDatagram(&g.audio(0, 348, 80_000, 2880)));
    assert_eq!(audio_given(&acts), vec![(80_000, 2880)]);
    let acts = r.handle(151, &Event::Datagram(&t.audio_at(0, 216, 80_000, 2880)));
    assert!(audio_given(&acts).is_empty(), "once");
    let acts = r.handle(160, &Event::Datagram(&t.audio_at(0, 216, 100_000, 3840)));
    assert_eq!(audio_given(&acts), vec![(100_000, 3840)]);
    let acts = r.handle(161, &Event::GroupDatagram(&g.audio(0, 348, 100_000, 3840)));
    assert!(audio_given(&acts).is_empty(), "once, the other way");
}

#[test]
fn a_group_audio_of_another_allowed_size_closes() {
    // An AUDIO of the group must be of the Ag of its epoch: one padded to
    // Dg passes the size and closes after the tag.
    let (mut r, _, mut g) = member(true);
    let acts = r.handle(150, &Event::GroupDatagram(&g.audio(0, 1100, 50_000, 960)));
    assert!(acts.contains(&Action::Bye4));
    // A size that is none of those in use is dropped before the tag.
    let (mut r, _, mut g) = member(false);
    let h = VideoHead {
        config: 1,
        flags: flags::DROPPABLE,
        frame: 9,
        fragment: 0,
        len: 100,
        capture: 9 * 33_333 + G_ORIGIN,
    };
    let mut pt = vec![0u8; 1000 - 164];
    encode_video(1, &h, &[1u8; 100], 1000 - 190, &mut pt).unwrap();
    let dg = g.seal(&pt);
    let acts = r.handle(150, &Event::GroupDatagram(&dg));
    assert!(!acts.contains(&Action::Bye4) && frames(&acts).is_empty());
}

#[test]
fn eight_epochs_kept_and_never_an_older_one_again() {
    let (mut r, _, _) = member(false);
    // A member answers every GROUP at once (27.7).
    for e in 2..=9 {
        let acts = r.handle(150, &Event::Group(&group_record(GID, e, 1100, ADDR)));
        assert!(acts.contains(&Action::GroupAck {
            group: GID,
            epoch: e
        }));
    }
    // Nine epochs: the first is no longer kept.
    let mut g1 = FakeGroup::new(1);
    for _ in 0..4 {
        g1.frame(0, 100, flags::DROPPABLE);
    }
    let dg = g1.frame(10, 100, flags::DROPPABLE);
    assert!(frames(&r.handle(160, &Event::GroupDatagram(&dg[0]))).is_empty());
    let mut g2 = FakeGroup::new(2);
    let dg = g2.frame(10, 100, flags::DROPPABLE);
    assert_eq!(
        frames(&r.handle(161, &Event::GroupDatagram(&dg[0]))),
        vec![10]
    );
    // Epoch 3 in use: epoch 2 is dropped, T never goes back.
    let mut g3 = FakeGroup::new(3);
    let dg = g3.frame(11, 100, flags::DROPPABLE);
    assert_eq!(
        frames(&r.handle(162, &Event::GroupDatagram(&dg[0]))),
        vec![11]
    );
    let dg = g2.frame(12, 100, flags::DROPPABLE);
    assert!(frames(&r.handle(163, &Event::GroupDatagram(&dg[0]))).is_empty());
}

#[test]
fn a_unicast_retransmission_with_the_other_size_is_dropped() {
    // Frame 7 begun in unicast with F; a retransmission of its second
    // fragment cut with the Fg of the group does not parse with F and does
    // with Fg: dropped, not BYE 4 (section 27.8).
    let (mut r, mut t, _) = member(false);
    let len = 2 * 910;
    let first = t.frame(7, len, 0, 1);
    assert!(frames(&r.handle(150, &Event::Datagram(&first[0]))).is_empty());
    let h = VideoHead {
        config: 1,
        flags: flags::RETRANSMISSION,
        frame: 7,
        fragment: 1,
        len: u32::try_from(len).unwrap(),
        capture: 7 * 33_333,
    };
    let data = data_of(0, len)[910..].to_vec();
    let mut pt = vec![0u8; usize::from(D) - 32];
    encode_video(1, &h, &data, 910, &mut pt).unwrap();
    let dg = t.seal(&pt);
    let acts = r.handle(151, &Event::Datagram(&dg));
    assert!(!acts.contains(&Action::Bye4) && frames(&acts).is_empty());
    // The one cut with F completes it.
    let again = t.frame(7, len, flags::RETRANSMISSION, 1);
    assert_eq!(frames(&r.handle(152, &Event::Datagram(&again[1]))), vec![7]);
}

#[test]
fn the_counts_of_report_with_a_counter_for_each_path() {
    // Unicast counters far above those of the group: the losses are the
    // gaps of each counter, 3 on the group here (25.2 and 27.8).
    let (mut r, mut t, mut g) = member(false);
    let mut acts = Vec::new();
    for k in 0..60u64 {
        acts.extend(r.handle(150 + k, &Event::Datagram(&t.probe())));
    }
    for k in 0..12u32 {
        let dg = g.frame(20 + k, 100, flags::DROPPABLE);
        if (5..8).contains(&k) {
            continue;
        }
        acts.extend(r.handle(220 + u64::from(k), &Event::GroupDatagram(&dg[0])));
        acts.extend(r.handle(221 + u64::from(k), &Event::Datagram(&t.probe())));
    }
    for now in (240..600).step_by(10) {
        acts.extend(r.poll(now));
    }
    let lost: u32 = t
        .read(&acts)
        .iter()
        .filter_map(|x| match x {
            ToT::Report(r) => Some(u32::from(r.lost)),
            _ => None,
        })
        .sum();
    assert_eq!(lost, 3);
}

/// The datagrams of a frame given whole, and what R did with them.
fn give(r: &mut MediaRx, t: &mut FakeT, n: u32, data: &[u8], fl: u8) -> Vec<Action> {
    let mut out = Vec::new();
    for dg in t.frame_of(n, data, fl, 1) {
        out.extend(r.handle(20, &Event::Datagram(&dg)));
    }
    out
}

#[test]
fn a_frame_that_fails_the_checks_before_the_decoder_closes() {
    // 24.5, section 24.6: nothing reaches the decoder that the core did not
    // read: an SEI, a parameter set out of a keyframe, a droppable frame
    // that is a reference, a keyframe whose SPS is not that of CONFIG or
    // asks for a higher level.
    let p = data_of(0, 300);
    let mut sei = p.clone();
    sei.extend_from_slice(&[0, 0, 0, 1, 0x06, 0x05, 0x01, 0x80]);
    let (mut r, mut t) = running();
    let acts = give(&mut r, &mut t, 2, &sei, 0);
    assert!(acts.contains(&Action::Bye4) && frames(&acts).is_empty());
    // The same frame without the SEI goes, and a droppable one too.
    let (mut r, mut t) = running();
    assert_eq!(frames(&give(&mut r, &mut t, 2, &p, 0)), vec![2]);
    let d = data_of(flags::DROPPABLE, 300);
    assert_eq!(
        frames(&give(&mut r, &mut t, 3, &d, flags::DROPPABLE)),
        vec![3]
    );
    let acts = give(&mut r, &mut t, 4, &p, flags::DROPPABLE);
    assert!(acts.contains(&Action::Bye4) && frames(&acts).is_empty());
    // A keyframe with an SPS of 1920 x 1080, or of level 4.2.
    let key = data_of(flags::KEYFRAME, 400);
    let sps_len = key[10..]
        .windows(4)
        .position(|w| w == [0, 0, 0, 1])
        .unwrap();
    let mut buf = [0u8; 128];
    for s in [
        video_build::Sps264::main(1920, 1080, 30),
        video_build::Sps264 {
            level: 42,
            ..video_build::Sps264::main(1280, 720, 30)
        },
    ] {
        let n = s.write(&mut buf);
        let mut k = key[..10].to_vec();
        k.extend_from_slice(&buf[..n]);
        k.extend_from_slice(&key[10 + sps_len..]);
        let (mut r, mut t) = running();
        let acts = give(&mut r, &mut t, 2, &k, flags::KEYFRAME);
        assert!(acts.contains(&Action::Bye4) && frames(&acts).is_empty());
    }
    // A parameter set in a frame that is not a keyframe.
    let mut ps = key[6..10 + sps_len].to_vec();
    ps.extend_from_slice(&p);
    let (mut r, mut t) = running();
    assert!(give(&mut r, &mut t, 2, &ps, 0).contains(&Action::Bye4));
    // A frame that is not given (R waits for a keyframe) is not read.
    let (mut r, mut t) = running();
    r.handle(30, &Event::DecoderError);
    let acts = give(&mut r, &mut t, 2, &sei, 0);
    assert!(!acts.contains(&Action::Bye4) && frames(&acts).is_empty());
}
