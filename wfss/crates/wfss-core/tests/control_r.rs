// Tests of the control side of R (part 5 of the specification,
// crate::control_r inside the session machine of R): a real session of R
// against a fake T that writes its records by hand. The checks of R on
// CONTROL_STATE (section 35); the ACK of every
// state in the next record and RELEASE_ALL after it in state 1 (section
// 30.1); the request and its code (sections 30.6 and 31.2);
// the release (section 30.3); the commands and their order (section 35),
// the texts in pieces and their filter (sections 33.6 and
// 33.7), the modifiers, the bucket of R (section 33.9);
// RELEASE_ALL and VIDEO_WANTED in any state; the pauses for the
// video.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    missing_docs,
    reason = "test code"
)]

mod common;

use common::TestRng;
use wfss_core::Error;
use wfss_core::consts::{R_TOKENS, R_TOKENS_PER_RECORD};
use wfss_core::control::{filter, request_code, text_cost};
use wfss_core::control_r::{Input, WAITING_MAX};
use wfss_core::keys::SessionKeys;
use wfss_core::record::Channel;
use wfss_core::session::{Action, Ctx, End, Event, Indices, Limits, Owned, Params, Role, Session};
use wfss_wire::ctl::{self, Dir, Frame, RecordWriter};

const LIMITS: Limits = Limits {
    max_width: 1920,
    max_height: 1080,
    max_fps: 60,
    max_datagram: 1200,
    h265: false,
};

fn keys() -> SessionKeys {
    SessionKeys::derive(&[0x42; 32]).unwrap()
}

struct Idx(u32);

impl Indices for Idx {
    fn fresh(&mut self, previous: u32) -> u32 {
        self.0 = self.0.wrapping_add(1).max(1);
        if self.0 == previous {
            self.0 += 1;
        }
        self.0
    }
}

/// A real session of R and a fake T: T sends a record every 100 ms with a
/// PING and the frames given to it; every record of R is read back.
struct Rig {
    r: Session,
    rng: TestRng,
    idx: Idx,
    now: u64,
    t_tx: Channel,
    r_rx: Channel,
    t_next: Vec<Owned>,
    ping: u32,
    /// The application frames of each record of R after its first, with
    /// its instant.
    records: Vec<(u64, Vec<Owned>)>,
    /// The other actions of R.
    acts: Vec<(u64, Action)>,
    end: Option<End>,
}

impl Rig {
    fn new(control: bool, waiting: bool) -> Self {
        let k = keys();
        let p = Params {
            role: Role::R,
            control,
            waiting,
            guest: false,
            video: true,
            audio: false,
            codec: 1,
            own_index: 11,
            peer_index: 22,
            limits: LIMITS,
        };
        let mut rng = TestRng::new(b"control R");
        let mut idx = Idx(100);
        let mut cx = Ctx {
            rng: &mut rng,
            indices: &mut idx,
            raw: 0,
            writable: true,
        };
        let r = Session::new(p, &k, &mut cx).unwrap();
        let mut me = Self {
            r,
            rng,
            idx,
            now: 0,
            t_tx: Channel::new(k.ctl_t2r()),
            r_rx: Channel::new(k.ctl_r2t()),
            t_next: Vec::new(),
            ping: 0,
            records: Vec::new(),
            acts: Vec::new(),
            end: None,
        };
        let acts = me.poll();
        me.absorb(acts, true);
        // The first record of T, all PADDING; the rate of R starts
        // with the first PING, in the record of T at 100 ms.
        let first = me.t_record(false);
        me.feed(&first);
        me.advance(105);
        assert!(!me.records.is_empty());
        me
    }

    fn poll(&mut self) -> Vec<Action> {
        let mut cx = Ctx {
            rng: &mut self.rng,
            indices: &mut self.idx,
            raw: self.now,
            writable: true,
        };
        self.r.poll(&mut cx)
    }

    fn absorb(&mut self, acts: Vec<Action>, first: bool) {
        for a in acts {
            match a {
                Action::Send(rec) => {
                    let pt = *self.r_rx.open(&rec).unwrap();
                    let frames: Vec<Owned> = ctl::parse(Dir::R, &pt)
                        .unwrap()
                        .filter_map(|f| {
                            if let Frame::Bye(r) = f {
                                return Some(Owned::Command {
                                    ty: 0xBB,
                                    body: vec![r],
                                });
                            }
                            Owned::from_frame(&f)
                        })
                        .collect();
                    if !first {
                        self.records.push((self.now, frames));
                    }
                }
                Action::Ended(e) => self.end = Some(e),
                Action::Wake { .. } => {}
                other => self.acts.push((self.now, other)),
            }
        }
    }

