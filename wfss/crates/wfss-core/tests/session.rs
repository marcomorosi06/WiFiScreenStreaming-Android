// Tests of the session machine of the control channel (part 3 of the
// specification): two real sessions over a simulated TCP connection
// with delays and stalls, and a fake peer that writes records by hand to
// break one rule at a time. The first records and rule 6; the rates
// and the turns (section 18.1); the silence and the echo (section 20); the
// reserve (section 18.1, with an honest R whose clock runs 1% fast); the
// rekey end to end and each
// of its limits (section 22); entry keys and FORGET (section 19.9);
// the time before consent and the limits of CONFIG and
// AUDIO_PARAMS (19.4 to 19.6); BYE 6 in the first record of R; the order of
// the frames in every record (19.2).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    clippy::many_single_char_names,
    missing_docs,
    reason = "test code"
)]

mod common;

use std::collections::VecDeque;

use common::TestRng;
use wfss_core::Error;
use wfss_core::keys::SessionKeys;
use wfss_core::record::Channel;
use wfss_core::rekey::RekeyInitiator;
use wfss_core::session::{
    Action, Ctx, End, Event, Indices, Limits, Owned, Params, Role, Session, bye6_record,
};
use wfss_wire::ctl::{self, AudioParams, Config, Dir, Frame, RecordWriter};

const LIMITS: Limits = Limits {
    max_width: 1920,
    max_height: 1080,
    max_fps: 60,
    max_datagram: 1200,
    h265: false,
};

fn params(role: Role, control: bool, waiting: bool, guest: bool) -> Params {
    let (own_index, peer_index) = match role {
        Role::R => (11, 22),
        Role::T => (22, 11),
    };
    Params {
        role,
        control,
        waiting,
        guest,
        video: true,
        audio: true,
        codec: 1,
        own_index,
        peer_index,
        limits: LIMITS,
    }
}

fn keys() -> SessionKeys {
    SessionKeys::derive(&[0x42; 32]).unwrap()
}

/// Media indices: 1000, 1001, ... (never the previous).
struct Idx(u32);

impl Indices for Idx {
    fn fresh(&mut self, previous: u32) -> u32 {
        loop {
            self.0 = self.0.wrapping_add(1);
            if self.0 != 0 && self.0 != previous {
                return self.0;
            }
        }
    }
}

/// One side: its machine, its random source, its clock (local = global x
/// num / den) and what it did.
struct Side {
    s: Session,
    rng: TestRng,
    idx: Idx,
    rate: (u64, u64),
    wake: u64,
    writable: bool,
    sent: Vec<(u64, [u8; 256])>,
    log: Vec<(u64, Action)>,
    end: Option<End>,
}

impl Side {
    fn new(
        p: Params,
        k: &SessionKeys,
        label: &[u8],
        now: u64,
        rate: (u64, u64),
    ) -> (Self, Vec<[u8; 256]>) {
        let mut rng = TestRng::new(label);
        let mut idx = Idx(if p.role == Role::R { 1000 } else { 5000 });
        let local = now * rate.0 / rate.1;
        let mut cx = Ctx {
            rng: &mut rng,
            indices: &mut idx,
            raw: local,
            writable: true,
        };
        let mut s = Session::new(p, k, &mut cx).unwrap();
        let acts = s.poll(&mut cx);
        let mut me = Self {
            s,
            rng,
            idx,
            rate,
            wake: u64::MAX,
            writable: true,
            sent: Vec::new(),
            log: Vec::new(),
            end: None,
        };
        let out = me.absorb(now, acts);
        (me, out)
    }

    fn local(&self, t: u64) -> u64 {
        t * self.rate.0 / self.rate.1
    }

    fn global(&self, local: u64) -> u64 {
        if local == u64::MAX {
            return u64::MAX;
        }
        // The first global ms whose local instant is at least `local`.
        (local * self.rate.1).div_ceil(self.rate.0)
    }

    fn absorb(&mut self, now: u64, acts: Vec<Action>) -> Vec<[u8; 256]> {
        let mut out = Vec::new();
        self.wake = u64::MAX;
        for a in acts {
            match a {
                Action::Send(r) => {
                    self.sent.push((now, *r));
                    out.push(*r);
                }
                Action::Wake { at } => self.wake = self.global(at),
                Action::Ended(e) => {
                    self.end = Some(e);
                    self.log.push((now, Action::Ended(e)));
                }
                other => self.log.push((now, other)),
            }
        }
        out
    }

    fn call(&mut self, now: u64, ev: Option<Event<'_>>) -> Vec<[u8; 256]> {
        if self.end.is_some() {
            return Vec::new();
        }
        let local = self.local(now);
        let mut cx = Ctx {
            rng: &mut self.rng,
            indices: &mut self.idx,
            raw: local,
            writable: self.writable,
        };
        let acts = match ev {
            Some(e) => self.s.handle(&mut cx, &e),
            None => self.s.poll(&mut cx),
        };
        self.absorb(now, acts)
    }

    fn count(&self, f: impl Fn(&Action) -> bool) -> usize {
        self.log.iter().filter(|(_, a)| f(a)).count()
    }
}

/// A direction of the connection: records in flight with their delivery
/// instant.
#[derive(Default)]
struct Wire {
    q: VecDeque<(u64, [u8; 256])>,
    delay: u64,
    stall_until: u64,
}

impl Wire {
    fn push(&mut self, now: u64, recs: Vec<[u8; 256]>) {
        let last = self.q.back().map_or(0, |x| x.0);
        for r in recs {
            let at = (now + self.delay).max(self.stall_until).max(last);
            self.q.push_back((at, r));
        }
    }
}

/// Two real sessions: T created at 0 (after its Resp), R at `r_at` (after
/// its write of rule 3).
struct Sim {
    r: Side,
    t: Side,
    r2t: Wire,
    t2r: Wire,
    now: u64,
}

impl Sim {
    fn new(control: bool, waiting: bool, r_rate: (u64, u64)) -> Self {
        let k = keys();
        let (t, t_out) = Side::new(
            params(Role::T, control, waiting, false),
            &k,
            b"T",
            0,
            (1, 1),
        );
        let (r, r_out) = Side::new(
            params(Role::R, control, waiting, false),
            &k,
            b"R",
            5,
            r_rate,
        );
        let mut sim = Self {
            r,
            t,
            r2t: Wire {
                delay: 2,
                ..Wire::default()
            },
            t2r: Wire {
                delay: 2,
                ..Wire::default()
            },
            now: 5,
        };
        sim.t2r.push(0, t_out);
        sim.r2t.push(5, r_out);
        sim
    }

