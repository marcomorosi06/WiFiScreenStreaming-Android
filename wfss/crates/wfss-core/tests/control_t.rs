// Tests of the control side of T (part 5 of the specification,
// crate::control_t), fed by hand with the records and frames that the
// sessions of the viewers would hand: the epoch and the commands (section
// 30.2), CONTROL_RELEASE (30.3), silence, echo and resume (30.4), geometry
// (30.5), the limit on the requests (30.6), the pending request (30.7), one
// question at a time and the order of the causes (30.8), the conditions and
// the code (31), the pauses (31.4), the ends (32), the commands on T (33.5
// to 33.9), the pairing approvals during a grant.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    clippy::many_single_char_names,
    clippy::needless_pass_by_value,
    clippy::comparison_chain,
    missing_docs,
    reason = "test code"
)]

use wfss_core::Error;
use wfss_core::control::request_code;
use wfss_core::control_t::{Action, ControlTx, Grantable, Inject, Now, OtherKind, Question};
use wfss_core::geometry::{Layout, Monitor, Point};
use wfss_core::session::{Owned, RecordIn};

const K1: [u8; 32] = [7; 32];
const K2: [u8; 32] = [9; 32];
const CAN: Grantable = Grantable {
    control: true,
    guest: false,
    view_open: true,
};

fn layout(w: u32, h: u32) -> Layout {
    Layout::new(&[Monitor {
        stream: 5,
        x: 0,
        y: 0,
        w,
        h,
    }])
    .unwrap()
}

struct Rig {
    c: ControlTx,
    now: Now,
    acts: Vec<Action>,
}

impl Rig {
    fn new() -> Self {
        let mut c = ControlTx::new();
        let now = Now {
            raw: 1_000_000,
            boot: 5_000_000,
        };
        c.set_conditions(true, true, now);
        c.geometry(layout(1920, 1080), now);
        c.video_started(now);
        c.add(1, 10, &K1, CAN, 1).unwrap();
        c.add(2, 20, &K2, CAN, 1).unwrap();
        let mut r = Self {
            c,
            now,
            acts: Vec::new(),
        };
        r.rec(1, Some(20));
        r.rec(2, Some(20));
        r.take();
        r
    }

    fn take(&mut self) -> Vec<Action> {
        let a = self.c.take();
        self.acts.extend(a.iter().cloned());
        a
    }

    /// A record of viewer `v` now, with a PONG of this round trip (the
    /// echo counts from its PING), or without a PONG.
    fn rec(&mut self, v: u64, rtt: Option<u64>) {
        let echo_base = rtt.map(|r| self.now.raw - r);
        self.rec_with(v, echo_base, rtt.map(|r| (self.now.raw - r, r)));
    }

    fn rec_with(&mut self, v: u64, echo_base: Option<u64>, pong: Option<(u64, u64)>) {
        let r = RecordIn {
            at: self.now.raw,
            echo_base,
            pong,
        };
        self.c.record(v, &r, self.now);
    }

    fn f(&mut self, v: u64, o: Owned) -> Vec<Action> {
        self.c.frame(v, &o, self.now);
        self.take()
    }

    fn tick(&mut self, ms: u64) -> Vec<Action> {
        self.now.raw += ms;
        self.now.boot += ms;
        self.c.poll(self.now);
        self.take()
    }

    /// Advance with a fresh record of every viewer each 10 ms.
    fn live(&mut self, ms: u64) -> Vec<Action> {
        let mut out = Vec::new();
        for _ in 0..ms / 10 {
            out.extend(self.tick(10));
            self.rec(1, Some(20));
            self.rec(2, Some(20));
            out.extend(self.take());
        }
        out
    }

    /// Viewer `v` asks, the question appears, the person types the code,
    /// accepts the window; then the ACK.
    fn grant(&mut self, v: u64) -> u16 {
        let k = if v == 1 { K1 } else { K2 };
        let e = self.c.state(v).unwrap().1;
        let a = self.f(v, Owned::ControlRequest);
        assert!(a.contains(&Action::Show(Question::Control(v))), "{a:?}");
        self.live(1000);
        assert_eq!(self.c.yes(request_code(&k, e).unwrap(), self.now), Ok(true));
        let a = self.take();
        assert!(a.contains(&Action::OpenPortal(v)), "{a:?}");
        self.c.portal_accepted(v, self.now).unwrap();
        let a = self.take();
        assert!(a.contains(&Action::Granted(v)), "{a:?}");
        let (s, e) = self.c.state(v).unwrap();
        assert_eq!(s, 1);
        assert_eq!(sent(&a, v), vec![(1, e)]);
        self.f(v, Owned::ControlAck(e));
        e
    }
}

fn sent(a: &[Action], v: u64) -> Vec<(u8, u16)> {
    a.iter()
        .filter_map(|x| match x {
            Action::Send {
                viewer,
                frame: Owned::ControlState { state, epoch },
            } if *viewer == v => Some((*state, *epoch)),
            _ => None,
        })
        .collect()
}

fn injected(a: &[Action]) -> Vec<Inject> {
    a.iter()
        .filter_map(|x| match x {
            Action::Inject { input, .. } => Some(input.clone()),
            _ => None,
        })
        .collect()
}

fn closed(a: &[Action], v: u64) -> Option<u8> {
    a.iter().find_map(|x| match x {
        Action::Close { viewer, reason } if *viewer == v => Some(*reason),
        _ => None,
    })
}