    fn t_record(&mut self, ping: bool) -> [u8; 256] {
        let mut frames: Vec<Owned> = core::mem::take(&mut self.t_next);
        frames.sort_by_key(|o| ctl::rank(Dir::T, ctl::type_of(&o.frame())));
        let mut w = RecordWriter::new(Dir::T);
        let mut ping_done = !ping;
        for o in &frames {
            if !ping_done
                && ctl::rank(Dir::T, ctl::type_of(&o.frame())) > ctl::rank(Dir::T, ctl::ty::PING)
            {
                self.ping += 1;
                w.push(&Frame::Ping(self.ping.to_be_bytes())).unwrap();
                ping_done = true;
            }
            w.push(&o.frame()).unwrap();
        }
        if !ping_done {
            self.ping += 1;
            w.push(&Frame::Ping(self.ping.to_be_bytes())).unwrap();
        }
        self.t_tx.seal(&w.finish().unwrap()).unwrap()
    }

    fn feed(&mut self, rec: &[u8; 256]) {
        let mut cx = Ctx {
            rng: &mut self.rng,
            indices: &mut self.idx,
            raw: self.now,
            writable: true,
        };
        let acts = self.r.handle(&mut cx, &Event::Bytes(rec));
        self.absorb(acts, false);
    }

    /// Run to `until`: a record of T every 100 ms, R polled every ms.
    fn advance(&mut self, until: u64) {
        while self.now < until && self.end.is_none() {
            self.now += 1;
            if self.now.is_multiple_of(100) {
                let rec = self.t_record(true);
                self.feed(&rec);
            }
            let acts = self.poll();
            self.absorb(acts, false);
        }
    }

    /// A `CONTROL_STATE` in the next record of T, and the time for R to read
    /// it and answer.
    fn state(&mut self, state: u8, epoch: u16) {
        self.t_next.push(Owned::ControlState { state, epoch });
        let next = (self.now / 100 + 1) * 100 + 20;
        self.advance(next);
    }

    fn sent_since(&self, at: u64) -> Vec<Owned> {
        self.records
            .iter()
            .filter(|(t, _)| *t >= at)
            .flat_map(|(_, f)| f.clone())
            .collect()
    }

    fn commands_since(&self, at: u64) -> Vec<Owned> {
        self.sent_since(at)
            .into_iter()
            .filter(|o| matches!(o, Owned::Command { .. }))
            .collect()
    }

    /// Ask for control, and grant it with epoch `epoch`.
    fn granted(&mut self, epoch: u16) {
        self.r.control().unwrap().request(self.now).unwrap();
        let at = self.now;
        self.advance(self.now + 15);
        assert!(self.sent_since(at).contains(&Owned::ControlRequest));
        self.state(1, epoch);
        assert!(self.r.control_ref().unwrap().controlling());
    }
}

fn cmd(ty: u8, body: &[u8]) -> Owned {
    Owned::Command {
        ty,
        body: body.to_vec(),
    }
}

const RELEASE_ALL: u8 = 0x07;

/// Keep the queue full until the bucket of R is nearly empty, then let the
/// queue drain.
fn empty_the_bucket(g: &mut Rig) {
    for _ in 0..200 {
        while g
            .r
            .control()
            .unwrap()
            .input(Input::MouseRel { dx: 1, dy: 0 })
            .is_ok()
        {}
        g.advance(g.now + 10);
    }
    while g.r.control_ref().unwrap().waiting() > 0 {
        g.advance(g.now + 10);
    }
}

#[test]
fn the_code_of_a_request_is_hmac_of_the_epoch() {
    // Computed with Python's hmac, independently: u32 of the first 4 bytes
    // of HMAC-SHA256(key, epoch u16 big-endian), big-endian, modulo 1000.
    for (e, code) in [(0u16, 534u16), (1, 817), (2, 631), (300, 101), (65534, 290)] {
        assert_eq!(request_code(&[0x11; 32], e).unwrap(), code, "epoch {e}");
    }
}

#[test]
fn the_cost_and_the_filter_of_a_text() {
    assert_eq!(text_cost(1), 1);
    assert_eq!(text_cost(4), 1);
    assert_eq!(text_cost(5), 2);
    assert_eq!(text_cost(4096), 1024);
    assert_eq!(text_cost(0), 1);
    assert_eq!(
        filter("a\u{202e}b\rc\u{378}d\u{200d}e\n\t").as_str(),
        "abcd\u{200d}e\n\t"
    );
}