    fn run(&mut self, until: u64) {
        loop {
            let next = [
                self.r.wake,
                self.t.wake,
                self.r2t.q.front().map_or(u64::MAX, |x| x.0),
                self.t2r.q.front().map_or(u64::MAX, |x| x.0),
            ]
            .into_iter()
            .min()
            .unwrap();
            if next > until || next == u64::MAX {
                self.now = until;
                return;
            }
            self.now = self.now.max(next);
            let now = self.now;
            while self.t2r.q.front().is_some_and(|x| x.0 <= now) {
                let (_, rec) = self.t2r.q.pop_front().unwrap();
                let out = self.r.call(now, Some(Event::Bytes(&rec)));
                self.r2t.push(now, out);
            }
            while self.r2t.q.front().is_some_and(|x| x.0 <= now) {
                let (_, rec) = self.r2t.q.pop_front().unwrap();
                let out = self.t.call(now, Some(Event::Bytes(&rec)));
                self.t2r.push(now, out);
            }
            if self.r.wake <= now {
                let out = self.r.call(now, None);
                self.r2t.push(now, out);
            }
            if self.t.wake <= now {
                let out = self.t.call(now, None);
                self.t2r.push(now, out);
            }
            if self.r.end.is_some() && self.t.end.is_some() {
                return;
            }
        }
    }

    fn event_r(&mut self, ev: Event<'_>) {
        let out = self.r.call(self.now, Some(ev));
        self.r2t.push(self.now, out);
    }

    fn event_t(&mut self, ev: Event<'_>) {
        let out = self.t.call(self.now, Some(ev));
        self.t2r.push(self.now, out);
    }
}

/// The plaintexts of the records a side sent, with the key of its direction
/// (no rekey in the run).
fn plaintexts(key: &[u8; 32], sent: &[(u64, [u8; 256])]) -> Vec<(u64, [u8; 240])> {
    let mut ch = Channel::new(key);
    sent.iter()
        .map(|(t, r)| (*t, *ch.open(r).unwrap()))
        .collect()
}

#[test]
fn first_records_rule_6_and_the_rates() {
    let mut sim = Sim::new(true, false, (1, 1));
    sim.run(10_000);
    let k = keys();
    // Each side confirmed once (rule 6), with the fingerprint.
    for side in [&sim.r, &sim.t] {
        let confirms: Vec<_> = side
            .log
            .iter()
            .filter_map(|(_, a)| match a {
                Action::Confirm { fingerprint } => Some(*fingerprint),
                _ => None,
            })
            .collect();
        assert_eq!(confirms, vec![*k.fingerprint()]);
        assert!(side.end.is_none());
    }
    let t = plaintexts(k.ctl_t2r(), &sim.t.sent);
    let r = plaintexts(k.ctl_r2t(), &sim.r.sent);
    // The first record of each side is all PADDING.
    assert_eq!(t[0].1, [0; 240]);
    assert_eq!(r[0].1, [0; 240]);
    // T: nothing between its first record and the first of R (at 7 ms);
    // then one record every 100 ms from that instant, each with a PING.
    assert_eq!(t[1].0, 7);
    for (i, (at, pt)) in t.iter().enumerate().skip(1) {
        assert_eq!(*at, 7 + 100 * (u64::try_from(i).unwrap() - 1));
        let fs: Vec<_> = ctl::parse(Dir::T, pt).unwrap().collect();
        assert!(matches!(fs[0], Frame::Ping(_)), "{i}");
    }
    // R: from the first record of T with a PING (at 9 ms), every 10 ms.
    assert_eq!(r[1].0, 9);
    for (i, (at, _)) in r.iter().enumerate().skip(1) {
        assert_eq!(*at, 9 + 10 * (u64::try_from(i).unwrap() - 1));
    }
    assert_eq!(t.len(), 1 + 100);
    assert_eq!(r.len(), 1 + 1000);
    // A PONG answers each PING, once, in the first record after it.
    let pongs = r
        .iter()
        .filter(|(_, pt)| {
            ctl::parse(Dir::R, pt)
                .unwrap()
                .any(|f| matches!(f, Frame::Pong(_)))
        })
        .count();
    assert_eq!(pongs, 100);
    assert_eq!(sim.t.s.rtt(), Some(4));

    // Without control R sends every 100 ms.
    let mut slow = Sim::new(false, false, (1, 1));
    slow.run(10_000);
    assert_eq!(slow.r.sent.len(), 1 + 100);
}

#[test]
fn t_tells_each_valid_record_of_r_with_its_echo_and_pong() {
    // RecordIn before the frames of every valid record of R (section 30.4):
    // its instant, the base of the echo after the PONG of the record, and
    // that PONG, the sending instant of its PING and the round trip.
    let mut sim = Sim::new(true, false, (1, 1));
    sim.t2r.delay = 7;
    sim.r2t.delay = 5;
    sim.run(5_000);
    let ins: Vec<wfss_core::session::RecordIn> = sim
        .t
        .log
        .iter()
        .filter_map(|(_, a)| match a {
            Action::RecordIn(r) => Some(*r),
            _ => None,
        })
        .collect();
    let recs_of_r = sim.r.sent.len();
    assert!(
        ins.len() + 2 >= recs_of_r && ins.len() <= recs_of_r,
        "{} {}",
        ins.len(),
        recs_of_r
    );
    let with_pong: Vec<_> = ins.iter().filter(|r| r.pong.is_some()).collect();
    assert!(with_pong.len() > 30);
    for r in with_pong {
        let (sent, rtt) = r.pong.unwrap();
        assert_eq!(sent + rtt, r.at);
        assert_eq!(r.echo_base, Some(sent));
        assert!((12..=40).contains(&rtt), "{rtt}");
    }
    assert!(
        sim.r
            .log
            .iter()
            .all(|(_, a)| !matches!(a, Action::RecordIn(_))),
        "only on T"
    );
}

#[test]
fn t_waits_30_s_for_the_first_record_of_r() {
    let k = keys();
    let (mut t, out) = Side::new(params(Role::T, true, false, false), &k, b"T", 0, (1, 1));
    assert_eq!(out.len(), 1);
    assert_eq!(t.wake, 30_000);
    assert!(t.call(29_999, None).is_empty());
    assert!(
        t.call(30_000, None).is_empty(),
        "nothing more on the channel"
    );
    assert_eq!(t.end, Some(End::NoFirstRecord));
    assert_eq!(t.count(|a| matches!(a, Action::Confirm { .. })), 0);
}

#[test]
fn turns_are_skipped_not_made_up() {
    let mut sim = Sim::new(true, false, (1, 1));
    sim.run(1000);
    let before = sim.r.sent.len();
    sim.r.writable = false;
    sim.run(1500);
    assert_eq!(
        sim.r.sent.len(),
        before,
        "no record while the socket is full"
    );
    sim.r.writable = true;
    // The turns of R are 9 + 10 k: the next is at 1509.
    sim.run(1508);
    assert_eq!(sim.r.sent.len(), before);
    sim.run(1510);
    // One record at the next turn, not 50.
    assert_eq!(sim.r.sent.len(), before + 1);
    sim.run(3000);
    assert!(sim.r.end.is_none() && sim.t.end.is_none());
}

#[test]
fn silence_closes_with_bye_5() {
    let mut sim = Sim::new(true, false, (1, 1));
    sim.run(5000);
    // The records of R stop reaching T (a stalled network).
    sim.r2t.stall_until = u64::MAX;
    sim.run(20_000);
    assert_eq!(sim.t.end, Some(End::ByeSent(5)));
    assert_eq!(sim.r.end, Some(End::ByeReceived(5)));
    // T closed 3 s after the last record of R, at its next turn.
    let (at, _) = sim
        .t
        .log
        .iter()
        .find(|(_, a)| matches!(a, Action::Ended(_)))
        .unwrap();
    assert!((8000..=8100).contains(at), "{at}");
}