fn cmd(ty: u8, body: &[u8]) -> Owned {
    Owned::Command {
        ty,
        body: body.to_vec(),
    }
}

fn key(code: u8, down: bool) -> Owned {
    cmd(0x05, &[0, code, u8::from(down)])
}

fn text(last: bool, s: &str) -> Owned {
    let mut b = vec![u8::from(last)];
    b.extend_from_slice(s.as_bytes());
    cmd(0x06, &b)
}

#[test]
fn a_grant_and_its_commands() {
    let mut g = Rig::new();
    g.grant(1);
    let mut a = g.f(1, cmd(0x01, &[0xFF, 0xFF, 0, 0]));
    a.extend(g.f(1, cmd(0x02, &[0xFF, 0xF6, 0, 5])));
    a.extend(g.f(1, cmd(0x03, &[1, 1])));
    a.extend(g.f(1, cmd(0x03, &[1, 0])));
    a.extend(g.f(1, cmd(0x04, &[0, 120, 0xFF, 0x88])));
    a.extend(g.f(1, key(0x04, true)));
    a.extend(g.f(1, key(0x04, false)));
    a.extend(g.f(1, text(true, "ciao\u{378}!")));
    assert_eq!(
        injected(&a),
        vec![
            Inject::Pointer(Point {
                stream: 5,
                x: 1919,
                y: 0
            }),
            Inject::Pointer(Point {
                stream: 5,
                x: 1909,
                y: 5
            }),
            Inject::Button {
                code: 0x110,
                down: true
            },
            Inject::Button {
                code: 0x110,
                down: false
            },
            Inject::Scroll { v: 120, h: -120 },
            Inject::Key {
                code: 30,
                down: true
            },
            Inject::Key {
                code: 30,
                down: false
            },
            Inject::Text("ciao!".into()),
        ]
    );
    // MOUSE_REL from the centre at the start of a grant.
    let mut g = Rig::new();
    g.grant(1);
    let a = g.f(1, cmd(0x02, &[0, 1, 0, 1]));
    assert_eq!(
        injected(&a),
        vec![Inject::Pointer(Point {
            stream: 5,
            x: 960,
            y: 540
        })]
    );
}

#[test]
fn the_epoch_rules_of_the_commands() {
    let mut g = Rig::new();
    // Before any state: dropped without cost.
    let t0 = g.c.tokens(1).unwrap();
    let a = g.f(1, cmd(0x01, &[0, 0, 0, 0]));
    assert!(a.is_empty());
    assert_eq!(g.c.tokens(1), Some(t0));
    let e = g.grant(1);
    // A past ACK is ignored; a future one closes.
    assert!(g.f(1, Owned::ControlAck(e - 1)).is_empty());
    // Commands before the ACK of a new epoch: dropped without cost.
    g.rec(1, Some(20));
    g.f(1, Owned::ControlRelease);
    let (s, e2) = g.c.state(1).unwrap();
    assert_eq!(s, 0);
    let t = g.c.tokens(1).unwrap();
    assert!(g.f(1, cmd(0x01, &[0, 0, 0, 0])).is_empty());
    assert!(g.f(1, text(false, "x")).is_empty());
    assert_eq!(g.c.tokens(1), Some(t));
    // After the ACK of the 0: BYE 4.
    g.f(1, Owned::ControlAck(e2));
    let a = g.f(1, cmd(0x01, &[0, 0, 0, 0]));
    assert_eq!(closed(&a, 1), Some(4));
    // A future ACK.
    let mut g = Rig::new();
    let e = g.grant(1);
    let a = g.f(1, Owned::ControlAck(e + 1));
    assert_eq!(closed(&a, 1), Some(4));
    assert!(a.contains(&Action::Ended {
        viewer: 1,
        state: 0
    }));
    assert_eq!(g.c.holder(), None);
}

#[test]
fn release_all_and_video_wanted_in_every_state() {
    let mut g = Rig::new();
    let t0 = g.c.tokens(1).unwrap();
    let a = g.f(1, cmd(0x07, &[]));
    assert!(a.is_empty());
    let a = g.f(1, cmd(0x08, &[0]));
    assert_eq!(
        a,
        vec![Action::VideoWanted {
            viewer: 1,
            on: false
        }]
    );
    assert_eq!(g.c.tokens(1), Some(t0 - 2));
    // In a grant RELEASE_ALL releases what is pressed.
    g.grant(1);
    g.f(1, key(0xE1, true));
    g.f(1, cmd(0x03, &[3, 1]));
    let a = g.f(1, cmd(0x07, &[]));
    assert_eq!(
        injected(&a),
        vec![
            Inject::Key {
                code: 42,
                down: false
            },
            Inject::Button {
                code: 0x111,
                down: false
            }
        ]
    );
    // And again nothing.
    assert!(injected(&g.f(1, cmd(0x07, &[]))).is_empty());
}

