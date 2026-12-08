// Fuzz driver of WFSS-control (part 5 of the specification): two
// viewers, each a real session of R (with its control side, crate::
// control_r) connected to a real session of T, and the control side of T
// (crate::control_t) that the application of T feeds with the records and
// the frames of both sessions. The input chooses the application of R
// (requests, releases, inputs, texts, RELEASE_ALL, VIDEO_WANTED, pauses),
// the person on T (yes with the code R shows, a wrong code, no, the window
// of the portal, lock, "Stop and revoke", permissions with their limits,
// the switch of control without confirmation, the device in use or not,
// other questions), the
// desktop (geometry, its video, conditions), the delays of the two
// connections (in order, as TCP; never so long that the echo of part 3
// closes) and the clock of R (1% slower or faster than T, or the same).
// Both sides are honest, so these properties must hold:
//
//   G-1 no session ends with BYE 4, and T never closes a
//       session with BYE 4;
//   G-2 every input T injects but a release (a key or button
//       up) comes while that viewer holds the grant in state 1;
//   G-3 every grant follows the window of the portal accepted for
//       that viewer, after a yes with the code or, without a question,
//       after its request reached its turn without confirmation (G-8);
//   G-4 T never shows two questions together, and none during a
//       grant;
//   G-5 the code that R shows is the one T asks for: a yes with it is
//       never a wrong code;
//   G-6 T never ignores a request of an honest R;
//   G-7 R accepts every CONTROL_STATE of T (G-1), and
//       the state that R shows is the last one T sent once the records
//       have arrived;
//   G-8 a request goes to the window without a question only when, at
//       its turn, the switch of the device is on, its pair is at 2 and
//       either allows it while in use or the device is not in use
//       (section 28.1);
//   G-9 a request or grant without confirmation exists only while the
//       switch is on and its pair is at 2: a lowering ends it at once;
//   G-10 no grant outlives the limit of its pair in force (section
//       32.1), within one turn of the timers.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The fuzz driver of the grant: two honest pairs of sessions and the
//! control side of T.

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use crate::consts::CONTROL_LIMIT_MS;
use crate::control_r::Input;
use crate::control_t::{self, ControlTx, Grantable, Inject, Now, OtherKind, Policy, Question};
use crate::fuzz::{Choices, Det};
use crate::geometry::{Layout, Monitor};
use crate::keys::SessionKeys;
use crate::session::{Action, Ctx, End, Event, Indices, Limits, Owned, Params, Role, Session};

/// At most this many choices per stream.
const STEPS: usize = 600;

/// The far end of the delays of a connection, below the 3 s of the echo.
const DELAY_MAX: u64 = 400;

struct Idx(u32);

impl Indices for Idx {
    fn fresh(&mut self, previous: u32) -> u32 {
        self.0 = self.0.wrapping_add(1).max(1);
        if self.0 == previous {
            self.0 = self.0.wrapping_add(1).max(1);
        }
        self.0
    }
}

/// What a run reached, for the unit tests and the corpus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "independent flags of a run")]
pub struct GrantReached {
    /// Requests sent by R.
    pub requests: u32,
    /// Questions shown.
    pub questions: u32,
    /// Yes with the right code taken.
    pub yeses: u32,
    /// Windows of the portal accepted.
    pub windows: u32,
    /// Grants.
    pub grants: u32,
    /// Requests that went to the window without a question.
    pub unattended: u32,
    /// Grants ended with 7 by a lowering below 2 or the switch.
    pub lowered: u32,
    /// Inputs injected (releases included).
    pub injected: u32,
    /// Texts injected.
    pub texts: u32,
    /// Suspensions (state 6).
    pub suspensions: u32,
    /// Resumes from 6.
    pub resumes: u32,
    /// The states other than 1 and 6 that ended a grant or answered a
    /// request, one bit each.
    pub ends: u16,
    /// A session ended.
    pub ended: bool,
}

/// One direction of a connection: records in order with their delivery
/// instant.
#[derive(Default)]
struct Wire {
    q: VecDeque<(u64, [u8; 256])>,
    delay: u64,
}

impl Wire {
    fn push(&mut self, now: u64, rec: [u8; 256]) {
        let last = self.q.back().map_or(0, |x| x.0);
        self.q.push_back(((now + self.delay).max(last), rec));
    }
}

/// One side: a session, its random source and indices, its clock.
struct Side {
    s: Session,
    rng: Det,
    idx: Idx,
    /// Local clock = global x num / 100.
    num: u64,
    wake: u64,
    end: Option<End>,
}

impl Side {
    fn local(&self, t: u64) -> u64 {
        t * self.num / 100
    }

    fn global(&self, local: u64) -> u64 {
        if local == u64::MAX {
            return u64::MAX;
        }
        (local * 100).div_ceil(self.num)
    }
}