#[test]
fn a_request_its_code_the_grant_and_the_commands() {
    let mut g = Rig::new(true, false);
    let k = keys();
    assert_eq!(g.r.control_ref().unwrap().code(), None);
    g.r.control().unwrap().request(g.now).unwrap();
    assert!(g.r.control_ref().unwrap().asking());
    let at = g.now;
    g.advance(g.now + 15);
    let sent = g.sent_since(at);
    assert_eq!(
        sent.iter().filter(|o| **o == Owned::ControlRequest).count(),
        1
    );
    // The code of epoch 0, shown while pending.
    assert_eq!(
        g.r.control_ref().unwrap().code(),
        Some(request_code(k.code(), 0).unwrap())
    );
    // A second request while pending: refused.
    assert_eq!(g.r.control().unwrap().request(g.now), Err(Error::State));
    // Inputs before the grant: refused.
    assert_eq!(
        g.r.control().unwrap().input(Input::MouseAbs { x: 1, y: 1 }),
        Err(Error::State)
    );
    let at = g.now;
    g.state(1, 1);
    assert!(g.r.control_ref().unwrap().controlling());
    assert_eq!(g.r.control_ref().unwrap().code(), None);
    // The next record: the ACK first, then RELEASE_ALL before any command.
    let first = g
        .records
        .iter()
        .find(|(t, _)| *t >= at && !g.records.is_empty() && *t > at + 1)
        .unwrap();
    let acks: Vec<_> = g
        .records
        .iter()
        .filter(|(t, f)| *t >= at && f.contains(&Owned::ControlAck(1)))
        .collect();
    assert_eq!(acks.len(), 1, "one ACK");
    let rec = &acks[0].1;
    assert_eq!(rec[0], Owned::ControlAck(1));
    assert!(rec.contains(&cmd(RELEASE_ALL, &[])));
    let _ = first;
    // Now the commands go.
    let c = g.r.control().unwrap();
    c.input(Input::MouseAbs { x: 100, y: 200 }).unwrap();
    c.input(Input::Button {
        button: 1,
        down: true,
    })
    .unwrap();
    c.input(Input::Button {
        button: 1,
        down: false,
    })
    .unwrap();
    c.input(Input::Key {
        code: 0x04,
        down: true,
    })
    .unwrap();
    c.input(Input::Key {
        code: 0x04,
        down: false,
    })
    .unwrap();
    c.input(Input::Scroll { v: 120, h: 0 }).unwrap();
    c.input(Input::MouseRel { dx: -5, dy: 5 }).unwrap();
    let at = g.now;
    g.advance(g.now + 30);
    assert_eq!(
        g.commands_since(at),
        vec![
            cmd(0x01, &[0, 100, 0, 200]),
            cmd(0x03, &[1, 1]),
            cmd(0x03, &[1, 0]),
            cmd(0x05, &[0, 4, 1]),
            cmd(0x05, &[0, 4, 0]),
            cmd(0x04, &[0, 120, 0, 0]),
            cmd(0x02, &[0xFF, 0xFB, 0, 5]),
        ]
    );
    assert!(g.end.is_none());
}

#[test]
fn state_1_only_on_request_or_as_a_resume() {
    // Without a request.
    let mut g = Rig::new(true, false);
    g.state(1, 1);
    assert_eq!(g.end, Some(End::ByeSent(4)));
    // In a session without bit 2: R cannot even ask, and a 1 closes.
    let mut g = Rig::new(false, false);
    assert_eq!(g.r.control().unwrap().request(g.now), Err(Error::State));
    g.state(1, 1);
    assert_eq!(g.end, Some(End::ByeSent(4)));
    // A second 1 after the answer.
    let mut g = Rig::new(true, false);
    g.granted(1);
    g.state(1, 2);
    assert_eq!(g.end, Some(End::ByeSent(4)));
    // 1, 6, 1: the resume.
    let mut g = Rig::new(true, false);
    g.granted(1);
    g.state(6, 2);
    assert!(!g.r.control_ref().unwrap().controlling());
    g.state(1, 3);
    assert!(g.end.is_none());
    assert!(g.r.control_ref().unwrap().controlling());
    // 1, 6, 9, 1: no resume from a 6 that is not the last state seen.
    let mut g = Rig::new(true, false);
    g.granted(1);
    g.state(6, 2);
    g.state(9, 3);
    g.state(1, 4);
    assert_eq!(g.end, Some(End::ByeSent(4)));
    // A 1 answers a request withdrawn with a CONTROL_RELEASE that T had not
    // yet seen: taken, then the 0 of the release.
    let mut g = Rig::new(true, false);
    g.r.control().unwrap().request(g.now).unwrap();
    g.advance(g.now + 15);
    g.r.control().unwrap().release().unwrap();
    g.advance(g.now + 15);
    assert!(g.sent_since(0).contains(&Owned::ControlRelease));
    g.state(1, 1);
    assert!(g.end.is_none());
    g.state(0, 2);
    assert!(g.end.is_none());
    assert_eq!(g.r.control_ref().unwrap().state(), 0);
}