#[test]
fn the_bucket_of_t() {
    let mut g = Rig::new();
    g.grant(1);
    let start = g.c.tokens(1).unwrap();
    assert!(start <= 2048);
    // A record adds 10, up to 2048.
    let mut spent = 0u16;
    for _ in 0..start {
        let a = g.f(1, cmd(0x04, &[0, 1, 0, 0]));
        assert!(closed(&a, 1).is_none());
        spent += 1;
    }
    assert_eq!(g.c.tokens(1), Some(0));
    g.rec(1, Some(20));
    assert_eq!(g.c.tokens(1), Some(10));
    for _ in 0..10 {
        g.f(1, cmd(0x04, &[0, 1, 0, 0]));
    }
    let a = g.f(1, cmd(0x04, &[0, 1, 0, 0]));
    assert_eq!(closed(&a, 1), Some(4));
    assert_eq!(spent, start);
    // Full at 2048.
    let mut g = Rig::new();
    for _ in 0..300 {
        g.rec(1, Some(20));
    }
    assert_eq!(g.c.tokens(1), Some(2048));
    // A whole text pays ceil(L / 4) with its last piece, nothing before.
    let mut g = Rig::new();
    g.grant(1);
    let t = g.c.tokens(1).unwrap();
    g.f(1, text(false, &"a".repeat(220)));
    assert_eq!(g.c.tokens(1), Some(t));
    g.f(1, text(true, &"b".repeat(9)));
    assert_eq!(g.c.tokens(1), Some(t - 58));
}

#[test]
fn texts_on_t() {
    let mut g = Rig::new();
    g.grant(1);
    // Gathered and applied whole.
    assert!(injected(&g.f(1, text(false, "ab"))).is_empty());
    let a = g.f(1, text(true, "cd"));
    assert_eq!(injected(&a), vec![Inject::Text("abcd".into())]);
    // VIDEO_WANTED between pieces is fine; RELEASE_ALL drops them.
    g.f(1, text(false, "xy"));
    assert_eq!(
        g.f(1, cmd(0x08, &[1])),
        vec![Action::VideoWanted {
            viewer: 1,
            on: true
        }]
    );
    g.f(1, cmd(0x07, &[]));
    let a = g.f(1, text(true, "z"));
    assert_eq!(injected(&a), vec![Inject::Text("z".into())]);
    // With a modifier pressed: dropped without closing.
    g.f(1, key(0xE0, true));
    let a = g.f(1, text(true, "nope"));
    assert!(injected(&a).is_empty() && closed(&a, 1).is_none());
    g.f(1, key(0xE0, false));
    // Only unassigned characters: nothing applied.
    assert!(injected(&g.f(1, text(true, "\u{378}"))).is_empty());
    // Beyond 4096 bytes: BYE 4.
    for _ in 0..18 {
        g.rec(1, Some(20));
        g.f(1, text(false, &"q".repeat(220)));
    }
    g.rec(1, Some(20));
    let a = g.f(1, text(true, &"q".repeat(137)));
    assert_eq!(closed(&a, 1), Some(4));
    // Exactly 4096 passes.
    let mut g = Rig::new();
    g.grant(1);
    for _ in 0..18 {
        g.f(1, text(false, &"q".repeat(220)));
    }
    let a = g.f(1, text(true, &"q".repeat(136)));
    assert_eq!(
        injected(&a),
        vec![Inject::Text("q".repeat(4096).as_str().into())]
    );
    // An input between two pieces: BYE 4.
    for c in [
        cmd(0x01, &[0, 0, 0, 0]),
        cmd(0x02, &[0, 0, 0, 0]),
        cmd(0x03, &[1, 1]),
        cmd(0x04, &[0, 0, 0, 0]),
        key(0x04, true),
    ] {
        let mut g = Rig::new();
        g.grant(1);
        g.f(1, text(false, "a"));
        let a = g.f(1, c);
        assert_eq!(closed(&a, 1), Some(4));
    }
    // A change of state drops the pieces held.
    let mut g = Rig::new();
    g.grant(1);
    g.f(1, text(false, "half a password"));
    let a = g.tick(600);
    assert_eq!(sent(&a, 1).last().map(|s| s.0), Some(6));
    let e = g.c.state(1).unwrap().1;
    g.f(1, Owned::ControlAck(e));
    g.now.raw += 10;
    g.rec_with(1, Some(g.now.raw - 10), Some((g.now.raw - 10, 10)));
    let a = g.take();
    assert_eq!(sent(&a, 1).last().map(|s| s.0), Some(1));
    let e = g.c.state(1).unwrap().1;
    g.f(1, Owned::ControlAck(e));
    let a = g.f(1, text(true, "!"));
    assert_eq!(injected(&a), vec![Inject::Text("!".into())]);
}

#[test]
fn keys_and_buttons_on_t() {
    let mut g = Rig::new();
    g.grant(1);
    // Only changes.
    assert_eq!(injected(&g.f(1, key(0x04, true))).len(), 1);
    assert!(injected(&g.f(1, key(0x04, true))).is_empty());
    assert_eq!(injected(&g.f(1, key(0x04, false))).len(), 1);
    assert!(injected(&g.f(1, key(0x04, false))).is_empty());
    assert!(injected(&g.f(1, cmd(0x03, &[2, 0]))).is_empty());
    assert_eq!(injected(&g.f(1, cmd(0x03, &[2, 1]))).len(), 1);
    assert!(injected(&g.f(1, cmd(0x03, &[2, 1]))).is_empty());
    g.f(1, cmd(0x03, &[2, 0]));
    // At most 16 keys.
    for k in 0x04..0x14u8 {
        assert_eq!(injected(&g.f(1, key(k, true))).len(), 1);
    }
    assert!(injected(&g.f(1, key(0x14, true))).is_empty());
    assert!(
        injected(&g.f(1, key(0x14, false))).is_empty(),
        "never pressed"
    );
    // Released at the end, in order.
    let a = g.f(1, Owned::ControlRelease);
    let ups: Vec<Inject> = (0x04..0x14u8)
        .map(|k| Inject::Key {
            code: wfss_wire::hid::evdev(u16::from(k)).unwrap(),
            down: false,
        })
        .collect();
    assert_eq!(injected(&a), ups);
}