/// A viewer: its sessions of R and T and their wires.
struct View {
    id: u64,
    r: Side,
    t: Side,
    r2t: Wire,
    t2r: Wire,
    /// The last `CONTROL_STATE` T queued for it.
    t_last: Option<(u8, u16)>,
    /// The window of the portal accepted by the driver, until the grant.
    accepted: bool,
    /// A yes with the right code was taken, until the grant.
    yessed: bool,
    /// The request went to the window without a question, until the grant.
    auto: bool,
    /// The pair of the viewer.
    pair: u64,
    /// The boot instant of the start of its grant.
    granted_at: Option<u64>,
}

impl View {
    fn new(id: u64, r: Side, t: Side, pair: u64) -> Self {
        Self {
            id,
            r,
            t,
            r2t: Wire::default(),
            t2r: Wire::default(),
            t_last: None,
            accepted: false,
            yessed: false,
            auto: false,
            pair,
            granted_at: None,
        }
    }
}

struct Run<'a> {
    ch: Choices<'a>,
    now: u64,
    boot_off: u64,
    views: Vec<View>,
    ctl: ControlTx,
    shown: Option<Question>,
    reached: GrantReached,
    other: u64,
    geometry: u32,
    /// The model of what T was told: the switch, the device in use, the
    /// policy of each pair.
    switch: bool,
    in_use: bool,
    policies: Vec<(u64, Policy)>,
    /// The instant of the last `CONTROL_STATE` T queued.
    last_state: u64,
}

fn layout(n: u32) -> Option<Layout> {
    let w = 800 + 160 * (n % 5);
    let m = [
        Monitor {
            stream: 1,
            x: 0,
            y: 0,
            w,
            h: 600,
        },
        Monitor {
            stream: 2,
            x: i32::try_from(w).ok()?,
            y: i32::try_from(n % 3).ok()? * 100,
            w: 1024,
            h: 768,
        },
    ];
    let k = if n.is_multiple_of(2) { 1 } else { 2 };
    Layout::new(m.get(..k)?).ok()
}

impl<'a> Run<'a> {
    fn new(data: &'a [u8]) -> Option<Self> {
        let mut ch = Choices { data, at: 0 };
        let num = [99u64, 100, 101].get(ch.below(3)).copied().unwrap_or(100);
        let same_pair = ch.byte().is_multiple_of(2);
        let mut ctl = ControlTx::new();
        let now0 = Now { raw: 0, boot: 0 };
        ctl.set_conditions(true, true, now0);
        ctl.geometry(layout(0)?, now0);
        ctl.video_started(now0);
        let mut views = Vec::new();
        for id in 1..=2u64 {
            let keys = SessionKeys::derive(&[u8::try_from(id).ok()?; 32]).ok()?;
            let p = |role: Role| Params {
                role,
                control: true,
                waiting: false,
                guest: false,
                video: true,
                audio: false,
                codec: 1,
                own_index: if role == Role::R { 11 } else { 22 },
                peer_index: if role == Role::R { 22 } else { 11 },
                limits: Limits {
                    max_width: 1920,
                    max_height: 1080,
                    max_fps: 60,
                    max_datagram: 1200,
                    h265: false,
                },
            };
            let mk = |role: Role, label: &[u8], num: u64| -> Option<Side> {
                let mut rng = Det::new(label).ok()?;
                let mut idx = Idx(if role == Role::R { 100 } else { 500 });
                let mut cx = Ctx {
                    rng: &mut rng,
                    indices: &mut idx,
                    raw: 0,
                    writable: true,
                };
                let s = Session::new(p(role), &keys, &mut cx).ok()?;
                Some(Side {
                    s,
                    rng,
                    idx,
                    num,
                    wake: 0,
                    end: None,
                })
            };
            let r = mk(
                Role::R,
                if id == 1 { b"grant r1" } else { b"grant r2" },
                num,
            )?;
            let t = mk(
                Role::T,
                if id == 1 { b"grant t1" } else { b"grant t2" },
                100,
            )?;
            let pair = if same_pair { 10 } else { 10 * id };
            let can = Grantable {
                control: true,
                guest: false,
                view_open: true,
            };
            ctl.add(id, pair, keys.code(), can, Policy::ASK).ok()?;
            views.push(View::new(id, r, t, pair));
        }
        Some(Self {
            ch,
            now: 0,
            boot_off: 1_000_000,
            views,
            ctl,
            shown: None,
            reached: GrantReached::default(),
            other: 1000,
            geometry: 0,
            switch: false,
            in_use: true,
            // A pair without a viewer is unknown to T, so never.
            last_state: 0,
            policies: alloc::vec![
                (10, Policy::ASK),
                (
                    20,
                    if same_pair {
                        Policy::NEVER
                    } else {
                        Policy::ASK
                    }
                )
            ],
        })
    }

    /// A yes of the person: the viewer whose question it answers is marked
    /// for G-3 and G-8 when it is taken.
    fn yes(&mut self, code: u16, n: Now) -> Result<bool, crate::Error> {
        let asked = match self.shown {
            Some(Question::Control(v)) => Some(v),
            _ => None,
        };
        let r = self.ctl.yes(code, n);
        if r == Ok(true)
            && let Some(v) = asked
            && let Some(w) = self.views.iter_mut().find(|w| w.id == v)
        {
            w.yessed = true;
        }
        r
    }