#[test]
fn a_record_held_3_s_closes() {
    // The network holds the records of R for 3.5 s, then lets them all
    // through: T has already closed for the stopped echo.
    let mut sim = Sim::new(true, false, (1, 1));
    sim.run(2000);
    sim.r2t.stall_until = 5500;
    sim.run(20_000);
    assert_eq!(sim.t.end, Some(End::ByeSent(5)));
}

#[test]
fn an_honest_r_with_a_fast_clock_keeps_the_reserve() {
    // R runs 1% fast and the network delivers in bursts after stalls
    // of 2.5 s; ten minutes at 10 ms without BYE 4.
    let mut sim = Sim::new(true, false, (101, 100));
    for k in 0..240u64 {
        sim.r2t.stall_until = k * 2500 + 2400;
        sim.run(k * 2500 + 2500);
    }
    assert!(sim.t.end.is_none(), "{:?}", sim.t.end);
    assert!(sim.r.end.is_none(), "{:?}", sim.r.end);
    assert!(sim.r.sent.len() > 60_000);
}

/// A switch of the media keys: instant, tx index and key, rx index and key.
type Media = (u64, u32, [u8; 32], u32, [u8; 32]);

#[test]
fn rekeys_end_to_end() {
    let mut sim = Sim::new(true, false, (1, 1));
    sim.run(500_000);
    assert!(sim.t.end.is_none(), "{:?}", sim.t.end);
    assert!(sim.r.end.is_none(), "{:?}", sim.r.end);
    // A rekey every 120 to 150 s: three in 500 s.
    assert_eq!(sim.r.s.rekeys(), 3);
    assert_eq!(sim.t.s.rekeys(), 3);
    let media = |side: &Side| -> Vec<Media> {
        side.log
            .iter()
            .filter_map(|(t, a)| match a {
                Action::MediaKeys(m) => Some((
                    *t,
                    m.tx_index,
                    *m.tx_key.expose(),
                    m.rx_index,
                    *m.rx_key.expose(),
                )),
                _ => None,
            })
            .collect()
    };
    let r = media(&sim.r);
    let t = media(&sim.t);
    assert_eq!(r.len(), 3);
    assert_eq!(t.len(), 3);
    for i in 0..3 {
        // What R sends with, T receives with, on the index T chose.
        assert_eq!(r[i].1, t[i].3);
        assert_eq!(r[i].2, t[i].4);
        assert_eq!(t[i].1, r[i].3);
        assert_eq!(t[i].2, r[i].4);
        // R switches first; T after the first record of R with the new key.
        assert!(r[i].0 <= t[i].0);
        assert!(t[i].0 - r[i].0 < 50);
        let start = if i == 0 { 7 } else { t[i - 1].0 };
        assert!(
            (120_000..=150_200).contains(&(r[i].0 - start)),
            "{i}: {}",
            r[i].0 - start
        );
    }
    assert_eq!(
        sim.r.s.indices(),
        (sim.t.s.indices().1, sim.t.s.indices().0)
    );
    assert_ne!(r[0].2, r[1].2);
}

#[test]
fn bye_6_in_the_first_record_of_r_is_the_alarm_on_t() {
    let k = keys();
    let (mut t, _) = Side::new(params(Role::T, true, false, false), &k, b"T", 0, (1, 1));
    let rec = bye6_record(&k).unwrap();
    let out = t.call(10, Some(Event::Bytes(&rec[..])));
    assert!(out.is_empty());
    assert_eq!(t.count(|a| matches!(a, Action::Bye6)), 1);
    assert_eq!(t.count(|a| matches!(a, Action::Confirm { .. })), 0);
    assert_eq!(t.end, Some(End::ByeReceived(6)));
}

#[test]
fn a_wrong_tag_closes_without_anything_more() {
    let mut sim = Sim::new(true, false, (1, 1));
    sim.run(1000);
    let mut bad = sim.r.sent.last().unwrap().1;
    bad[100] ^= 1;
    let out = sim.t.call(sim.now, Some(Event::Bytes(&bad)));
    assert!(out.is_empty());
    assert_eq!(sim.t.end, Some(End::Tag));
}

#[test]
fn records_in_pieces_and_bytes_after_a_bye() {
    // TCP may cut records anywhere: one byte at a time works.
    let k = keys();
    let (mut t, _) = Side::new(params(Role::T, true, false, false), &k, b"T", 0, (1, 1));
    let mut ch = Channel::new(k.ctl_r2t());
    let first = ch.seal(&[0; 240]).unwrap();
    for (i, b) in first.iter().enumerate() {
        t.call(10, Some(Event::Bytes(std::slice::from_ref(b))));
        assert_eq!(
            t.count(|a| matches!(a, Action::Confirm { .. })),
            usize::from(i == 255)
        );
    }
    let mut w = RecordWriter::new(Dir::R);
    w.push(&Frame::Bye(0)).unwrap();
    let bye = ch.seal(&w.finish().unwrap()).unwrap();
    let mut two = bye.to_vec();
    two.extend_from_slice(&[0xAA; 256]);
    t.call(20, Some(Event::Bytes(&two)));
    assert_eq!(t.end, Some(End::ByeReceived(0)));
}

/// A peer that writes its records by hand: it answers the PINGs of T (or
/// sends PINGs to R) unless told otherwise.
struct Fake {
    dir: Dir,
    tx: Channel,
    rx: Channel,
    last_ping: Option<[u8; 4]>,
    pong: bool,
    unreadable: usize,
}

impl Fake {
    fn new(role: Role, k: &SessionKeys) -> Self {
        let (tx, rx) = match role {
            Role::R => (k.ctl_r2t(), k.ctl_t2r()),
            Role::T => (k.ctl_t2r(), k.ctl_r2t()),
        };
        Self {
            dir: if role == Role::R { Dir::R } else { Dir::T },
            tx: Channel::new(tx),
            rx: Channel::new(rx),
            last_ping: None,
            pong: true,
            unreadable: 0,
        }
    }

    fn read(&mut self, recs: &[[u8; 256]]) -> Vec<[u8; 240]> {
        let peer = if self.dir == Dir::R { Dir::T } else { Dir::R };
        let mut out = Vec::new();
        for r in recs {
            let Ok(pt) = self.rx.open(r) else {
                // A record with keys this fake does not have.
                self.unreadable += 1;
                continue;
            };
            let pt = *pt;
            for f in ctl::parse(peer, &pt).unwrap() {
                if let Frame::Ping(v) = f {
                    self.last_ping = Some(v);
                }
            }
            out.push(pt);
        }
        out
    }