#[test]
fn state_6_only_in_state_1() {
    for before in [None, Some(0u8), Some(2), Some(9)] {
        let mut g = Rig::new(true, false);
        let mut e = 0;
        if let Some(s) = before {
            g.state(s, 1);
            e = 1;
        }
        g.state(6, e + 1);
        assert_eq!(g.end, Some(End::ByeSent(4)), "{before:?}");
    }
    // 6 after 6.
    let mut g = Rig::new(true, false);
    g.granted(1);
    g.state(6, 2);
    g.state(6, 3);
    assert_eq!(g.end, Some(End::ByeSent(4)));
}

#[test]
fn the_epoch_is_the_previous_one_plus_1() {
    for (first, second) in [(2u16, None), (0, None), (1, Some(1u16)), (1, Some(3))] {
        let mut g = Rig::new(true, false);
        g.state(0, first);
        if let Some(e) = second {
            assert!(g.end.is_none());
            g.state(2, e);
        }
        assert_eq!(g.end, Some(End::ByeSent(4)), "{first} {second:?}");
    }
    // Every other state without a request is taken, each with its ACK.
    let mut g = Rig::new(true, false);
    for (i, s) in [0u8, 2, 3, 4, 5, 7, 8, 9].into_iter().enumerate() {
        let e = u16::try_from(i).unwrap() + 1;
        g.state(s, e);
        assert!(g.end.is_none(), "{s}");
        assert_eq!(g.r.control_ref().unwrap().epoch(), e);
    }
    let acks: Vec<Owned> = g
        .sent_since(0)
        .into_iter()
        .filter(|o| matches!(o, Owned::ControlAck(_)))
        .collect();
    assert_eq!(acks, (1..=8).map(Owned::ControlAck).collect::<Vec<_>>());
}

#[test]
fn when_r_may_ask() {
    let mut g = Rig::new(true, false);
    let c = g.r.control().unwrap();
    c.request(g.now).unwrap();
    g.advance(g.now + 15);
    // Refused at once (2): the next request waits 2.1 s from the answer.
    g.state(2, 1);
    let answered = g.now - 20 + 1;
    let c = g.r.control().unwrap();
    assert_eq!(
        c.next_request_at().map(|t| t >= answered + 2099),
        Some(true)
    );
    let t0 = c.next_request_at().unwrap();
    assert_eq!(c.request(t0 - 1), Err(Error::State));
    g.advance(t0);
    g.r.control().unwrap().request(g.now).unwrap();
    // The code of the epoch of the last state seen (1).
    g.advance(g.now + 15);
    assert_eq!(
        g.r.control_ref().unwrap().code(),
        Some(request_code(keys().code(), 1).unwrap())
    );
    g.state(1, 2);
    // Not in state 1, nor in 6, nor while a release waits.
    assert_eq!(
        g.r.control().unwrap().request(g.now + 10_000),
        Err(Error::State)
    );
    g.state(6, 3);
    assert_eq!(
        g.r.control().unwrap().request(g.now + 10_000),
        Err(Error::State)
    );
    g.state(1, 4);
    g.r.control().unwrap().release().unwrap();
    g.advance(g.now + 15);
    assert_eq!(
        g.r.control().unwrap().request(g.now + 10_000),
        Err(Error::State)
    );
    g.state(0, 5);
    g.advance(g.now + 2200);
    g.r.control().unwrap().request(g.now).unwrap();
    assert!(g.end.is_none());
    // With outcome 4, not before VIEW_STATE 1.
    let mut g = Rig::new(true, true);
    assert_eq!(g.r.control().unwrap().request(g.now), Err(Error::State));
    g.t_next.push(Owned::ViewState(1));
    g.advance(g.now + 120);
    g.r.control().unwrap().request(g.now).unwrap();
}