#[test]
fn the_blocked_combinations() {
    let combos: [&[u8]; 10] = [
        &[0xE0, 0xE2, 0x4C],
        &[0x4C, 0xE4, 0xE6],
        &[0xE0, 0xE6, 0x63],
        &[0xE4, 0xE2, 0x2A],
        &[0xE0, 0xE2, 0x3A],
        &[0xE0, 0xE2, 0x45],
        &[0x45, 0xE2, 0xE0],
        &[0xE2, 0x46],
        &[0x46, 0xE6],
        &[0xE6, 0x46],
    ];
    for c in combos {
        let mut g = Rig::new();
        g.grant(1);
        let mut downs = 0;
        for &k in c {
            downs += injected(&g.f(1, key(k, true))).len();
        }
        assert_eq!(
            downs,
            c.len() - 1,
            "{c:02x?}: the key that completes it is not applied"
        );
        // Its up is ignored.
        assert!(injected(&g.f(1, key(*c.last().unwrap(), false))).is_empty());
    }
    // Allowed: Ctrl+Alt+T, Ctrl+Delete, Super.
    let mut g = Rig::new();
    g.grant(1);
    for &k in &[0xE0u8, 0xE2, 0x17] {
        assert_eq!(injected(&g.f(1, key(k, true))).len(), 1);
    }
    let mut g = Rig::new();
    g.grant(1);
    for &k in &[0xE0u8, 0x4C, 0xE3] {
        assert_eq!(injected(&g.f(1, key(k, true))).len(), 1);
    }
    // With the option, Super is blocked.
    let mut g = Rig::new();
    g.c.set_block_super(true);
    g.grant(1);
    assert!(injected(&g.f(1, key(0xE3, true))).is_empty());
    assert!(injected(&g.f(1, key(0xE7, true))).is_empty());
}

#[test]
fn requests_that_are_ignored() {
    // Before VIEW_STATE 1 with outcome 4.
    let mut g = Rig::new();
    g.c.add(
        3,
        30,
        &K1,
        Grantable {
            view_open: false,
            ..CAN
        },
        1,
    )
    .unwrap();
    g.rec(3, Some(20));
    assert!(g.f(3, Owned::ControlRequest).is_empty());
    g.c.view_opened(3);
    assert!(!g.f(3, Owned::ControlRequest).is_empty());
    // While pending, and within 2 s of the answer.
    let mut g = Rig::new();
    g.f(1, Owned::ControlRequest);
    assert!(g.f(1, Owned::ControlRequest).is_empty());
    g.live(1100);
    g.c.no_answer(g.now).unwrap();
    let a = g.take();
    assert_eq!(sent(&a, 1), vec![(2, 1)]);
    g.c.reaccept(10, g.now).unwrap();
    g.live(1990);
    assert!(g.f(1, Owned::ControlRequest).is_empty(), "within 2 s");
    g.live(20);
    assert!(!g.f(1, Owned::ControlRequest).is_empty());
    // In state 1 and 6 of the holder.
    let mut g = Rig::new();
    g.grant(1);
    g.live(2100);
    assert!(g.f(1, Owned::ControlRequest).is_empty());
    g.tick(600);
    assert_eq!(g.c.state(1).unwrap().0, 6);
    assert!(g.f(1, Owned::ControlRequest).is_empty());
}

#[test]
fn requests_answered_at_once() {
    let cases: [(&str, u8); 8] = [
        ("guest", 2),
        ("no bit 2", 2),
        ("permission 0", 2),
        ("locked", 2),
        ("conditions", 2),
        ("other pending", 8),
        ("slow", 9),
        ("no pong", 9),
    ];
    for (case, want) in cases {
        let mut g = Rig::new();
        let mut v = 1;
        match case {
            "guest" | "no bit 2" => {
                let can = if case == "guest" {
                    Grantable { guest: true, ..CAN }
                } else {
                    Grantable {
                        control: false,
                        ..CAN
                    }
                };
                g.c.add(3, 30, &K1, can, 1).unwrap();
                g.rec(3, Some(20));
                v = 3;
            }
            "permission 0" => g.c.set_permission(10, 0, g.now).unwrap(),
            "locked" => g.c.set_locked(true, g.now),
            "conditions" => g.c.set_conditions(true, false, g.now),
            "other pending" => {
                g.f(2, Owned::ControlRequest);
            }
            "slow" => g.rec(1, Some(151)),
            _ => {
                g.c.add(3, 30, &K1, CAN, 1).unwrap();
                g.rec(3, None);
                v = 3;
            }
        }
        g.take();
        let a = g.f(v, Owned::ControlRequest);
        assert_eq!(sent(&a, v), vec![(want, 1)], "{case}");
        assert!(!a.iter().any(|x| matches!(x, Action::Show(_))), "{case}");
    }
    // Another viewer holds the grant: 8, without a pause.
    let mut g = Rig::new();
    g.grant(1);
    let a = g.f(2, Owned::ControlRequest);
    assert_eq!(sent(&a, 2), vec![(8, 1)]);
    assert!(!g.c.paused(20, g.now.boot));
}