    fn policy(&self, pair: u64) -> Policy {
        self.policies
            .iter()
            .find(|p| p.0 == pair)
            .map_or(Policy::NEVER, |p| p.1)
    }

    /// G-9 and G-10, after every call of the control side of T.
    fn check_model(&self) {
        let n = self.tnow();
        for v in &self.views {
            let pol = self.policy(v.pair);
            if self.ctl.unattended(v.id) {
                assert!(
                    self.switch && pol.level == 2,
                    "G-9: without confirmation while the switch is off or the pair below 2"
                );
            }
            if self.ctl.holder() == Some(v.id)
                && let (Some(at), Some(limit)) = (v.granted_at, pol.limit_ms)
            {
                assert!(
                    n.boot.saturating_sub(at) < limit + 20,
                    "G-10: a grant outlived the limit of its pair"
                );
            }
        }
    }

    fn tnow(&self) -> Now {
        Now {
            raw: self.now,
            boot: self.now + self.boot_off,
        }
    }

    /// Call a side of viewer `k` with an event (or poll), and route what
    /// it does.
    fn call(&mut self, k: usize, t_side: bool, ev: Option<&Event<'_>>) {
        let now = self.now;
        let Some(v) = self.views.get_mut(k) else {
            return;
        };
        let side = if t_side { &mut v.t } else { &mut v.r };
        if side.end.is_some() {
            return;
        }
        let local = side.local(now);
        let mut cx = Ctx {
            rng: &mut side.rng,
            indices: &mut side.idx,
            raw: local,
            writable: true,
        };
        let acts = match ev {
            Some(e) => side.s.handle(&mut cx, e),
            None => side.s.poll(&mut cx),
        };
        side.wake = u64::MAX;
        let id = v.id;
        for a in acts {
            match a {
                Action::Send(rec) => {
                    let Some(v) = self.views.get_mut(k) else {
                        return;
                    };
                    if t_side {
                        v.t2r.push(now, *rec);
                    } else {
                        v.r2t.push(now, *rec);
                    }
                }
                Action::Wake { at } => {
                    if let Some(v) = self.views.get_mut(k) {
                        let side = if t_side { &mut v.t } else { &mut v.r };
                        side.wake = side.global(at);
                    }
                }
                Action::Ended(e) => {
                    assert!(
                        !matches!(e, End::ByeSent(4) | End::ByeReceived(4)),
                        "G-1: a session of an honest pair ended with BYE 4: {e:?}"
                    );
                    self.reached.ended = true;
                    if let Some(v) = self.views.get_mut(k) {
                        if t_side {
                            v.t.end = Some(e);
                        } else {
                            v.r.end = Some(e);
                        }
                    }
                    if t_side {
                        let n = self.tnow();
                        self.ctl.remove(id, n);
                        self.route_ctl();
                    }
                }
                Action::RecordIn(r) if t_side => {
                    let n = self.tnow();
                    self.ctl.record(id, &r, n);
                    self.route_ctl();
                }
                Action::Frame(f) if t_side => {
                    let n = self.tnow();
                    self.ctl.frame(id, &f, n);
                    self.route_ctl();
                }
                _ => {}
            }
        }
    }

    /// The actions of a grant: G-3, G-8, the instants of G-10, and the
    /// model after "Stop and revoke".
    fn on_grant_action(&mut self, a: &control_t::Action) {
        match *a {
            control_t::Action::Granted(v) => {
                let k = self.views.iter().position(|x| x.id == v);
                let ok = k
                    .and_then(|k| self.views.get(k))
                    .is_some_and(|x| x.accepted && (x.yessed || x.auto));
                assert!(
                    ok,
                    "G-3: a grant without the window accepted after a yes or without confirmation"
                );
                let boot = self.tnow().boot;
                if let Some(x) = k.and_then(|k| self.views.get_mut(k)) {
                    x.accepted = false;
                    x.yessed = false;
                    x.auto = false;
                    x.granted_at = Some(boot);
                }
                self.reached.grants = self.reached.grants.saturating_add(1);
            }
            control_t::Action::OpenPortal(v) => {
                let Some(k) = self.views.iter().position(|x| x.id == v) else {
                    return;
                };
                let yessed = self.views.get(k).is_some_and(|x| x.yessed);
                if !yessed {
                    // G-8: the window without a question.
                    let pair = self.views.get(k).map_or(0, |x| x.pair);
                    let pol = self.policy(pair);
                    assert!(
                        self.switch && pol.level == 2 && (pol.while_used || !self.in_use),
                        "G-8: the window without a question or a yes"
                    );
                    assert!(
                        self.ctl.unattended(v),
                        "G-8: not marked without confirmation"
                    );
                    if let Some(x) = self.views.get_mut(k) {
                        x.auto = true;
                    }
                    self.reached.unattended = self.reached.unattended.saturating_add(1);
                }
            }
            control_t::Action::Ended { viewer, state } => {
                if state == 7 {
                    self.reached.lowered = self.reached.lowered.saturating_add(1);
                }
                if let Some(x) = self.views.iter_mut().find(|x| x.id == viewer) {
                    x.granted_at = None;
                }
            }
            control_t::Action::ClosePortal(v) => {
                // A window closed before its grant takes nothing with it.
                if let Some(x) = self.views.iter_mut().find(|x| x.id == v)
                    && self.ctl.holder() != Some(v)
                {
                    x.auto = false;
                    x.yessed = false;
                }
            }
            control_t::Action::PermissionLowered(pair) => {
                // "Stop and revoke": the pair goes to never.
                if let Some(p) = self.policies.iter_mut().find(|p| p.0 == pair) {
                    p.1 = Policy::NEVER;
                }
            }
            _ => {}
        }
    }