#[test]
fn a_release_withdraws_or_ends_and_waits_for_its_answer() {
    let mut g = Rig::new(true, false);
    // Nothing to release.
    assert_eq!(g.r.control().unwrap().release(), Err(Error::State));
    // A request not yet sent is simply dropped.
    g.r.control().unwrap().request(g.now).unwrap();
    g.r.control().unwrap().release().unwrap();
    let at = g.now;
    g.advance(g.now + 30);
    assert!(!g.sent_since(at).contains(&Owned::ControlRequest));
    assert!(!g.sent_since(at).contains(&Owned::ControlRelease));
    // A grant: the release drops the inputs waiting, and no more inputs.
    g.advance(g.now + 2200);
    g.granted(1);
    // Fill the bucket's worth so that some wait.
    for i in 0..3000u16 {
        let _ = g.r.control().unwrap().input(Input::MouseRel {
            dx: 1,
            dy: i16::try_from(i % 2).unwrap(),
        });
    }
    assert!(g.r.control_ref().unwrap().waiting() > 0);
    g.r.control().unwrap().release().unwrap();
    assert_eq!(g.r.control_ref().unwrap().waiting(), 0);
    assert_eq!(g.r.control().unwrap().release(), Err(Error::State));
    assert_eq!(
        g.r.control().unwrap().input(Input::MouseAbs { x: 0, y: 0 }),
        Err(Error::State)
    );
    let at = g.now;
    g.advance(g.now + 15);
    assert_eq!(
        g.sent_since(at)
            .iter()
            .filter(|o| **o == Owned::ControlRelease)
            .count(),
        1
    );
    g.state(0, 2);
    assert_eq!(g.r.control_ref().unwrap().state(), 0);
    assert!(g.end.is_none());
}

#[test]
fn the_bucket_of_r() {
    let mut g = Rig::new(true, false);
    g.granted(1);
    let start = g.records.len();
    let tokens0 = g.r.control_ref().unwrap().tokens();
    assert!(tokens0 <= R_TOKENS);
    for _ in 0..WAITING_MAX {
        g.r.control()
            .unwrap()
            .input(Input::MouseRel { dx: 1, dy: 0 })
            .unwrap();
    }
    assert_eq!(
        g.r.control()
            .unwrap()
            .input(Input::MouseRel { dx: 1, dy: 0 }),
        Err(Error::Full)
    );
    // Keep the queue full for 3 s: at most what the bucket allows per
    // record, never more than tokens + 8 per record overall.
    let mut sent = 0usize;
    for _ in 0..300 {
        g.advance(g.now + 10);
        while g
            .r
            .control()
            .unwrap()
            .input(Input::MouseRel { dx: 1, dy: 0 })
            .is_ok()
        {}
    }
    let records = &g.records[start..];
    for (_, f) in records {
        sent += f
            .iter()
            .filter(|o| matches!(o, Owned::Command { ty: 2, .. }))
            .count();
    }
    let n = records.len();
    assert!(n >= 299, "{n}");
    assert!(
        sent <= usize::from(tokens0) + n * usize::from(R_TOKENS_PER_RECORD),
        "{sent} in {n} records"
    );
    // After the bucket emptied, 8 per record.
    let tail: Vec<usize> = records[n - 50..]
        .iter()
        .map(|(_, f)| {
            f.iter()
                .filter(|o| matches!(o, Owned::Command { ty: 2, .. }))
                .count()
        })
        .collect();
    assert!(
        tail.iter().all(|&c| c == usize::from(R_TOKENS_PER_RECORD)),
        "{tail:?}"
    );
    assert!(g.end.is_none());
}

#[test]
fn release_all_comes_right_after_the_ack_of_state_1() {
    // With the bucket empty and commands of any state waiting, the record
    // with the ACK of state 1 has RELEASE_ALL before them.
    let mut g = Rig::new(true, false);
    g.r.control().unwrap().request(g.now).unwrap();
    g.advance(g.now + 15);
    for _ in 0..30 {
        for _ in 0..200u16 {
            let _ = g.r.control().unwrap().video_wanted(true);
        }
        g.advance(g.now + 10);
    }
    assert!(g.r.control_ref().unwrap().waiting() > 0);
    assert!(g.r.control_ref().unwrap().tokens() < 8);
    g.state(1, 1);
    let rec = g
        .records
        .iter()
        .find(|(_, f)| f.contains(&Owned::ControlAck(1)))
        .map(|(_, f)| f.clone())
        .unwrap();
    let first_cmd = rec
        .iter()
        .find(|o| matches!(o, Owned::Command { .. }))
        .unwrap();
    assert_eq!(*first_cmd, cmd(RELEASE_ALL, &[]));
    assert_eq!(rec[0], Owned::ControlAck(1));
}