#[test]
fn the_question_the_code_and_the_window() {
    let mut g = Rig::new();
    g.f(1, Owned::ControlRequest);
    assert_eq!(g.c.shown(), Some(Question::Control(1)));
    let code = request_code(&K1, 0).unwrap();
    // Not within 1 s.
    g.live(990);
    assert_eq!(g.c.yes(code, g.now), Err(Error::State));
    g.live(10);
    // Two wrong codes, then the right one.
    assert_eq!(g.c.yes((code + 1) % 1000, g.now), Ok(false));
    assert_eq!(g.c.yes((code + 2) % 1000, g.now), Ok(false));
    assert_eq!(g.c.yes(code, g.now), Ok(true));
    let a = g.take();
    assert!(a.contains(&Action::Hide(Question::Control(1))));
    assert!(a.contains(&Action::OpenPortal(1)));
    assert!(sent(&a, 1).is_empty(), "nothing sent before the window");
    // The window not accepted in 30 s: 2, the portal closed, the pause.
    let a = g.live(30_000);
    assert_eq!(sent(&a, 1), vec![(2, 1)]);
    assert!(a.contains(&Action::ClosePortal(1)));
    assert!(g.c.paused(10, g.now.boot));
    // Three wrong codes: a no.
    let mut g = Rig::new();
    g.f(1, Owned::ControlRequest);
    g.live(1000);
    for i in 1..=3u16 {
        assert_eq!(
            g.c.yes((request_code(&K1, 0).unwrap() + i) % 1000, g.now),
            Ok(false)
        );
    }
    let a = g.take();
    assert_eq!(sent(&a, 1), vec![(2, 1)]);
    assert!(a.contains(&Action::Hide(Question::Control(1))));
    assert!(
        !a.contains(&Action::ClosePortal(1)),
        "no portal before the yes"
    );
    assert!(g.c.paused(10, g.now.boot));
    // No answer in 30 s: a no.
    let mut g = Rig::new();
    g.f(1, Owned::ControlRequest);
    let a = g.live(30_000);
    assert_eq!(sent(&a, 1), vec![(2, 1)]);
    // The window refused: 2.
    let mut g = Rig::new();
    g.f(1, Owned::ControlRequest);
    g.live(1000);
    g.c.yes(request_code(&K1, 0).unwrap(), g.now).unwrap();
    g.c.portal_refused(1, g.now).unwrap();
    let a = g.take();
    assert_eq!(sent(&a, 1), vec![(2, 1)]);
    assert!(a.contains(&Action::ClosePortal(1)));
    // The code is of the epoch when the request arrives.
    let mut g = Rig::new();
    g.grant(1);
    g.f(1, Owned::ControlRelease);
    g.f(1, Owned::ControlAck(2));
    g.live(2100);
    g.f(1, Owned::ControlRequest);
    g.live(1000);
    assert_eq!(g.c.yes(request_code(&K1, 0).unwrap(), g.now), Ok(false));
    assert_eq!(g.c.yes(request_code(&K1, 2).unwrap(), g.now), Ok(true));
}

#[test]
fn one_question_at_a_time() {
    let mut g = Rig::new();
    g.c.ask(100, OtherKind::Screen, g.now).unwrap();
    assert_eq!(g.c.shown(), Some(Question::Other(100)));
    g.c.ask(101, OtherKind::Pairing, g.now).unwrap();
    g.take();
    let a = g.f(1, Owned::ControlRequest);
    assert!(!a.iter().any(|x| matches!(x, Action::Show(_))));
    // The second viewer gets 8 while the first is pending.
    assert_eq!(sent(&g.f(2, Owned::ControlRequest), 2), vec![(8, 1)]);
    // The screen question answered: the pairing approval appears, then
    // the control question.
    g.c.answered(100, g.now);
    assert_eq!(g.c.shown(), Some(Question::Other(101)));
    // It expires after 30 s, and the control question appears.
    let a = g.live(30_000);
    assert!(a.contains(&Action::Expired(101)));
    assert!(a.contains(&Action::Show(Question::Control(1))));
    // A pairing approval waiting when a grant begins is answered no;
    // no question during a grant.
    g.c.ask(102, OtherKind::Pairing, g.now).unwrap();
    g.c.ask(103, OtherKind::Guest, g.now).unwrap();
    g.live(1000);
    g.c.yes(request_code(&K1, 0).unwrap(), g.now).unwrap();
    g.c.portal_accepted(1, g.now).unwrap();
    let a = g.take();
    assert!(a.contains(&Action::Refused(102)));
    assert!(!a.contains(&Action::Refused(103)));
    assert_eq!(g.c.shown(), None);
    assert_eq!(g.c.ask(104, OtherKind::Screen, g.now), Err(Error::State));
    // When the grant ends the guest question appears.
    let a = g.f(1, Owned::ControlRelease);
    assert!(a.contains(&Action::Show(Question::Other(103))));
}