    /// The actions of the control side of T.
    fn route_ctl(&mut self) {
        for a in self.ctl.take() {
            match a {
                control_t::Action::Send { viewer, frame } => {
                    let Some(k) = self.views.iter().position(|v| v.id == viewer) else {
                        continue;
                    };
                    if let Owned::ControlState { state, epoch } = frame {
                        self.last_state = self.now;
                        if state == 6 {
                            self.reached.suspensions = self.reached.suspensions.saturating_add(1);
                        } else if state == 1
                            && self.views.get(k).and_then(|v| v.t_last).map(|s| s.0) == Some(6)
                        {
                            self.reached.resumes = self.reached.resumes.saturating_add(1);
                        } else if state != 1 {
                            self.reached.ends |= 1 << state;
                        }
                        if let Some(v) = self.views.get_mut(k) {
                            v.t_last = Some((state, epoch));
                        }
                    }
                    // Only a session that is closing refuses it.
                    if let Some(v) = self.views.get_mut(k)
                        && v.t.end.is_none()
                    {
                        let _ = v.t.s.queue(frame);
                    }
                }
                control_t::Action::Close { viewer, reason } => {
                    assert_ne!(reason, 4, "G-1: T closed viewer {viewer} with BYE 4");
                    if let Some(k) = self.views.iter().position(|v| v.id == viewer) {
                        self.call(k, true, Some(&Event::Close(reason)));
                    }
                }
                control_t::Action::Show(q) => {
                    assert!(self.shown.is_none(), "G-4: two questions shown");
                    assert!(
                        self.ctl.holder().is_none(),
                        "G-4: a question during a grant"
                    );
                    self.shown = Some(q);
                    self.reached.questions = self.reached.questions.saturating_add(1);
                }
                control_t::Action::Hide(q) => {
                    if self.shown == Some(q) {
                        self.shown = None;
                    }
                }
                control_t::Action::Expired(o) | control_t::Action::Refused(o) => {
                    if self.shown == Some(Question::Other(o)) {
                        self.shown = None;
                    }
                }
                a @ (control_t::Action::Granted(_)
                | control_t::Action::OpenPortal(_)
                | control_t::Action::Ended { .. }
                | control_t::Action::ClosePortal(_)
                | control_t::Action::PermissionLowered(_)) => self.on_grant_action(&a),
                control_t::Action::Inject { viewer, input } => {
                    let up = matches!(
                        input,
                        Inject::Key { down: false, .. } | Inject::Button { down: false, .. }
                    );
                    if !up {
                        assert_eq!(
                            self.ctl.state(viewer).map(|s| s.0),
                            Some(1),
                            "G-2: an input outside state 1"
                        );
                        assert_eq!(self.ctl.holder(), Some(viewer), "G-2: not the holder");
                    }
                    if matches!(input, Inject::Text(_)) {
                        self.reached.texts = self.reached.texts.saturating_add(1);
                    }
                    self.reached.injected = self.reached.injected.saturating_add(1);
                }
                control_t::Action::VideoWanted { .. } | control_t::Action::ProposeLowering(_) => {}
            }
        }
        // A grant shows nothing: a question that was shown is gone.
        if self.ctl.holder().is_some() {
            self.shown = None;
        }
        self.check_model();
        for v in &self.views {
            assert_eq!(
                self.ctl.ignored(v.id).unwrap_or(0),
                0,
                "G-6: a request of an honest R ignored"
            );
        }
    }

    /// Advance to `until`, delivering the records and polling at the wakes.
    fn advance(&mut self, until: u64) {
        while self.now < until {
            let mut next = until;
            for v in &self.views {
                for w in [v.r.wake, v.t.wake] {
                    next = next.min(w.max(self.now + 1));
                }
                for q in [&v.r2t.q, &v.t2r.q] {
                    if let Some(&(at, _)) = q.front() {
                        next = next.min(at.max(self.now + 1));
                    }
                }
            }
            // The control side of T looks at every ms of a grant.
            next = next.min(self.now + 10);
            self.now = next;
            for k in 0..self.views.len() {
                self.deliver(k);
                let (rw, tw) = self
                    .views
                    .get(k)
                    .map_or((u64::MAX, u64::MAX), |v| (v.r.wake, v.t.wake));
                if rw <= self.now {
                    self.call(k, false, None);
                }
                if tw <= self.now {
                    self.call(k, true, None);
                }
            }
            let n = self.tnow();
            self.ctl.poll(n);
            self.route_ctl();
        }
    }