#[test]
fn a_release_that_a_state_made_useless_is_not_sent() {
    // R asks to release, and before its record the grant ends (9): the
    // release is not sent, and R may ask again 2.1 s later (it would wait
    // for an answer that T never gives).
    let mut g = Rig::new(true, false);
    g.granted(1);
    // Past the 2.1 s from the answer to the request, between two turns of
    // R (every 10 ms from the first PING, at 100 ms).
    g.advance(g.now + 2200);
    let mid = (g.now / 10 + 1) * 10 + 4;
    g.advance(mid);
    g.r.control().unwrap().release().unwrap();
    g.t_next.push(Owned::ControlState { state: 9, epoch: 2 });
    let at = g.now + 1;
    // A record of T before the next turn of R: the release is still due,
    // and no request until it is dropped.
    g.now += 1;
    let rec = g.t_record(true);
    g.feed(&rec);
    assert_eq!(g.r.control().unwrap().request(g.now), Err(Error::State));
    g.advance(g.now + 50);
    assert!(!g.sent_since(at).contains(&Owned::ControlRelease));
    assert_eq!(g.r.control_ref().unwrap().state(), 9);
    g.advance(g.now + 2200);
    g.r.control().unwrap().request(g.now).unwrap();
}

#[test]
fn texts_in_pieces_filtered_with_their_cost() {
    let mut g = Rig::new(true, false);
    g.granted(1);
    // 1500 bytes of two-byte characters with a character that closes and
    // one not assigned among them; then a key that waits behind the text.
    let raw: String = "\u{e9}".repeat(750) + "\u{202e}\u{378}";
    let c = g.r.control().unwrap();
    c.text(&raw).unwrap();
    c.input(Input::Key {
        code: 0x05,
        down: true,
    })
    .unwrap();
    let at = g.now;
    g.advance(g.now + 200);
    let cmds = g.commands_since(at);
    let pieces: Vec<&Vec<u8>> = cmds
        .iter()
        .filter_map(|o| match o {
            Owned::Command { ty: 6, body } => Some(body),
            _ => None,
        })
        .collect();
    assert!(pieces.len() >= 7, "{}", pieces.len());
    let mut whole = Vec::new();
    for (i, p) in pieces.iter().enumerate() {
        let last = i + 1 == pieces.len();
        assert_eq!(p[0], u8::from(last));
        assert!(p.len() - 1 <= 220 && !p[1..].is_empty());
        assert!(
            core::str::from_utf8(&p[1..]).is_ok(),
            "cut between characters"
        );
        whole.extend_from_slice(&p[1..]);
    }
    assert_eq!(whole, "\u{e9}".repeat(750).as_bytes());
    // The key after the last piece.
    let last_piece = cmds
        .iter()
        .rposition(|o| matches!(o, Owned::Command { ty: 6, .. }))
        .unwrap();
    let key = cmds
        .iter()
        .position(|o| *o == cmd(0x05, &[0, 5, 1]))
        .unwrap();
    assert!(key > last_piece);
    // A text above 4096 bytes goes as several texts.
    g.advance(g.now + 3000);
    let at = g.now;
    g.r.control().unwrap().text(&"x".repeat(5000)).unwrap();
    g.advance(g.now + 4000);
    let lasts = g
        .commands_since(at)
        .iter()
        .filter(|o| matches!(o, Owned::Command { ty: 6, body } if body[0] == 1))
        .count();
    assert_eq!(lasts, 2);
    // A whole text pays its cost: from a full bucket, a text of 4096 bytes
    // leaves R with nothing, and the commands after it wait for the 8
    // tokens of each record.
    g.advance(g.now + 3000);
    assert_eq!(g.r.control_ref().unwrap().tokens(), R_TOKENS);
    let c = g.r.control().unwrap();
    c.text(&"w".repeat(4096)).unwrap();
    for _ in 0..100 {
        c.input(Input::MouseRel { dx: 1, dy: 1 }).unwrap();
    }
    let at = g.now + 1;
    g.advance(g.now + 1000);
    let per: Vec<usize> = g
        .records
        .iter()
        .filter(|(t, _)| *t >= at)
        .map(|(_, f)| {
            f.iter()
                .filter(|o| matches!(o, Owned::Command { ty: 2, .. }))
                .count()
        })
        .collect();
    assert!(per.iter().all(|&n| n <= 8), "{per:?}");
    assert_eq!(per.iter().sum::<usize>(), 100);
    // A text that the filter empties sends nothing.
    let at = g.now;
    g.r.control().unwrap().text("\u{202e}\r").unwrap();
    assert_eq!(g.r.control_ref().unwrap().waiting(), 0);
    g.advance(g.now + 30);
    assert!(g.commands_since(at).is_empty());
    assert!(g.end.is_none());
}