#[test]
fn the_pauses_of_a_pair() {
    let mut g = Rig::new();
    let mut proposals = 0;
    for n in 1..=6 {
        g.f(1, Owned::ControlRequest);
        g.live(1000);
        g.c.no_answer(g.now).unwrap();
        let a = g.take();
        proposals += a
            .iter()
            .filter(|x| **x == Action::ProposeLowering(10))
            .count();
        assert!(g.c.paused(10, g.now.boot));
        if n < 3 {
            // 60 s.
            g.live(59_990);
            assert!(g.c.paused(10, g.now.boot), "{n}");
            g.live(20);
            assert!(!g.c.paused(10, g.now.boot), "{n}");
        } else if n == 3 {
            // The third in 10 minutes: 10 minutes.
            g.live(300_000);
            assert!(g.c.paused(10, g.now.boot));
            // A request now: 2 at once, without a question.
            assert_eq!(sent(&g.f(1, Owned::ControlRequest), 1).last().unwrap().0, 2);
            // The button removes the pause.
            g.c.reaccept(10, g.now).unwrap();
            assert!(!g.c.paused(10, g.now.boot));
            g.live(2100);
        } else {
            g.c.reaccept(10, g.now).unwrap();
            g.live(2100);
        }
    }
    assert_eq!(proposals, 1, "at the sixth no in an hour");
    // A withdrawal counts as a no; a lock does not.
    let mut g = Rig::new();
    g.f(1, Owned::ControlRequest);
    let a = g.f(1, Owned::ControlRelease);
    assert_eq!(sent(&a, 1), vec![(0, 1)]);
    assert!(a.contains(&Action::Hide(Question::Control(1))));
    assert!(g.c.paused(10, g.now.boot));
    let mut g = Rig::new();
    g.f(1, Owned::ControlRequest);
    g.c.set_locked(true, g.now);
    assert_eq!(sent(&g.take(), 1), vec![(5, 1)]);
    assert!(!g.c.paused(10, g.now.boot));
    // The end of the session while pending counts as a no.
    let mut g = Rig::new();
    g.f(1, Owned::ControlRequest);
    g.c.remove(1, g.now);
    assert!(g.c.paused(10, g.now.boot));
}

#[test]
fn release_ends_or_withdraws_or_is_ignored() {
    let mut g = Rig::new();
    assert!(g.f(1, Owned::ControlRelease).is_empty());
    let e = g.grant(1);
    g.f(1, key(0x04, true));
    let a = g.f(1, Owned::ControlRelease);
    assert_eq!(sent(&a, 1), vec![(0, e + 1)]);
    assert!(a.contains(&Action::Ended {
        viewer: 1,
        state: 0
    }));
    assert!(a.contains(&Action::ClosePortal(1)));
    assert_eq!(
        injected(&a),
        vec![Inject::Key {
            code: 30,
            down: false
        }]
    );
    assert!(
        !g.c.paused(10, g.now.boot),
        "the end of a grant is not a no"
    );
    assert!(g.f(1, Owned::ControlRelease).is_empty());
}

#[test]
fn silence_echo_and_resume() {
    // Silence: no record for more than 500 ms (and so an echo older than
    // 500 ms: the echo counts from a PING of a record or before).
    let mut g = Rig::new();
    let e = g.grant(1);
    g.rec(1, Some(0));
    let a = g.tick(500);
    assert!(sent(&a, 1).is_empty());
    let a = g.tick(1);
    assert_eq!(sent(&a, 1), vec![(6, e + 1)]);
    let six_at = g.now.raw;
    // A PONG of a PING sent before the entry into 6: no resume.
    g.now.raw += 5;
    g.rec_with(1, Some(six_at - 1), Some((six_at - 1, 6)));
    assert!(sent(&g.take(), 1).is_empty());
    // A PONG of a PING sent after it, but slow: no resume.
    g.rec_with(1, Some(six_at), Some((six_at, 151)));
    assert!(sent(&g.take(), 1).is_empty());
    // One with a round trip of 150 ms: 1 with a new epoch.
    g.rec_with(1, Some(six_at + 1), Some((six_at + 1, 150)));
    assert_eq!(sent(&g.take(), 1), vec![(1, e + 2)]);
    assert_eq!(g.c.holder(), Some(1));
    // Old echo at a record: 6 before the commands of that record.
    g.f(1, Owned::ControlAck(e + 2));
    g.now.raw += 10;
    g.rec_with(1, Some(g.now.raw - 501), None);
    assert_eq!(sent(&g.take(), 1), vec![(6, e + 3)]);
    let t = g.c.tokens(1).unwrap();
    assert!(g.f(1, cmd(0x01, &[0, 0, 0, 0])).is_empty(), "dropped");
    assert_eq!(g.c.tokens(1), Some(t));
    // 30 s in 6: 9.
    let a = g.tick(29_999);
    assert!(sent(&a, 1).is_empty());
    let a = g.tick(1);
    assert_eq!(sent(&a, 1), vec![(9, e + 4)]);
    assert!(a.contains(&Action::Ended {
        viewer: 1,
        state: 9
    }));
}

#[test]
fn geometry_suspends_only_the_holder() {
    let mut g = Rig::new();
    let e = g.grant(1);
    g.f(2, Owned::ControlRequest);
    g.take();
    g.c.geometry(layout(1280, 720), g.now);
    let a = g.take();
    assert_eq!(sent(&a, 1), vec![(6, e + 1)]);
    assert!(sent(&a, 2).is_empty());
    // Until the video starts, no resume even with a good PONG.
    g.live(100);
    assert_eq!(g.c.state(1).unwrap().0, 6);
    g.c.video_started(g.now);
    let a = g.take();
    assert_eq!(sent(&a, 1), vec![(1, e + 2)]);
    assert!(sent(&a, 2).is_empty());
    g.f(1, Owned::ControlAck(e + 2));
    let a = g.f(1, cmd(0x01, &[0xFF, 0xFF, 0xFF, 0xFF]));
    assert_eq!(
        injected(&a),
        vec![Inject::Pointer(Point {
            stream: 5,
            x: 1279,
            y: 719
        })]
    );
    // A geometry change with nobody in 1 sends nothing.
    let mut g = Rig::new();
    g.c.geometry(layout(800, 600), g.now);
    assert!(g.take().is_empty());
}