    fn deliver(&mut self, k: usize) {
        loop {
            let now = self.now;
            let Some(v) = self.views.get_mut(k) else {
                return;
            };
            let to_t = v.r2t.q.front().is_some_and(|&(at, _)| at <= now);
            let to_r = v.t2r.q.front().is_some_and(|&(at, _)| at <= now);
            if to_t {
                if let Some((_, rec)) = v.r2t.q.pop_front() {
                    self.call(k, true, Some(&Event::Bytes(&rec)));
                }
            } else if to_r {
                if let Some((_, rec)) = v.t2r.q.pop_front() {
                    self.call(k, false, Some(&Event::Bytes(&rec)));
                }
            } else {
                return;
            }
        }
    }

    fn r_local(&self, k: usize) -> u64 {
        self.views.get(k).map_or(0, |v| v.r.local(self.now))
    }

    /// The application of R of viewer `k`.
    fn r_app(&mut self, view: usize) {
        let pick = self.ch.below(14);
        let first = self.ch.byte();
        let second = self.ch.byte();
        let now = self.r_local(view);
        let Some(side) = self.views.get_mut(view) else {
            return;
        };
        if side.r.end.is_some() {
            return;
        }
        let Some(ctl_r) = side.r.s.control() else {
            return;
        };
        let _ = match pick {
            0 | 1 => {
                let r = ctl_r.request(now);
                if r.is_ok() {
                    self.reached.requests = self.reached.requests.saturating_add(1);
                }
                r
            }
            2 => {
                if first.is_multiple_of(4) {
                    ctl_r.release()
                } else {
                    Ok(())
                }
            }
            3 => ctl_r.input(Input::MouseAbs {
                x: u16::from(first) << 8,
                y: u16::from(second) << 8,
            }),
            4 => ctl_r.input(Input::MouseRel {
                dx: i16::from(first) - 128,
                dy: i16::from(second) - 128,
            }),
            5 => ctl_r.input(Input::Button {
                button: first % 5 + 1,
                down: second.is_multiple_of(2),
            }),
            6 => ctl_r.input(Input::Scroll {
                v: i16::from(first) - 128,
                h: 0,
            }),
            7 => {
                // Keys, modifiers and the keys of the blocked combinations.
                let codes = [
                    0x04u16, 0x2A, 0x3A, 0x46, 0x4C, 0x63, 0xE0, 0xE2, 0xE3, 0xE6,
                ];
                let code = codes
                    .get(usize::from(first) % codes.len())
                    .copied()
                    .unwrap_or(4);
                ctl_r.input(Input::Key {
                    code,
                    down: second.is_multiple_of(2),
                })
            }
            8 => {
                let len = usize::from(first) * 20;
                let mut chars = alloc::string::String::new();
                for i in 0..len {
                    let all = ['a', '\u{e9}', '\u{202e}', '\u{378}', '\u{1f600}'];
                    chars.push(
                        all.get((i + usize::from(second)) % 5)
                            .copied()
                            .unwrap_or('a'),
                    );
                }
                ctl_r.text(&chars)
            }
            9 => ctl_r.release_all(),
            10 => ctl_r.video_wanted(!first.is_multiple_of(8)),
            11 => ctl_r.set_paused(first.is_multiple_of(8)),
            _ => ctl_r.input(Input::MouseAbs {
                x: u16::from(first),
                y: 9,
            }),
        };
    }

    /// The person on T and the policies: a permission of a pair with its
    /// limit (short ones too, so that G-10 is reached), the switch of the
    /// device, the device in use.
    fn t_policy(&mut self, pick: usize, x: u8, n: Now) {
        match pick {
            14 | 18 => {
                // A policy: the level, the limit (short ones too, so that
                // G-10 is reached) and the use while in use.
                let pair = if x.is_multiple_of(2) { 10 } else { 20 };
                let y = self.ch.byte();
                let level = y % 3;
                let limit_ms = match (y >> 2) % 6 {
                    0 => Some(CONTROL_LIMIT_MS[0]),
                    1 => Some(3000),
                    2 => Some(400),
                    3 => Some(CONTROL_LIMIT_MS[3]),
                    _ => None,
                };
                let pol = match level {
                    0 => Policy::NEVER,
                    1 => Policy {
                        level,
                        limit_ms,
                        while_used: false,
                    },
                    _ => Policy {
                        level,
                        limit_ms,
                        while_used: y & 0x80 != 0,
                    },
                };
                if self.ctl.set_permission(pair, pol, n).is_ok() {
                    if let Some(p) = self.policies.iter_mut().find(|p| p.0 == pair) {
                        p.1 = pol;
                    }
                } else {
                    assert!(
                        self.ctl.holder().is_some() && pol.raises(&self.policy(pair)),
                        "a policy refused outside a grant, or a lowering refused"
                    );
                }
            }
            19 => {
                let on = !x.is_multiple_of(4);
                if self.ctl.set_unattended(on, n).is_ok() {
                    self.switch = on;
                } else {
                    assert!(
                        on && !self.switch && self.ctl.holder().is_some(),
                        "the switch refused outside a grant, or turned off refused"
                    );
                }
            }
            20 => {
                self.in_use = x.is_multiple_of(2);
                self.ctl.set_in_use(self.in_use);
            }
            _ => {}
        }
    }