#[test]
fn the_last_piece_waits_for_the_cost_of_the_whole_text() {
    let mut g = Rig::new(true, false);
    g.granted(1);
    // Empty the bucket with commands, then a text of 4096 bytes: its last
    // piece leaves only when the bucket has 1024 tokens.
    empty_the_bucket(&mut g);
    let low = g.r.control_ref().unwrap().tokens();
    assert!(low < 100, "{low}");
    let at = g.now;
    g.r.control().unwrap().text(&"y".repeat(4096)).unwrap();
    g.advance(g.now + 3000);
    let recs: Vec<&(u64, Vec<Owned>)> = g.records.iter().filter(|(t, _)| *t >= at).collect();
    let last_at = recs
        .iter()
        .find(|(_, f)| {
            f.iter()
                .any(|o| matches!(o, Owned::Command { ty: 6, body } if body[0] == 1))
        })
        .map(|(t, _)| *t)
        .unwrap();
    let first_at = recs
        .iter()
        .find(|(_, f)| f.iter().any(|o| matches!(o, Owned::Command { ty: 6, .. })))
        .map(|(t, _)| *t)
        .unwrap();
    // The pieces before the last go at once; the last waits for about
    // (1024 - low) / 8 records.
    let records_waited = recs
        .iter()
        .filter(|(t, _)| *t > first_at && *t <= last_at)
        .count();
    let need = usize::from(1024 - low).div_ceil(usize::from(R_TOKENS_PER_RECORD));
    assert!(
        records_waited + 2 >= need && records_waited <= need + 2,
        "{records_waited} {need}"
    );
}

#[test]
fn a_text_waits_for_the_modifiers() {
    let mut g = Rig::new(true, false);
    g.granted(1);
    let c = g.r.control().unwrap();
    c.input(Input::Key {
        code: 0xE0,
        down: true,
    })
    .unwrap();
    c.text("hello").unwrap();
    c.input(Input::Key {
        code: 0x19,
        down: true,
    })
    .unwrap();
    let at = g.now;
    g.advance(g.now + 50);
    assert_eq!(
        g.commands_since(at),
        vec![cmd(0x05, &[0, 0xE0, 1]), cmd(0x05, &[0, 0x19, 1])],
        "the text is held"
    );
    let c = g.r.control().unwrap();
    c.input(Input::Key {
        code: 0x19,
        down: false,
    })
    .unwrap();
    c.input(Input::Key {
        code: 0xE0,
        down: false,
    })
    .unwrap();
    let at = g.now;
    g.advance(g.now + 50);
    assert_eq!(
        g.commands_since(at),
        vec![
            cmd(0x05, &[0, 0x19, 0]),
            cmd(0x05, &[0, 0xE0, 0]),
            cmd(0x06, b"\x01hello"),
        ]
    );
}

#[test]
fn only_changes_of_keys_and_buttons_and_merged_moves() {
    let mut g = Rig::new(true, false);
    g.granted(1);
    // Fill the bucket out so that the commands wait together.
    let c = g.r.control().unwrap();
    for (x, b) in [(1u16, false), (2, false), (3, true), (4, false)] {
        c.input(Input::MouseAbs { x, y: 0 }).unwrap();
        if b {
            c.input(Input::Button {
                button: 3,
                down: true,
            })
            .unwrap();
            c.input(Input::Button {
                button: 3,
                down: true,
            })
            .unwrap();
        }
    }
    c.input(Input::Key {
        code: 0x07,
        down: false,
    })
    .unwrap();
    c.input(Input::Button {
        button: 2,
        down: false,
    })
    .unwrap();
    assert_eq!(
        c.input(Input::Key {
            code: 0x66,
            down: true
        }),
        Err(Error::Format(wfss_wire::WireError::Range))
    );
    assert_eq!(
        c.input(Input::MouseRel { dx: 4097, dy: 0 }),
        Err(Error::Format(wfss_wire::WireError::Range))
    );
    let at = g.now;
    g.advance(g.now + 30);
    assert_eq!(
        g.commands_since(at),
        vec![
            cmd(0x01, &[0, 3, 0, 0]),
            cmd(0x03, &[3, 1]),
            cmd(0x01, &[0, 4, 0, 0]),
        ]
    );
}