#[test]
fn the_ends_of_a_grant() {
    // "Stop and revoke".
    let mut g = Rig::new();
    let e = g.grant(1);
    g.c.switch(g.now);
    let a = g.take();
    assert_eq!(sent(&a, 1), vec![(3, e + 1)]);
    assert!(a.contains(&Action::PermissionLowered(10)));
    g.live(2100);
    assert_eq!(sent(&g.f(1, Owned::ControlRequest), 1).last().unwrap().0, 2);
    // Lock: 5.
    let mut g = Rig::new();
    let e = g.grant(1);
    g.c.set_locked(true, g.now);
    assert_eq!(sent(&g.take(), 1), vec![(5, e + 1)]);
    g.c.set_locked(false, g.now);
    assert!(g.take().is_empty(), "the unlock grants nothing");
    // Permission lowered: 7; raising during a grant is refused.
    let mut g = Rig::new();
    let e = g.grant(1);
    assert_eq!(g.c.set_permission(20, 2, g.now), Err(Error::State));
    assert_eq!(g.c.reaccept(20, g.now), Err(Error::State));
    g.c.set_permission(10, 0, g.now).unwrap();
    assert_eq!(sent(&g.take(), 1), vec![(7, e + 1)]);
    // Conditions gone: 9.
    let mut g = Rig::new();
    let e = g.grant(1);
    g.c.conditions_gone(g.now);
    assert_eq!(sent(&g.take(), 1), vec![(9, e + 1)]);
    // 10 minutes without commands: 4.
    let mut g = Rig::new();
    let e = g.grant(1);
    let a = g.live(599_990);
    assert!(sent(&a, 1).is_empty());
    let a = g.live(10);
    assert_eq!(sent(&a, 1), vec![(4, e + 1)]);
    // 30 minutes from the yes, whatever the commands: 4.
    let mut g = Rig::new();
    let e = g.grant(1);
    for _ in 0..179 {
        g.live(10_000);
        g.f(1, cmd(0x04, &[0, 1, 0, 0]));
    }
    assert_eq!(g.c.state(1), Some((1, e)));
    let a = g.live(10_000);
    assert_eq!(sent(&a, 1), vec![(4, e + 1)]);
    // 30 s in 6 and idle at the same instant: 9 comes first.
    let mut g = Rig::new();
    let e = g.grant(1);
    g.live(570_000);
    g.tick(600);
    assert_eq!(g.c.state(1), Some((6, e + 1)));
    let a = g.tick(30_000);
    assert_eq!(sent(&a, 1), vec![(9, e + 2)]);
    // The session ends: the grant ends without an answer.
    let mut g = Rig::new();
    g.grant(1);
    g.c.remove(1, g.now);
    let a = g.take();
    assert!(a.contains(&Action::Ended {
        viewer: 1,
        state: 0
    }));
    assert!(sent(&a, 1).is_empty());
}

#[test]
fn the_epoch_65535_is_never_sent() {
    let mut g = Rig::new();
    let mut last = 0u16;
    // Each request refused at once (permission 0) spends an epoch; one
    // every 2 s.
    g.c.set_permission(10, 0, g.now).unwrap();
    for round in 0.. {
        assert!(round < 70_000, "the session never closed");
        g.now.raw += 2000;
        g.now.boot += 2000;
        g.rec(1, Some(20));
        let a = g.f(1, Owned::ControlRequest);
        if let Some(r) = closed(&a, 1) {
            assert_eq!(r, 0);
            assert!(sent(&a, 1).is_empty());
            break;
        }
        let s = sent(&a, 1);
        assert_eq!(s.len(), 1);
        last = s[0].1;
    }
    assert_eq!(last, 65534);
}

#[test]
fn mouse_rel_starts_from_the_centre_at_every_step_to_1() {
    let mut g = Rig::new();
    let e = g.grant(1);
    g.f(1, cmd(0x02, &[0x10, 0, 0x10, 0]));
    // A suspension and the resume: from the centre again.
    let a = g.tick(600);
    assert_eq!(sent(&a, 1), vec![(6, e + 1)]);
    g.f(1, Owned::ControlAck(e + 1));
    g.now.raw += 10;
    g.rec_with(1, Some(g.now.raw - 10), Some((g.now.raw - 10, 10)));
    assert_eq!(sent(&g.take(), 1), vec![(1, e + 2)]);
    g.f(1, Owned::ControlAck(e + 2));
    let a = g.f(1, cmd(0x02, &[0, 0, 0, 0]));
    assert_eq!(
        injected(&a),
        vec![Inject::Pointer(Point {
            stream: 5,
            x: 959,
            y: 539
        })]
    );
}

#[test]
fn an_answer_at_once_also_starts_the_2_s() {
    let mut g = Rig::new();
    g.c.set_permission(10, 0, g.now).unwrap();
    assert_eq!(sent(&g.f(1, Owned::ControlRequest), 1), vec![(2, 1)]);
    g.live(1990);
    assert!(g.f(1, Owned::ControlRequest).is_empty());
    assert_eq!(g.c.ignored(1), Some(1));
    g.live(20);
    assert_eq!(sent(&g.f(1, Owned::ControlRequest), 1), vec![(2, 2)]);
}