    /// The person and the desktop of T: mostly the answers, rarely what
    /// ends a grant.
    fn t_person(&mut self) {
        let pick = self.ch.below(21);
        let x = self.ch.byte();
        let n = self.tnow();
        match pick {
            0..=5 => {
                // Yes with the code R shows (G-5), when a control question
                // is shown, after the person read it for a while (1 s at
                // least, else refused).
                if let Some(Question::Control(_)) = self.shown {
                    self.advance(self.now + 900 + u64::from(x) * 4);
                }
                let n = self.tnow();
                if let Some(Question::Control(v)) = self.shown {
                    let code = self
                        .views
                        .iter()
                        .find(|w| w.id == v)
                        .and_then(|w| w.r.s.control_ref())
                        .and_then(crate::control_r::ControlRx::code);
                    if let Some(code) = code {
                        let r = self.yes(code, n);
                        assert_ne!(r, Ok(false), "G-5: the code of R was wrong");
                        if r == Ok(true) {
                            self.reached.yeses = self.reached.yeses.saturating_add(1);
                        }
                    }
                }
            }
            6 => {
                let _ = self.yes(u16::from(x) * 4, n);
            }
            7 => {
                let _ = self.ctl.no_answer(n);
            }
            8..=11 => {
                // The window of the portal: mostly accepted.
                let accept = pick != 11;
                for k in 0..self.views.len() {
                    let id = self.views.get(k).map_or(0, |v| v.id);
                    if let Some(v) = self.views.get_mut(k) {
                        v.accepted = accept;
                    }
                    let r = if accept {
                        self.ctl.portal_accepted(id, n)
                    } else {
                        self.ctl.portal_refused(id, n)
                    };
                    if r.is_err() {
                        if let Some(v) = self.views.get_mut(k) {
                            v.accepted = false;
                        }
                    } else if accept {
                        self.reached.windows = self.reached.windows.saturating_add(1);
                    }
                }
            }
            12 => self.ctl.set_locked(x.is_multiple_of(8), n),
            13 => {
                if x.is_multiple_of(4) {
                    self.ctl.switch(n);
                }
            }
            14 | 18..=20 => self.t_policy(pick, x, n),
            15 => {
                if x.is_multiple_of(6) {
                    self.geometry = self.geometry.wrapping_add(1);
                    if let Some(l) = layout(self.geometry) {
                        self.ctl.geometry(l, n);
                    }
                } else {
                    self.ctl.video_started(n);
                }
            }
            16 => {
                if x.is_multiple_of(8) {
                    self.ctl.conditions_gone(n);
                } else {
                    self.ctl.set_conditions(x % 16 != 1, true, n);
                }
            }
            _ => {
                if x.is_multiple_of(4) {
                    self.other += 1;
                    let kinds = [OtherKind::Screen, OtherKind::Guest, OtherKind::Pairing];
                    let kind = kinds
                        .get(usize::from(x / 4) % 3)
                        .copied()
                        .unwrap_or(OtherKind::Screen);
                    let _ = self.ctl.ask(self.other, kind, n);
                } else if let Some(Question::Other(o)) = self.shown {
                    self.ctl.answered(o, n);
                    self.shown = None;
                }
            }
        }
        self.route_ctl();
    }

    fn step(&mut self) {
        match self.ch.below(12) {
            0..=3 => {
                let k = self.ch.below(2);
                self.r_app(k);
            }
            4 | 5 => self.t_person(),
            6 => {
                // The delays of a connection, mostly short; a long one
                // suspends a grant (the echo), a short one resumes it.
                let k = self.ch.below(2);
                let d = [0u64, 0, 5, 20, 60, 120, 250, DELAY_MAX]
                    .get(self.ch.below(8))
                    .copied()
                    .unwrap_or(0);
                let both = self.ch.byte().is_multiple_of(2);
                if let Some(v) = self.views.get_mut(k) {
                    v.t2r.delay = d;
                    if both {
                        v.r2t.delay = d;
                    }
                }
            }
            7 => {
                let ms = 200 + self.ch.below64(1800);
                self.advance(self.now + ms);
            }
            _ => {
                let ms = 1 + self.ch.below64(60);
                self.advance(self.now + ms);
            }
        }
    }