#[test]
fn release_all_and_video_wanted_in_any_state() {
    let mut g = Rig::new(true, false);
    let c = g.r.control().unwrap();
    c.release_all().unwrap();
    c.release_all().unwrap();
    c.video_wanted(false).unwrap();
    c.video_wanted(true).unwrap();
    let at = g.now;
    g.advance(g.now + 30);
    assert_eq!(
        g.commands_since(at),
        vec![cmd(RELEASE_ALL, &[]), cmd(0x08, &[0]), cmd(0x08, &[1])]
    );
    // In state 1, in the middle of a text: the rest of it is not sent.
    g.granted(1);
    g.advance(g.now + 30);
    empty_the_bucket(&mut g);
    g.r.control().unwrap().text(&"z".repeat(4000)).unwrap();
    g.advance(g.now + 40);
    let at = g.now + 1;
    g.r.control().unwrap().release_all().unwrap();
    g.advance(g.now + 1000);
    let after = g.commands_since(at);
    assert_eq!(after, vec![cmd(RELEASE_ALL, &[])]);
    assert!(g.end.is_none());
}

#[test]
fn a_state_other_than_1_drops_the_inputs_and_pauses_stop_them() {
    let mut g = Rig::new(true, false);
    g.granted(1);
    g.advance(g.now + 30);
    for _ in 0..1500 {
        let _ =
            g.r.control()
                .unwrap()
                .input(Input::MouseRel { dx: 1, dy: 0 });
    }
    let _ = g.r.control().unwrap().video_wanted(true);
    assert!(g.r.control_ref().unwrap().waiting() > 0);
    // A 6 arrives: the inputs waiting are dropped, VIDEO_WANTED stays.
    g.t_next.push(Owned::ControlState { state: 6, epoch: 2 });
    let next = (g.now / 100 + 1) * 100;
    g.advance(next);
    let at = g.now;
    g.advance(g.now + 30);
    assert!(
        g.commands_since(at)
            .iter()
            .all(|o| matches!(o, Owned::Command { ty: 8, .. }))
    );
    assert_eq!(
        g.r.control().unwrap().input(Input::MouseAbs { x: 0, y: 0 }),
        Err(Error::State)
    );
    g.state(1, 3);
    // Paused (the video behind): one RELEASE_ALL, then no inputs.
    let at = g.now;
    g.r.control().unwrap().set_paused(true).unwrap();
    g.r.control().unwrap().set_paused(true).unwrap();
    assert_eq!(
        g.r.control().unwrap().input(Input::MouseAbs { x: 0, y: 0 }),
        Err(Error::State)
    );
    assert_eq!(g.r.control().unwrap().text("a"), Err(Error::State));
    g.advance(g.now + 30);
    assert_eq!(g.commands_since(at), vec![cmd(RELEASE_ALL, &[])]);
    g.r.control().unwrap().set_paused(false).unwrap();
    g.r.control()
        .unwrap()
        .input(Input::MouseAbs { x: 0, y: 0 })
        .unwrap();
    // VIDEO_WANTED 0 in state 1: RELEASE_ALL, then no inputs until a 1.
    g.r.control().unwrap().video_wanted(false).unwrap();
    assert_eq!(
        g.r.control().unwrap().input(Input::MouseAbs { x: 0, y: 0 }),
        Err(Error::State)
    );
    let at = g.now;
    g.advance(g.now + 30);
    assert_eq!(
        g.commands_since(at),
        vec![cmd(RELEASE_ALL, &[]), cmd(0x08, &[0])]
    );
    g.r.control().unwrap().video_wanted(true).unwrap();
    g.r.control()
        .unwrap()
        .input(Input::MouseAbs { x: 0, y: 0 })
        .unwrap();
    assert!(g.end.is_none());
}

#[test]
fn nothing_after_the_end() {
    let mut g = Rig::new(true, false);
    g.granted(1);
    g.r.control()
        .unwrap()
        .input(Input::MouseAbs { x: 0, y: 0 })
        .unwrap();
    let mut cx = Ctx {
        rng: &mut g.rng,
        indices: &mut g.idx,
        raw: g.now,
        writable: true,
    };
    let acts = g.r.handle(&mut cx, &Event::Close(0));
    g.absorb(acts, false);
    let c = g.r.control().unwrap();
    assert_eq!(c.input(Input::MouseAbs { x: 0, y: 0 }), Err(Error::State));
    assert_eq!(c.release_all(), Err(Error::State));
    assert_eq!(c.video_wanted(true), Err(Error::State));
    assert_eq!(c.request(10_000_000), Err(Error::State));
    assert_eq!(c.waiting(), 0);
    g.advance(g.now + 200);
    assert_eq!(g.end, Some(End::ByeSent(0)));
}