#[test]
fn condition_10_is_the_echo_too() {
    // A fast PONG long ago, and no PONG since: the echo is old (9).
    let mut g = Rig::new();
    g.now.raw += 600;
    g.now.boot += 600;
    let base = g.now.raw - 620;
    g.rec_with(1, Some(base), None);
    assert_eq!(sent(&g.f(1, Owned::ControlRequest), 1), vec![(9, 1)]);
    // Slow before the question appears: 9 when its turn comes.
    let mut g = Rig::new();
    g.c.ask(100, OtherKind::Screen, g.now).unwrap();
    g.f(1, Owned::ControlRequest);
    g.take();
    g.rec(1, Some(200));
    g.c.answered(100, g.now);
    let a = g.take();
    assert_eq!(sent(&a, 1), vec![(9, 1)]);
    assert!(!a.contains(&Action::Show(Question::Control(1))));
}

#[test]
fn a_yes_or_a_window_when_the_grant_is_no_longer_possible() {
    // The geometry changed while the question was shown: the yes answers 9.
    let mut g = Rig::new();
    g.f(1, Owned::ControlRequest);
    g.live(1000);
    g.c.geometry(layout(1280, 720), g.now);
    assert_eq!(g.c.yes(request_code(&K1, 0).unwrap(), g.now), Ok(true));
    let a = g.take();
    assert_eq!(sent(&a, 1), vec![(9, 1)]);
    assert!(!a.contains(&Action::OpenPortal(1)));
    assert!(!g.c.paused(10, g.now.boot), "not a no");
    // The echo became slow while the window was open: 9 at the accept.
    let mut g = Rig::new();
    g.f(1, Owned::ControlRequest);
    g.live(1000);
    g.c.yes(request_code(&K1, 0).unwrap(), g.now).unwrap();
    g.rec(1, Some(400));
    g.c.portal_accepted(1, g.now).unwrap();
    let a = g.take();
    assert_eq!(sent(&a, 1), vec![(9, 1)]);
    assert!(a.contains(&Action::ClosePortal(1)));
    assert_eq!(g.c.holder(), None);
    // Without a video yet: 2 at once.
    let mut c = ControlTx::new();
    let now = Now {
        raw: 100,
        boot: 100,
    };
    c.set_conditions(true, true, now);
    c.add(1, 10, &K1, CAN, 1).unwrap();
    c.record(
        1,
        &RecordIn {
            at: 100,
            echo_base: Some(90),
            pong: Some((90, 10)),
        },
        now,
    );
    c.frame(1, &Owned::ControlRequest, now);
    assert_eq!(sent(&c.take(), 1), vec![(2, 1)]);
}

#[test]
fn the_counts_of_the_noes() {
    let no = |g: &mut Rig| {
        g.f(1, Owned::ControlRequest);
        g.live(1000);
        g.c.no_answer(g.now).unwrap();
        let a = g.take();
        g.c.reaccept(10, g.now).unwrap();
        g.live(2100);
        a.iter()
            .filter(|x| **x == Action::ProposeLowering(10))
            .count()
    };
    // The button counts the 10 minutes again: after 3 noes and the
    // button, one more no gives 60 s, not 10 minutes.
    let mut g = Rig::new();
    for _ in 0..3 {
        no(&mut g);
    }
    g.f(1, Owned::ControlRequest);
    g.live(1000);
    g.c.no_answer(g.now).unwrap();
    g.live(60_100);
    assert!(!g.c.paused(10, g.now.boot));
    // One proposal at the sixth, none at the seventh.
    let mut g = Rig::new();
    let n: usize = (0..7).map(|_| no(&mut g)).sum();
    assert_eq!(n, 1);
    // Noes older than an hour do not count.
    let mut g = Rig::new();
    let n: usize = (0..5).map(|_| no(&mut g)).sum();
    assert_eq!(n, 0);
    for _ in 0..360 {
        g.live(10_000);
    }
    assert_eq!(no(&mut g), 0);
}

#[test]
fn the_resume_at_the_video_needs_a_fresh_echo() {
    let mut g = Rig::new();
    let e = g.grant(1);
    g.c.geometry(layout(1280, 720), g.now);
    assert_eq!(sent(&g.take(), 1), vec![(6, e + 1)]);
    // No record for 600 ms: the echo is old when the video starts.
    g.tick(600);
    g.c.video_started(g.now);
    assert!(sent(&g.take(), 1).is_empty());
    // The PONG of a PING sent after the entry into 6 resumes.
    g.now.raw += 10;
    g.rec_with(1, Some(g.now.raw - 10), Some((g.now.raw - 10, 10)));
    assert_eq!(sent(&g.take(), 1), vec![(1, e + 2)]);
}

#[test]
fn an_old_echo_between_records_suspends_at_its_instant() {
    let mut g = Rig::new();
    let e = g.grant(1);
    // A record now with a PONG of 20 ms: the echo is 500 ms old 480 ms
    // later, while the silence is only 480 ms.
    g.rec(1, Some(20));
    let a = g.tick(480);
    assert!(sent(&a, 1).is_empty());
    let a = g.tick(1);
    assert_eq!(sent(&a, 1), vec![(6, e + 1)]);
}