    /// A record with these frames (and the PONG due, first).
    fn record(&mut self, frames: &[Frame<'_>]) -> [u8; 256] {
        let mut w = RecordWriter::new(self.dir);
        let bye = frames.iter().any(|f| matches!(f, Frame::Bye(_)));
        if self.dir == Dir::R && self.pong && !bye {
            let leading = frames
                .first()
                .is_some_and(|f| matches!(f, Frame::ControlAck(_)));
            if leading {
                w.push(&frames[0]).unwrap();
            }
            if let Some(v) = self.last_ping.take() {
                w.push(&Frame::Pong(v)).unwrap();
            }
            for f in &frames[usize::from(leading)..] {
                w.push(f).unwrap();
            }
        } else {
            for f in frames {
                w.push(f).unwrap();
            }
        }
        self.tx.seal(&w.finish().unwrap()).unwrap()
    }
}

/// T against a fake R: T created at 0, the first record of R at 10 ms.
fn t_with_fake_r(control: bool, waiting: bool, guest: bool) -> (Side, Fake) {
    let k = keys();
    let (mut t, out) = Side::new(
        params(Role::T, control, waiting, guest),
        &k,
        b"T",
        0,
        (1, 1),
    );
    let mut f = Fake::new(Role::R, &k);
    f.read(&out);
    let first = f.record(&[]);
    let out = t.call(10, Some(Event::Bytes(&first)));
    f.read(&out);
    (t, f)
}

/// Feed one record of the fake R to T at `now`, and let T read its answers.
fn feed(t: &mut Side, f: &mut Fake, now: u64, rec: &[u8; 256]) {
    let out = t.call(now, Some(Event::Bytes(rec)));
    f.read(&out);
}

/// Let T run to `until`, the fake R answering every 100 ms.
fn idle(t: &mut Side, f: &mut Fake, from: u64, until: u64) {
    let mut now = from;
    while now < until && t.end.is_none() {
        now += 100;
        let out = t.call(now, None);
        f.read(&out);
        let rec = f.record(&[]);
        feed(t, f, now, &rec);
    }
}

#[test]
fn pongs_that_t_did_not_send_close_with_bye_4() {
    let (mut t, mut f) = t_with_fake_r(true, false, false);
    f.pong = false;
    let rec = f.record(&[Frame::Pong([0xDE, 0xAD, 0xBE, 0xEF])]);
    feed(&mut t, &mut f, 20, &rec);
    let out = t.call(110, None);
    assert_eq!(t.end, Some(End::ByeSent(4)));
    let pt = f.read(&out);
    assert_eq!(
        ctl::parse(Dir::T, &pt[0]).unwrap().collect::<Vec<_>>(),
        vec![Frame::Bye(4)]
    );
}

#[test]
fn records_without_pong_stop_the_echo() {
    // Records keep arriving (no silence), but none answers a PING: 3 s
    // after the first PING T closes with BYE 5.
    let (mut t, mut f) = t_with_fake_r(true, false, false);
    f.pong = false;
    let mut now = 10;
    while t.end.is_none() && now < 10_000 {
        now += 10;
        let out = t.call(now, None);
        f.read(&out);
        let rec = f.record(&[]);
        feed(&mut t, &mut f, now, &rec);
    }
    assert_eq!(t.end, Some(End::ByeSent(5)));
    assert!((3010..=3120).contains(&now), "{now}");
}

#[test]
fn the_echo_is_checked_before_the_frames_of_a_record() {
    // The first PING leaves at 10 ms. A record without PONG that arrives
    // after 3 s of stopped echo, before any poll: its frames never reach the
    // application.
    let (mut t, mut f) = t_with_fake_r(true, false, false);
    f.pong = false;
    let rec = f.record(&[Frame::ControlRequest]);
    feed(&mut t, &mut f, 3011, &rec);
    assert_eq!(t.count(|a| matches!(a, Action::Frame(_))), 0);
    let _ = t.call(3110, None);
    assert_eq!(t.end, Some(End::ByeSent(5)));
}

#[test]
fn a_stopped_echo_closes_on_time_between_records() {
    // Records every 2.9 s (never silent for 3 s), none with a PONG: T closes
    // 3 s after its first PING, at its turn, not at the next record.
    let (mut t, mut f) = t_with_fake_r(true, false, false);
    f.pong = false;
    let mut now = 10;
    let mut next_record = 2910;
    while t.end.is_none() && now < 10_000 {
        now += 10;
        let out = t.call(now, None);
        f.read(&out);
        if now == next_record {
            next_record += 2900;
            let rec = f.record(&[]);
            feed(&mut t, &mut f, now, &rec);
        }
    }
    assert_eq!(t.end, Some(End::ByeSent(5)));
    assert!((3010..=3120).contains(&now), "{now}");
}

#[test]
fn the_reserve_of_t_closes_a_flood() {
    let (mut t, mut f) = t_with_fake_r(true, false, false);
    // The first record took one: 349 more pass at the same instant.
    for _ in 0..349 {
        let rec = f.record(&[]);
        feed(&mut t, &mut f, 10, &rec);
    }
    assert!(t.end.is_none());
    let rec = f.record(&[]);
    feed(&mut t, &mut f, 10, &rec);
    let _ = t.call(110, None);
    assert_eq!(t.end, Some(End::ByeSent(4)));
    // Without control: 35.
    let (mut t, mut f) = t_with_fake_r(false, false, false);
    for _ in 0..34 {
        let rec = f.record(&[]);
        feed(&mut t, &mut f, 10, &rec);
    }
    assert!(t.end.is_none());
    let rec = f.record(&[]);
    feed(&mut t, &mut f, 10, &rec);
    let _ = t.call(110, None);
    assert_eq!(t.end, Some(End::ByeSent(4)));
}

/// The six pieces of a real message of R for rekey 1.
fn r_pieces(k: &SessionKeys) -> (Box<RekeyInitiator>, Vec<Vec<u8>>) {
    let (msg, init) =
        RekeyInitiator::start(1, k.rekey(), 77, &mut TestRng::new(b"fake rekey")).unwrap();
    let pieces = msg.chunks(220).map(<[u8]>::to_vec).collect();
    (Box::new(init), pieces)
}

fn piece(k: u8, data: &[u8]) -> Frame<'_> {
    Frame::RekeyPart {
        phase: 1,
        piece: k,
        pieces: 6,
        data,
    }
}

#[test]
fn rekey_limits_on_t() {
    let k = keys();
    // Too soon: the first piece 60 s after the end of the handshake.
    let (mut t, mut f) = t_with_fake_r(true, false, false);
    idle(&mut t, &mut f, 10, 60_010);
    let (_, p) = r_pieces(&k);
    let rec = f.record(&[piece(0, &p[0])]);
    feed(&mut t, &mut f, 60_020, &rec);
    let _ = t.call(60_110, None);
    assert_eq!(t.end, Some(End::ByeSent(4)), "before 90 s");
    // At 95 s it starts; a record without the next piece closes.
    let (mut t, mut f) = t_with_fake_r(true, false, false);
    idle(&mut t, &mut f, 10, 95_010);
    let rec = f.record(&[piece(0, &p[0])]);
    feed(&mut t, &mut f, 95_020, &rec);
    assert!(t.end.is_none());
    let rec = f.record(&[]);
    feed(&mut t, &mut f, 95_030, &rec);
    let _ = t.call(95_110, None);
    assert_eq!(t.end, Some(End::ByeSent(4)), "a gap between the pieces");
    // A piece out of order.
    let (mut t, mut f) = t_with_fake_r(true, false, false);
    idle(&mut t, &mut f, 10, 95_010);
    let rec = f.record(&[piece(1, &p[1])]);
    feed(&mut t, &mut f, 95_020, &rec);
    let _ = t.call(95_110, None);
    assert_eq!(t.end, Some(End::ByeSent(4)), "piece 1 first");
    // No rekey within 210 s of the end of the handshake: BYE 1.
    let (mut t, mut f) = t_with_fake_r(true, false, false);
    idle(&mut t, &mut f, 10, 215_000);
    assert_eq!(t.end, Some(End::ByeSent(1)));
    let (at, _) = t
        .log
        .iter()
        .find(|(_, a)| matches!(a, Action::Ended(_)))
        .unwrap();
    assert!((210_010..=210_110).contains(at), "{at}");
}