    /// G-7: with nothing in flight towards R, the state R shows is the last
    /// one T sent.
    fn settled(&mut self) {
        for v in &mut self.views {
            v.r2t.delay = 0;
            v.t2r.delay = 0;
        }
        // Until no state of T is younger than the time to arrive: a limit of
        // a pair (G-10) can end a grant while the wires settle.
        let quiet = 2 * DELAY_MAX + 300;
        self.advance(self.now + quiet);
        for _ in 0..20 {
            if self.now.saturating_sub(self.last_state) >= quiet {
                break;
            }
            self.advance(self.now + quiet);
        }
        for v in &self.views {
            if v.r.end.is_some() || v.t.end.is_some() {
                continue;
            }
            let seen = v.r.s.control_ref().map(|c| (c.state(), c.epoch()));
            if let Some(last) = v.t_last {
                assert_eq!(seen, Some(last), "G-7: R does not show the last state of T");
            }
        }
    }
}

/// Run the stream and return what it reached.
///
/// # Panics
///
/// When a property fails: that is the finding of the fuzzer.
#[must_use]
pub fn run(data: &[u8]) -> GrantReached {
    let Some(mut r) = Run::new(data) else {
        return GrantReached::default();
    };
    // Both sessions running, with their first records and PINGs.
    r.advance(300);
    let mut steps = 0;
    while r.ch.left() && steps < STEPS {
        r.step();
        steps += 1;
    }
    r.settled();
    r.reached
}

/// The fuzz target.
///
/// # Panics
///
/// When a property fails: that is the finding of the fuzzer.
pub fn grant(data: &[u8]) {
    let _ = run(data);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "test code")]
mod tests {
    use alloc::vec::Vec;

    use super::{GrantReached, run};
    use wfas3_sys::tp;

    pub(super) fn stream(i: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut j = 0u32;
        let mut d = [0u8; 32];
        while out.len() < 1500 {
            let mut m = [0u8; 13];
            m[..5].copy_from_slice(b"grant");
            m[5..9].copy_from_slice(&i.to_be_bytes());
            m[9..].copy_from_slice(&j.to_be_bytes());
            tp::sha256(&m, &mut d).unwrap();
            out.extend_from_slice(&d);
            j += 1;
        }
        out
    }

    use super::{Run, layout};
    use crate::control_r::Input;
    use crate::control_t::Question;