#[test]
fn t_answers_in_six_pieces_and_switches() {
    // R sends its whole message and T answers; a fake R that never switches
    // cannot read the PINGs of T under the new key: the echo stops (BYE 5).
    let k = keys();
    let (mut t, mut f) = t_with_fake_r(true, false, false);
    idle(&mut t, &mut f, 10, 100_010);
    let (_, p) = r_pieces(&k);
    let mut now = 100_010;
    let mut from_t = Vec::new();
    for (i, d) in p.iter().enumerate() {
        now += 10;
        let rec = f.record(&[piece(u8::try_from(i).unwrap(), d)]);
        let out = t.call(now, Some(Event::Bytes(&rec)));
        from_t.extend(f.read(&out));
    }
    assert!(t.end.is_none());
    // T sends its six pieces in its next six records.
    while now < 101_000 {
        now += 100;
        let out = t.call(now, None);
        from_t.extend(f.read(&out));
        let rec = f.record(&[]);
        feed(&mut t, &mut f, now, &rec);
    }
    let pieces: Vec<(u8, usize)> = from_t
        .iter()
        .flat_map(|pt| ctl::parse(Dir::T, pt).unwrap().collect::<Vec<_>>())
        .filter_map(|f| match f {
            Frame::RekeyPart {
                phase: 2,
                piece,
                data,
                ..
            } => Some((piece, data.len())),
            _ => None,
        })
        .collect();
    assert_eq!(
        pieces,
        vec![(0, 220), (1, 220), (2, 220), (3, 220), (4, 220), (5, 68)]
    );
    // From the record after its last piece T sends with the new key: the
    // fake R, with the old one, can no longer read it.
    assert!(f.unreadable > 0);
    // T keeps reading the old key of R meanwhile.
    while t.end.is_none() && now < 130_000 {
        now += 100;
        let _ = t.call(now, None);
        let rec = f.record(&[]);
        let _ = t.call(now, Some(Event::Bytes(&rec)));
    }
    assert_eq!(t.end, Some(End::ByeSent(5)));
    assert!(now < 105_000, "{now}");
}

#[test]
fn a_rekey_that_does_not_end_in_20_s_closes_with_bye_1() {
    // A fake T that never answers the message of R: R closes with BYE 1
    // 20 s after its first piece.
    let (mut r, mut f) = r_with_fake_t(false);
    let mut now = 10;
    let mut first_piece = None;
    let mut n = 0u32;
    while r.end.is_none() && now < 200_000 {
        now += 10;
        let out = r.call(now, None);
        for pt in f.read(&out) {
            if first_piece.is_none()
                && ctl::parse(Dir::R, &pt)
                    .unwrap()
                    .any(|x| matches!(x, Frame::RekeyPart { piece: 0, .. }))
            {
                first_piece = Some(now);
            }
        }
        if now % 100 == 0 {
            n += 1;
            let rec = f.record(&[Frame::Ping(n.to_be_bytes())]);
            let out = r.call(now, Some(Event::Bytes(&rec)));
            f.read(&out);
        }
    }
    let start = first_piece.unwrap();
    assert!((120_000..=150_100).contains(&start), "{start}");
    assert_eq!(r.end, Some(End::ByeSent(1)));
    assert!(
        (start + 20_000..=start + 20_020).contains(&now),
        "{now} {start}"
    );
}

#[test]
fn entry_keys_and_their_acks() {
    let mut sim = Sim::new(true, false, (1, 1));
    sim.run(1000);
    sim.r.s.send_entry_key(&[0x77; 32]).unwrap();
    assert_eq!(
        sim.r.s.send_entry_key(&[0x78; 32]),
        Err(Error::State),
        "once per session"
    );
    sim.run(1100);
    let got: Vec<[u8; 32]> = sim
        .t
        .log
        .iter()
        .filter_map(|(_, a)| match a {
            Action::EntryKey(k) => Some(*k.expose()),
            _ => None,
        })
        .collect();
    assert_eq!(got, vec![[0x77; 32]]);
    let mut h = [0u8; 32];
    wfas3_sys::tp::sha256(&[0x77; 32], &mut h).unwrap();
    let hash: [u8; 8] = h[..8].try_into().unwrap();
    sim.event_t(Event::EntryKeyWritten(hash));
    sim.run(1300);
    assert_eq!(
        sim.r
            .count(|a| matches!(a, Action::EntryKeyAck(x) if *x == hash)),
        1
    );
    assert!(sim.r.end.is_none() && sim.t.end.is_none());
}

#[test]
fn entry_key_rules_close_with_bye_4() {
    // A second ENTRY_KEY, even with the same key.
    let (mut t, mut f) = t_with_fake_r(true, false, false);
    let key = [5u8; 32];
    let rec = f.record(&[Frame::EntryKey(ctl::KeyBytes(&key))]);
    feed(&mut t, &mut f, 20, &rec);
    assert!(t.end.is_none());
    let rec = f.record(&[Frame::EntryKey(ctl::KeyBytes(&key))]);
    feed(&mut t, &mut f, 30, &rec);
    let _ = t.call(110, None);
    assert_eq!(t.end, Some(End::ByeSent(4)));
    // An ENTRY_KEY_ACK when T sent no ENTRY_KEY (section 19.9).
    let (mut t, mut f) = t_with_fake_r(true, false, false);
    let rec = f.record(&[Frame::EntryKeyAck([1; 8])]);
    feed(&mut t, &mut f, 20, &rec);
    let _ = t.call(110, None);
    assert_eq!(t.end, Some(End::ByeSent(4)));
    // In a guest session: ENTRY_KEY and FORGET close; T cannot send one.
    let (mut t, mut f) = t_with_fake_r(true, false, true);
    assert_eq!(t.s.send_entry_key(&key), Err(Error::State));
    let rec = f.record(&[Frame::EntryKey(ctl::KeyBytes(&key))]);
    feed(&mut t, &mut f, 20, &rec);
    let _ = t.call(110, None);
    assert_eq!(t.end, Some(End::ByeSent(4)));
    let (mut t, mut f) = t_with_fake_r(true, false, true);
    let rec = f.record(&[Frame::Forget, Frame::Bye(8)]);
    feed(&mut t, &mut f, 20, &rec);
    let _ = t.call(110, None);
    assert_eq!(t.count(|a| matches!(a, Action::Forget)), 0);
    assert_eq!(t.end, Some(End::ByeSent(4)));
}