    /// Two viewers of two pairs, the clocks equal, no further choices.
    fn quiet() -> Run<'static> {
        let mut r = Run::new(&[1, 1]).unwrap();
        r.advance(300);
        r
    }

    fn request(r: &mut Run<'_>, k: usize) -> Result<(), crate::Error> {
        let now = r.r_local(k);
        r.views[k].r.s.control().unwrap().request(now)
    }

    /// Viewer `k` asks, the person says yes with the code and accepts the
    /// window, R gets the 1.
    fn grant(r: &mut Run<'_>, k: usize) {
        let id = r.views[k].id;
        request(r, k).unwrap();
        r.advance(r.now + 100);
        assert_eq!(r.shown, Some(Question::Control(id)));
        r.advance(r.now + 1000);
        let code = r.views[k].r.s.control_ref().unwrap().code().unwrap();
        let n = r.tnow();
        assert_eq!(r.yes(code, n), Ok(true));
        r.route_ctl();
        r.views[k].accepted = true;
        r.ctl.portal_accepted(id, n).unwrap();
        r.route_ctl();
        r.advance(r.now + 100);
        assert!(r.views[k].r.s.control_ref().unwrap().controlling());
    }

    fn state_t(r: &Run<'_>, k: usize) -> u8 {
        r.ctl.state(r.views[k].id).unwrap().0
    }

    /// With the permission "always", after a grant, the lock and the
    /// unlock, a new request has its question again.
    #[test]
    fn a_request_after_the_lock_asks_again() {
        let mut r = quiet();
        grant(&mut r, 0);
        let n = r.tnow();
        r.ctl.set_locked(true, n);
        r.route_ctl();
        r.advance(r.now + 100);
        assert_eq!(state_t(&r, 0), 5);
        let n = r.tnow();
        r.ctl.set_locked(false, n);
        r.route_ctl();
        r.advance(r.now + 2200);
        request(&mut r, 0).unwrap();
        r.advance(r.now + 100);
        assert_eq!(r.shown, Some(Question::Control(1)));
        assert_ne!(state_t(&r, 0), 1);
        r.settled();
    }

    /// A `MOUSE_ABS` computed on the old geometry is
    /// never applied: the change suspends, the command in flight is
    /// dropped, and the grant resumes with the video of the new geometry.
    #[test]
    fn a_command_of_the_old_geometry_is_dropped() {
        let mut r = quiet();
        grant(&mut r, 0);
        r.views[0].r2t.delay = 50;
        r.views[0]
            .r
            .s
            .control()
            .unwrap()
            .input(Input::MouseAbs { x: 100, y: 100 })
            .unwrap();
        r.advance(r.now + 15);
        let n = r.tnow();
        r.ctl.geometry(layout(1).unwrap(), n);
        r.route_ctl();
        assert_eq!(state_t(&r, 0), 6);
        let before = r.reached.injected;
        r.advance(r.now + 200);
        assert_eq!(r.reached.injected, before, "nothing applied in 6");
        let n = r.tnow();
        r.ctl.video_started(n);
        r.route_ctl();
        assert_eq!(state_t(&r, 0), 1);
        r.advance(r.now + 200);
        assert!(r.views[0].r.s.control_ref().unwrap().controlling());
        r.views[0]
            .r
            .s
            .control()
            .unwrap()
            .input(Input::MouseAbs { x: 100, y: 100 })
            .unwrap();
        r.advance(r.now + 200);
        assert_eq!(r.reached.injected, before + 1);
        r.settled();
    }

    /// Request, no, ACK, then `RELEASE_ALL` when R
    /// loses the focus: no BYE 4.
    #[test]
    fn release_all_after_a_no() {
        let mut r = quiet();
        request(&mut r, 0).unwrap();
        r.advance(r.now + 100);
        let n = r.tnow();
        r.ctl.no_answer(n).unwrap();
        r.route_ctl();
        r.advance(r.now + 200);
        assert_eq!(r.views[0].r.s.control_ref().unwrap().state(), 2);
        r.views[0].r.s.control().unwrap().release_all().unwrap();
        r.advance(r.now + 200);
        assert!(r.views[0].r.end.is_none() && r.views[0].t.end.is_none());
        r.settled();
    }

    /// A change of geometry suspends only the viewer
    /// that controls, and the video of the new geometry resumes only it.
    #[test]
    fn geometry_touches_only_the_holder() {
        let mut r = quiet();
        grant(&mut r, 0);
        r.advance(r.now + 2200);
        request(&mut r, 1).unwrap();
        r.advance(r.now + 200);
        assert_eq!(r.views[1].t_last.unwrap().0, 8);
        let last2 = r.views[1].t_last;
        let n = r.tnow();
        r.ctl.geometry(layout(1).unwrap(), n);
        r.route_ctl();
        r.advance(r.now + 100);
        let n = r.tnow();
        r.ctl.video_started(n);
        r.route_ctl();
        r.advance(r.now + 200);
        assert_eq!(state_t(&r, 0), 1);
        assert_eq!(r.views[1].t_last, last2, "nothing for the second viewer");
        assert_eq!(r.views[1].r.s.control_ref().unwrap().state(), 8);
        r.settled();
    }

    /// R cannot ask while its `CONTROL_RELEASE` waits
    /// for its answer, so the code of its next request is that of the
    /// epoch of T.
    #[test]
    fn no_request_while_a_release_waits() {
        let mut r = quiet();
        grant(&mut r, 0);
        r.advance(r.now + 2200);
        r.views[0].r.s.control().unwrap().release().unwrap();
        assert_eq!(request(&mut r, 0), Err(crate::Error::State));
        r.advance(r.now + 10);
        assert_eq!(request(&mut r, 0), Err(crate::Error::State));
        r.advance(r.now + 300);
        assert_eq!(r.views[0].r.s.control_ref().unwrap().state(), 0);
        r.advance(r.now + 2200);
        grant(&mut r, 0);
        r.settled();
    }

    /// A grant with commands, a text and the end, through the real sessions.
    #[test]
    fn commands_through_both_sessions() {
        let mut r = quiet();
        grant(&mut r, 0);
        let c = r.views[0].r.s.control().unwrap();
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
        c.text("ciao \u{202e}mondo").unwrap();
        r.advance(r.now + 200);
        assert_eq!(r.reached.injected, 3);
        assert_eq!(r.reached.texts, 1);
        r.views[0].r.s.control().unwrap().release().unwrap();
        r.advance(r.now + 300);
        assert_eq!(state_t(&r, 0), 0);
        assert_eq!(r.views[0].r.s.control_ref().unwrap().state(), 0);
        r.settled();
    }

    #[test]
    fn honest_pairs_hold_the_invariants_of_the_grant() {
        let mut all = GrantReached::default();
        for i in 0..40 {
            let r = run(&stream(i));
            all.requests += r.requests;
            all.questions += r.questions;
            all.yeses += r.yeses;
            all.windows += r.windows;
            all.grants += r.grants;
            all.injected += r.injected;
            all.texts += r.texts;
            all.suspensions += r.suspensions;
            all.resumes += r.resumes;
            all.ends |= r.ends;
            all.unattended += r.unattended;
            all.lowered += r.lowered;
        }
        assert!(all.requests > 40, "{all:?}");
        assert!(all.questions > 10, "{all:?}");
        assert!(all.grants > 3, "{all:?}");
        assert!(all.injected > 20, "{all:?}");
        assert!(all.suspensions > 0, "{all:?}");
        assert!(all.resumes > 0, "{all:?}");
        // Without confirmation, and ended by a lowering (G-8, G-9).
        assert!(all.unattended > 0, "{all:?}");
        assert!(all.lowered > 0, "{all:?}");
        // 0, 2, 3, 4 (the limits of G-10), 5, 7, 8, 9 seen.
        for s in [0u8, 2, 3, 4, 5, 7, 8, 9] {
            assert!(all.ends & (1 << s) != 0, "state {s}: {all:?}");
        }
    }
}