#[test]
fn bye_and_forget() {
    let mut sim = Sim::new(true, false, (1, 1));
    sim.run(1000);
    sim.event_r(Event::Close(8));
    sim.run(2000);
    assert_eq!(sim.r.end, Some(End::ByeSent(8)));
    assert_eq!(sim.t.end, Some(End::ByeReceived(8)));
    assert_eq!(sim.t.count(|a| matches!(a, Action::Forget)), 1);
    let mut sim = Sim::new(true, false, (1, 1));
    sim.run(1000);
    sim.event_t(Event::Close(0));
    sim.run(2000);
    assert_eq!(sim.t.end, Some(End::ByeSent(0)));
    assert_eq!(sim.r.end, Some(End::ByeReceived(0)));
    assert_eq!(sim.r.count(|a| matches!(a, Action::Forget)), 0);
}

const CONFIG: Config = Config {
    configuration: 1,
    codec: 1,
    width: 1920,
    height: 1080,
    rotation: 0,
    fps: 60,
};

/// R against a fake T: R created at 0, the first record of T at 10 ms.
fn r_with_fake_t(waiting: bool) -> (Side, Fake) {
    let k = keys();
    let (mut r, out) = Side::new(params(Role::R, true, waiting, false), &k, b"R", 0, (1, 1));
    let mut f = Fake::new(Role::T, &k);
    f.read(&out);
    let first = f.record(&[]);
    let out = r.call(10, Some(Event::Bytes(&first)));
    f.read(&out);
    (r, f)
}

#[test]
fn the_time_before_consent() {
    // T cannot queue CONFIG before VIEW_STATE 1; then the same record may
    // carry VIEW_STATE 1 and CONFIG, in this order.
    let mut sim = Sim::new(true, true, (1, 1));
    sim.run(500);
    assert_eq!(sim.t.s.queue(Owned::Config(CONFIG)), Err(Error::State));
    sim.t.s.queue(Owned::ViewState(0)).unwrap();
    sim.t.s.queue(Owned::ViewState(1)).unwrap();
    sim.t.s.queue(Owned::Config(CONFIG)).unwrap();
    sim.run(1000);
    let got: Vec<Owned> = sim
        .r
        .log
        .iter()
        .filter_map(|(_, a)| match a {
            Action::Frame(o) => Some(o.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        got,
        vec![
            Owned::ViewState(0),
            Owned::ViewState(1),
            Owned::Config(CONFIG)
        ]
    );
    assert!(sim.r.end.is_none());
    // A fake T that sends CONFIG before VIEW_STATE 1: BYE 4 on R.
    let (mut r, mut f) = r_with_fake_t(true);
    let ping = Frame::Ping([1, 2, 3, 4]);
    let rec = f.record(&[ping, Frame::Config(CONFIG)]);
    let _ = r.call(20, Some(Event::Bytes(&rec)));
    let _ = r.call(30, None);
    assert_eq!(r.end, Some(End::ByeSent(4)));
    // With VIEW_STATE 1 first in the same record: accepted.
    let (mut r, mut f) = r_with_fake_t(true);
    let rec = f.record(&[ping, Frame::ViewState(1), Frame::Config(CONFIG)]);
    let _ = r.call(20, Some(Event::Bytes(&rec)));
    assert!(r.end.is_none());
}

#[test]
fn config_and_audio_against_the_init_on_r() {
    let ping = Frame::Ping([1, 2, 3, 4]);
    let bad_configs = [
        Config {
            width: 1921,
            ..CONFIG
        },
        Config {
            height: 1081,
            ..CONFIG
        },
        Config { fps: 61, ..CONFIG },
        Config { codec: 2, ..CONFIG },
    ];
    for c in bad_configs {
        let (mut r, mut f) = r_with_fake_t(false);
        let rec = f.record(&[ping, Frame::Config(c)]);
        let _ = r.call(20, Some(Event::Bytes(&rec)));
        let _ = r.call(30, None);
        assert_eq!(r.end, Some(End::ByeSent(4)), "{c:?}");
    }
    // A = 128000 x 20 / 8000 + 56 = 376; A multicast 508: within 1200.
    let ok = AudioParams {
        epoch: 0,
        channels: 2,
        frame_ms: 20,
        bitrate: 128_000,
        a: 376,
        a_group: 508,
    };
    let (mut r, mut f) = r_with_fake_t(false);
    let rec = f.record(&[ping, Frame::Config(CONFIG), Frame::AudioParams(ok)]);
    let _ = r.call(20, Some(Event::Bytes(&rec)));
    assert!(r.end.is_none());
    // 256000 x 20 / 8000 + 188 = 828 < 1200 too; a smaller maximum closes.
    let big = AudioParams {
        bitrate: 256_000,
        a: 696,
        a_group: 828,
        ..ok
    };
    let k = keys();
    let mut p = params(Role::R, true, false, false);
    p.limits.max_datagram = 700;
    let (mut r, out) = Side::new(p, &k, b"R", 0, (1, 1));
    let mut f = Fake::new(Role::T, &k);
    f.read(&out);
    let first = f.record(&[]);
    let _ = r.call(10, Some(Event::Bytes(&first)));
    let rec = f.record(&[ping, Frame::AudioParams(big)]);
    let _ = r.call(20, Some(Event::Bytes(&rec)));
    let _ = r.call(30, None);
    assert_eq!(r.end, Some(End::ByeSent(4)), "A multicast 828 over 700");
}

/// R against a fake T, with the h265 bit of the Init of R as given.
fn r_with_fake_t_codecs(h265: bool) -> (Side, Fake) {
    let k = keys();
    let p = Params {
        limits: Limits { h265, ..LIMITS },
        ..params(Role::R, true, false, false)
    };
    let (mut r, out) = Side::new(p, &k, b"R", 0, (1, 1));
    let mut f = Fake::new(Role::T, &k);
    f.read(&out);
    let first = f.record(&[]);
    let out = r.call(10, Some(Event::Bytes(&first)));
    f.read(&out);
    (r, f)
}

/// A record of the fake T with its PING and this CONFIG, fed to R.
fn config_to_r(r: &mut Side, f: &mut Fake, now: u64, c: Config) {
    let rec = f.record(&[Frame::Ping([1, 2, 3, 4]), Frame::Config(c)]);
    let out = r.call(now, Some(Event::Bytes(&rec)));
    f.read(&out);
}

#[test]
fn the_bucket_of_the_configs_on_r() {
    // 20 CONFIGs at once take the whole bucket; the 21st closes.
    let (mut r, mut f) = r_with_fake_t_codecs(false);
    for i in 0..20u8 {
        config_to_r(
            &mut r,
            &mut f,
            20,
            Config {
                configuration: i,
                ..CONFIG
            },
        );
    }
    let _ = r.call(30, None);
    assert_eq!(r.end, None);
    config_to_r(&mut r, &mut f, 40, CONFIG);
    let _ = r.call(50, None);
    assert_eq!(r.end, Some(End::ByeSent(4)));
    // Two tokens a second come back: one 500 ms later.
    let (mut r, mut f) = r_with_fake_t_codecs(false);
    for _ in 0..20 {
        config_to_r(&mut r, &mut f, 20, CONFIG);
    }
    config_to_r(&mut r, &mut f, 520, CONFIG);
    let _ = r.call(530, None);
    assert_eq!(r.end, None);
    config_to_r(&mut r, &mut f, 530, CONFIG);
    let _ = r.call(540, None);
    assert_eq!(r.end, Some(End::ByeSent(4)));
}

#[test]
fn codecs_and_their_changes_on_r() {
    // Without H.265 in the Init, codec 2 closes (a codec other than 1 and
    // 2 is out of the format of CONFIG, wire::ctl).
    let (mut r, mut f) = r_with_fake_t_codecs(false);
    config_to_r(&mut r, &mut f, 20, Config { codec: 2, ..CONFIG });
    let _ = r.call(30, None);
    assert_eq!(r.end, Some(End::ByeSent(4)));
    // With it, T moves between the two: 6 changes in 60 s, each a
    // new child; the 7th closes.
    let (mut r, mut f) = r_with_fake_t_codecs(true);
    config_to_r(&mut r, &mut f, 20, CONFIG);
    for k in 0..6u64 {
        let codec = if k % 2 == 0 { 2 } else { 1 };
        config_to_r(&mut r, &mut f, 1000 + k * 1000, Config { codec, ..CONFIG });
    }
    let _ = r.call(7000, None);
    assert_eq!(r.end, None, "6 changes");
    config_to_r(&mut r, &mut f, 59_000, Config { codec: 2, ..CONFIG });
    let _ = r.call(59_010, None);
    assert_eq!(r.end, Some(End::ByeSent(4)), "the 7th in 60 s");
    // The same CONFIGs, the 7th change 60 s after the first.
    let (mut r, mut f) = r_with_fake_t_codecs(true);
    for k in 0..6u64 {
        let codec = if k % 2 == 0 { 2 } else { 1 };
        config_to_r(&mut r, &mut f, 1000 + k * 1000, Config { codec, ..CONFIG });
    }
    // A CONFIG of the same codec is no change.
    config_to_r(&mut r, &mut f, 30_000, CONFIG);
    config_to_r(&mut r, &mut f, 61_000, Config { codec: 2, ..CONFIG });
    let _ = r.call(61_010, None);
    assert_eq!(r.end, None, "the first change is 60 s old");
}

#[test]
fn t_keeps_its_own_bucket_of_configs() {
    let (mut t, mut f) = t_with_fake_r(false, false, false);
    for i in 0..13u8 {
        t.s.queue(Owned::Config(Config {
            configuration: i,
            ..CONFIG
        }))
        .unwrap();
    }
    // The CONFIGs that reach R, with the instant of their record.
    let mut seen: Vec<u64> = Vec::new();
    let mut now = 10;
    while now < 4000 {
        now += 100;
        let out = t.call(now, None);
        for pt in f.read(&out) {
            for fr in ctl::parse(Dir::T, &pt).unwrap() {
                if matches!(fr, Frame::Config(_)) {
                    seen.push(now);
                }
            }
        }
        let rec = f.record(&[]);
        feed(&mut t, &mut f, now, &rec);
    }
    assert_eq!(t.end, None);
    assert_eq!(seen.len(), 13);
    // Ten in ten turns, then one a second.
    assert!(seen[9] - seen[0] <= 1000, "{seen:?}");
    assert!(seen[10] - seen[0] >= 1000, "{seen:?}");
    assert!(
        seen[11] - seen[10] >= 1000 && seen[12] - seen[11] >= 1000,
        "{seen:?}"
    );
}

#[test]
fn audio_acks_of_epochs_not_sent_close_on_t() {
    let (mut t, mut f) = t_with_fake_r(true, false, false);
    let rec = f.record(&[Frame::AudioAck(3)]);
    feed(&mut t, &mut f, 20, &rec);
    let _ = t.call(110, None);
    assert_eq!(t.end, Some(End::ByeSent(4)));
    let (mut t, mut f) = t_with_fake_r(true, false, false);
    let a = AudioParams {
        epoch: 3,
        channels: 1,
        frame_ms: 10,
        bitrate: 64_000,
        a: 136,
        a_group: 268,
    };
    t.s.queue(Owned::AudioParams(a)).unwrap();
    let out = t.call(110, None);
    f.read(&out);
    let rec = f.record(&[Frame::AudioAck(3)]);
    feed(&mut t, &mut f, 120, &rec);
    assert!(t.end.is_none());
    assert_eq!(
        t.count(|x| matches!(x, Action::Frame(Owned::AudioAck(3)))),
        1
    );
}

#[test]
fn every_record_keeps_the_order_and_nothing_is_lost() {
    let mut sim = Sim::new(true, false, (1, 1));
    sim.run(300);
    let group = [7u8; 100];
    let mut want_t = Vec::new();
    for i in 0..40u16 {
        // States that R takes without a request (section 35), each with the
        // epoch of the previous one plus 1.
        let frames = [
            Owned::ControlState {
                state: [0u8, 2, 3, 4, 5, 7, 8, 9][usize::from(i % 8)],
                epoch: i + 1,
            },
            Owned::Group(Box::new(group)),
            Owned::Config(Config {
                configuration: u8::try_from(i % 200).unwrap(),
                ..CONFIG
            }),
            Owned::Clock {
                video: u64::from(i),
                audio: 9,
            },
            Owned::Path(u8::from(i % 2 == 1)),
        ];
        for o in frames {
            sim.t.s.queue(o.clone()).unwrap();
            want_t.push(o);
        }
    }
    let mut want_r = Vec::new();
    for i in 0..60u8 {
        // The commands of any state, through the control side.
        let c = sim.r.s.control().unwrap();
        c.video_wanted(i % 2 == 0).unwrap();
        want_r.push(Owned::Command {
            ty: 8,
            body: vec![u8::from(i % 2 == 0)],
        });
        c.release_all().unwrap();
        want_r.push(Owned::Command {
            ty: 7,
            body: vec![],
        });
        let g = Owned::GroupAck {
            group: u32::from(i),
            epoch: 7,
        };
        sim.r.s.queue(g.clone()).unwrap();
        want_r.push(g);
    }
    for o in [
        Owned::Command {
            ty: 1,
            body: vec![0, 1, 0, 1],
        },
        Owned::ControlAck(1),
        Owned::ControlRequest,
        Owned::ControlRelease,
    ] {
        assert_eq!(sim.r.s.queue(o), Err(Error::State), "the control side's");
    }
    assert_eq!(
        sim.r.s.queue(Owned::Path(0)),
        Err(Error::State),
        "a frame of T"
    );
    // 40 CONFIGs: 10 at once, then one a second from the bucket of T.
    sim.run(45_000);
    assert!(
        sim.r.end.is_none() && sim.t.end.is_none(),
        "{:?} {:?}",
        sim.r.end,
        sim.t.end
    );
    let got = |side: &Side| -> Vec<Owned> {
        side.log
            .iter()
            .filter_map(|(_, a)| match a {
                Action::Frame(o) => Some(o.clone()),
                _ => None,
            })
            .collect()
    };
    // Per type, in the order queued; the commands in the order produced.
    let per_type = |v: &[Owned], ty: u8| -> Vec<Owned> {
        v.iter()
            .filter(|o| ctl::type_of(&o.frame()) == ty)
            .cloned()
            .collect()
    };
    let got_r = got(&sim.r);
    let got_t = got(&sim.t);
    for ty in [0x31u8, 0x29, 0x21, 0x24, 0x2B] {
        assert_eq!(per_type(&got_r, ty), per_type(&want_t, ty), "{ty:#x}");
    }
    let commands = |v: &[Owned]| -> Vec<Owned> {
        v.iter()
            .filter(|o| matches!(o, Owned::Command { .. }))
            .cloned()
            .collect()
    };
    assert_eq!(commands(&got_t), commands(&want_r));
    assert_eq!(per_type(&got_t, 0x2A), per_type(&want_r, 0x2A));
    // One CONTROL_ACK of each CONTROL_STATE, in order.
    let acks: Vec<Owned> = (1..=40u16).map(Owned::ControlAck).collect();
    assert_eq!(per_type(&got_t, 0x33), acks);
    // Every record parsed by the side that sent it keeps 19.2 (the parser
    // checks the order) and has a PING (T) or keeps the PONG due (R).
    let k = keys();
    for (_, pt) in plaintexts(k.ctl_t2r(), &sim.t.sent).iter().skip(1) {
        let fs: Vec<_> = ctl::parse(Dir::T, pt).unwrap().collect();
        assert!(fs.iter().any(|f| matches!(f, Frame::Ping(_))));
    }
    assert_eq!(
        plaintexts(k.ctl_r2t(), &sim.r.sent)
            .iter()
            .filter(|(_, pt)| ctl::parse(Dir::R, pt)
                .unwrap()
                .any(|f| matches!(f, Frame::Pong(_))))
            .count(),
        sim.t.sent.len() - 1
    );
}

#[test]
fn the_queue_is_bounded() {
    let mut sim = Sim::new(true, false, (1, 1));
    for i in 0..256u16 {
        sim.r
            .s
            .queue(Owned::AudioAck(u8::try_from(i % 256).unwrap()))
            .unwrap();
    }
    assert_eq!(sim.r.s.queue(Owned::AudioAck(0)), Err(Error::Full));
    let mut sim = Sim::new(true, false, (1, 1));
    assert!(matches!(
        sim.t.s.queue(Owned::Config(Config {
            rotation: 4,
            ..CONFIG
        })),
        Err(Error::Format(_))
    ));
}

#[test]
fn the_fullest_record_of_a_rekey_still_has_room() {
    // In a real rekey: CONTROL_STATE, PING and a piece in every record
    // of T, CONTROL_ACK, PONG, a piece and RELEASE_ALL in every record of R.
    let mut sim = Sim::new(true, false, (1, 1));
    sim.run(100_000);
    let mut epoch = 0u16;
    for i in 0..2000u16 {
        // A state R takes without a request, and RELEASE_ALL from R: the
        // ACK of R comes from its control side. The epochs without gaps.
        if sim
            .t
            .s
            .queue(Owned::ControlState {
                state: 2,
                epoch: epoch + 1,
            })
            .is_ok()
        {
            epoch += 1;
        }
        let _ = sim.r.s.control().unwrap().release_all();
        if i % 100 == 0 {
            sim.run(100_000 + u64::from(i) * 30);
        }
    }
    sim.run(160_000);
    assert!(sim.r.end.is_none(), "{:?}", sim.r.end);
    assert!(sim.t.end.is_none(), "{:?}", sim.t.end);
    assert_eq!(sim.r.s.rekeys(), 1);
}

/// The vectors of a rekey with fixed random sources: SHA-256 of the two
/// messages and of the new control key R -> T. They change only if a byte of
/// the rekey changes; the second program reproduces them.
#[test]
fn rekey_vectors() {
    let k = keys();
    let (msg_r, init) = RekeyInitiator::start(
        1,
        k.rekey(),
        0x0102_0304,
        &mut TestRng::new(b"vector rekey R"),
    )
    .unwrap();
    let (r_index, msg_t, t_keys) = wfss_core::rekey::respond(
        1,
        k.rekey(),
        &msg_r,
        0x0506_0708,
        &mut TestRng::new(b"vector rekey T"),
    )
    .unwrap();
    assert_eq!(r_index, 0x0102_0304);
    let (t_index, r_keys) = init.finish(&msg_t).unwrap();
    assert_eq!(t_index, 0x0506_0708);
    assert_eq!(r_keys.ctl_r2t(), t_keys.ctl_r2t());
    assert_eq!(r_keys.ctl_t2r(), t_keys.ctl_t2r());
    assert_eq!(r_keys.med_r2t(), t_keys.med_r2t());
    assert_eq!(r_keys.med_t2r(), t_keys.med_t2r());
    assert_eq!(r_keys.rekey(), t_keys.rekey());
    assert_ne!(r_keys.rekey(), k.rekey());
    let mut d = [0u8; 32];
    wfas3_sys::tp::sha256(&msg_r[..], &mut d).unwrap();
    let a = common::hex(&d);
    wfas3_sys::tp::sha256(&msg_t[..], &mut d).unwrap();
    let b = common::hex(&d);
    let c = common::hex(r_keys.ctl_r2t());
    println!("rekey r {a}\nrekey t {b}\nctl r2t {c}");
    assert_eq!(a, VECTOR_REKEY_R);
    assert_eq!(b, VECTOR_REKEY_T);
    assert_eq!(c, VECTOR_REKEY_CTL_R2T);
    // A message of R with one bit changed: T fails (any byte: e, e1, payload).
    for at in [0usize, 31, 32, 700, 1231, 1232, 1263] {
        let mut m = msg_r.clone();
        m[at] ^= 0x10;
        assert!(
            wfss_core::rekey::respond(1, k.rekey(), &m, 9, &mut TestRng::new(b"x")).is_err(),
            "{at}"
        );
    }
    // The wrong number or psk fails too.
    assert!(wfss_core::rekey::respond(2, k.rekey(), &msg_r, 9, &mut TestRng::new(b"x")).is_err());
    assert!(wfss_core::rekey::respond(1, &[1; 32], &msg_r, 9, &mut TestRng::new(b"x")).is_err());
}

// Computed by this implementation (debug and release agree). Not yet
// reproduced by a second program (section 41).
const VECTOR_REKEY_R: &str = "c4f58459a5d1eb6a8799ea999b45dca7ad9f936eb2e32c78814ab7e66cf6f0c8";
const VECTOR_REKEY_T: &str = "9923dd9d214b09b3b95eb943904735482f100b002f398ee132ff12323b9c6041";
const VECTOR_REKEY_CTL_R2T: &str =
    "deea02490fac35ad10882992875c4e397e4efe7642a33fd8ee2a10cb8e28c3ab";
