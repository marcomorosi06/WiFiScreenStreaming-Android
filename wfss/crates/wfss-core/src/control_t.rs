// The control side of T (part 5 of the specification), one
// machine for all the viewers of the device, as media_t is: the
// application gives it, for each session of a viewer, the `RecordIn` and
// the frames the session hands (CONTROL_REQUEST, CONTROL_RELEASE,
// CONTROL_ACK, the commands), the person (answers, the code typed, lock,
// "Stop and revoke", permissions), the desktop (conditions 3 and 4, the
// geometry and the start of its video, the window of the portal) and the
// two clocks (raw for the rates and the echo, boot for the durations of
// people, section 2); it answers with the CONTROL_STATE to queue in each
// session, the closes, the questions to show, the portal sessions to open
// and close, and the input to inject.
//
// - The epoch (section 30): T changes state before saying it (release
//   everything, drop the pieces of TEXT, a new epoch, one CONTROL_STATE);
//   the epoch 65535 is never sent: the session closes with BYE 0 (section 30.1).
//   An input command applies only in state 1 after the ACK of the
//   current epoch; before that ACK it is dropped without cost; after the
//   ACK of an epoch not granted it is BYE 4; a future ACK is BYE 4.
//   RELEASE_ALL and VIDEO_WANTED in every state.
// - The request (sections 30.6 to 31.4): ignored before VIEW_STATE 1 with
//   outcome 4, within 2 s of the last answer (raw clock, from the decision,
//   section 30.6), in state 1 or 6 of the holder, while pending; answered at
//   once when it cannot be granted (section 31.1: 2, 8, or 9 for condition
//   10); else pending with its code (section 31.2), one question at a time
//   for the whole device (control and the other kinds the application
//   asks), Yes only with the right code and 1 s after the question
//   appears, three wrong codes or 30 s are a no, the window of the portal
//   within 30 s of the yes; the pause after a no (60 s, 10 minutes after 3
//   noes in 10 minutes, the proposal at the sixth in an hour).
// - Without confirmation (section 28.1): with the switch of the device on,
//   the control permission of the pair at 2 and, unless the pair allows it
//   while the device is in use, the device not in use, a request that
//   reaches its turn in the queue skips the question and its code and goes
//   straight to the window of the portal (on the desktops whose portal has
//   one; the application accepts it at once where there is none). Every
//   other condition and end holds as with a yes. A lowering of the pair
//   below 2, or the switch turned off, ends with 7 the grant and the
//   request that had no confirmation.
// - The grant (sections 30.4, 30.5, 32): silence or echo beyond 500 ms and
//   a change of geometry give 6 (only from 1); the resume on a PONG of a
//   PING sent at or after the entry into 6 with a round trip up to 150 ms,
//   or at the start of the video with the new geometry, with conditions 3
//   to 5 evaluated again; 30 s in 6 give 9; 10 minutes without commands or
//   the limit of the pair from the start of the grant (30 minutes by
//   default, none at all for byte 790 at 4) give 4; the causes in the order
//   7, 3, 5, 9, 4, 0.
// - The commands (section 33): the bucket of T (2048 tokens, 10 at every
//   valid record of R); TEXT gathered up to 4096 bytes and applied whole,
//   only without modifiers, without the characters not assigned; between
//   pieces only pieces, VIDEO_WANTED and RELEASE_ALL; keys and buttons only
//   as changes, at most 16 keys, the blocked combinations (section 33.5);
//   MOUSE_ABS and MOUSE_REL on the geometry of the current epoch (crate
//   geometry, section 33.3).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The control side of T: the grants, the questions and the commands of
//! every viewer.

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use wfss_wire::cmd::{self, Command};
use wfss_wire::hid;
use wfss_wire::store::{Control, Limit, Permissions};

use crate::Error;
use crate::consts::{
    CONTROL_CODE_TRIES, CONTROL_ECHO_MAX_MS, CONTROL_EPOCH_MAX, CONTROL_IDLE_MS, CONTROL_LIMIT_MS,
    CONTROL_NOS, CONTROL_NOS_HOUR, CONTROL_NOS_PAUSE_MS, CONTROL_NOS_WINDOW_MS, CONTROL_PAUSE_MS,
    CONTROL_QUESTION_MS, CONTROL_REQUEST_GAP_MS, CONTROL_RESUME_RTT_MS, CONTROL_SILENCE_MS,
    CONTROL_SUSPEND_MAX_MS, CONTROL_WINDOW_MS, CONTROL_YES_DELAY_MS, KEYS_DOWN_MAX, T_TOKENS,
    T_TOKENS_PER_RECORD, TEXT_MAX,
};
use crate::control::{filter, request_code, text_cost};
use crate::geometry::{Layout, Point};
use crate::secret::{Secret, SecretText, SecretVec};
use crate::session::{Owned, RecordIn};

/// One hour, for the sixth no (section 31.4).
const HOUR_MS: u64 = 3_600_000;

/// The two clocks of T (section 2): raw for the rates and the echo, boot for
/// the durations of people.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    /// The raw clock, ms.
    pub raw: u64,
    /// The boot clock, ms.
    pub boot: u64,
}

/// The control permission of a pair as the machine uses it: bytes 789 to
/// 791 of its record (section 6.5), in force.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Policy {
    /// 0 never, 1 ask every time, 2 without confirmation.
    pub level: u8,
    /// The longest a grant lasts from its start, ms; `None`: no limit.
    pub limit_ms: Option<u64>,
    /// Without confirmation even while the device is in use.
    pub while_used: bool,
}

impl Policy {
    /// Never.
    pub const NEVER: Self = Self {
        level: 0,
        limit_ms: Some(CONTROL_LIMIT_MS[0]),
        while_used: false,
    };

    /// Ask every time, for at most 30 minutes.
    pub const ASK: Self = Self {
        level: 1,
        limit_ms: Some(CONTROL_LIMIT_MS[0]),
        while_used: false,
    };

    /// The policy of the permissions of a record. A field that the level
    /// does not use is taken at its lowest (as a canonical record holds it).
    #[must_use]
    pub fn of(p: &Permissions) -> Self {
        let level = match p.control {
            Control::Never => 0,
            Control::Ask => 1,
            Control::Unattended => 2,
        };
        let limit_ms = match p.limit {
            Limit::Minutes30 => Some(CONTROL_LIMIT_MS[0]),
            Limit::Hour1 => Some(CONTROL_LIMIT_MS[1]),
            Limit::Hours4 => Some(CONTROL_LIMIT_MS[2]),
            Limit::Hours8 => Some(CONTROL_LIMIT_MS[3]),
            Limit::Unlimited => None,
        };
        match level {
            0 => Self::NEVER,
            1 => Self {
                level,
                limit_ms,
                while_used: false,
            },
            _ => Self {
                level,
                limit_ms,
                while_used: p.while_used,
            },
        }
    }

    /// `self` allows more than `from` in any of its fields.
    #[must_use]
    pub fn raises(&self, from: &Self) -> bool {
        let longer = match (self.limit_ms, from.limit_ms) {
            (None, Some(_)) => true,
            (Some(a), Some(b)) => a > b,
            _ => false,
        };
        self.level > from.level || longer || (self.while_used && !from.while_used)
    }
}

/// What a viewer may ask, from its session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grantable {
    /// The Resp granted bit 2 (condition 2).
    pub control: bool,
    /// A guest (condition 1: never).
    pub guest: bool,
    /// `VIEW_STATE` 1 sent, or no outcome 4.
    pub view_open: bool,
}

/// A question for the person: one at a time for the device (section 30.8).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Question {
    /// The question of a request of control of this viewer.
    Control(u64),
    /// A question of another kind that the application asked, by its id.
    Other(u64),
}

/// The kind of a question of the application.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OtherKind {
    /// Consent to watch the screen.
    Screen,
    /// A guest.
    Guest,
    /// The approval of a pairing of WFAS v3: answered no when a grant
    /// begins.
    Pairing,
}

/// An input to inject through the `RemoteDesktop` session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Inject {
    /// The pointer at this point (`NotifyPointerMotionAbsolute`).
    Pointer(Point),
    /// A button, by its evdev code (`NotifyPointerButton`).
    Button {
        /// `BTN_LEFT` and the others (section 33.4).
        code: u16,
        /// Down or up.
        down: bool,
    },
    /// A scroll, in 1/120 of a notch.
    Scroll {
        /// Vertical, positive down.
        v: i16,
        /// Horizontal, positive right.
        h: i16,
    },
    /// A key, by its evdev code (`NotifyKeyboardKeycode`).
    Key {
        /// The evdev code.
        code: u16,
        /// Down or up.
        down: bool,
    },
    /// A whole text, filtered: the activity of the control, erased when
    /// dropped.
    Text(SecretText),
}

/// An action for the application.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Queue this `CONTROL_STATE` in the session of the viewer.
    Send {
        /// The viewer.
        viewer: u64,
        /// The frame.
        frame: Owned,
    },
    /// Close the session of the viewer with BYE and this reason.
    Close {
        /// The viewer.
        viewer: u64,
        /// 4, or 0 at the end of the epochs.
        reason: u8,
    },
    /// Show this question.
    Show(Question),
    /// Remove this question.
    Hide(Question),
    /// A question of the application had no answer in 30 s: it counts as a
    /// no.
    Expired(u64),
    /// A pairing approval answered no because a grant begins.
    Refused(u64),
    /// Create the `RemoteDesktop` session for this viewer (`persist_mode` 0)
    /// and show the window of the system.
    OpenPortal(u64),
    /// Close the `RemoteDesktop` session of this viewer (`Session.Close`).
    ClosePortal(u64),
    /// A grant begins: close the protected screens, take the snapshot of
    /// the end (sections 32.2 and 32.3).
    Granted(u64),
    /// The grant of this viewer ended with this state (0 when its session
    /// ended).
    Ended {
        /// The viewer.
        viewer: u64,
        /// The state.
        state: u8,
    },
    /// Inject this input, for this viewer.
    Inject {
        /// The viewer.
        viewer: u64,
        /// The input.
        input: Inject,
    },
    /// `VIDEO_WANTED` of this viewer, for the media.
    VideoWanted {
        /// The viewer.
        viewer: u64,
        /// 1 or 0.
        on: bool,
    },
    /// "Stop and revoke" set the control permission of this pair to 0.
    PermissionLowered(u64),
    /// The sixth no of control of this pair in an hour: propose to lower its
    /// permission.
    ProposeLowering(u64),
}

/// Where a pending request is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Queued,
    Asking { since: u64, tries: u8 },
    Window { since: u64 },
}

/// Why a grant is in 6.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Six {
    Echo,
    Geometry,
}

/// One viewer.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent flags of the protocol"
)]
struct Viewer {
    id: u64,
    pair: u64,
    k_code: Secret<32>,
    can: Grantable,
    state: u8,
    epoch: u16,
    ack: Option<u16>,
    /// The request pending, its code and its stage.
    pending: Option<(u16, Stage)>,
    /// The raw instant of the last answer to a request.
    answered_at: Option<u64>,
    tokens: u16,
    /// The pieces of a text so far, at most `TEXT_MAX` bytes: never
    /// reallocated, erased when dropped.
    text: Option<SecretVec>,
    keys: Vec<u16>,
    buttons: u8,
    pointer: Option<(u32, u32)>,
    last_record: Option<u64>,
    echo_base: Option<u64>,
    rtt: Option<u64>,
    /// In 6: since when (raw, boot), why, and whether a PONG that resumes
    /// has arrived.
    six: Option<(u64, u64, Six, bool)>,
    granted_at: u64,
    last_cmd: u64,
    /// Its request or grant had no confirmation (section 28.1).
    unattended: bool,
    closed: bool,
    /// Requests ignored (section 30.6): never for an honest R.
    ignored: u32,
}

/// One pair: its control permission and its noes.
struct Pair {
    id: u64,
    policy: Policy,
    pause_until: Option<u64>,
    noes: Vec<u64>,
    ten_from: u64,
}

impl Pair {
    fn new(id: u64) -> Self {
        Self {
            id,
            policy: Policy::NEVER,
            pause_until: None,
            noes: Vec::new(),
            ten_from: 0,
        }
    }
}

/// An entry of the queue of the questions.
#[derive(Clone, Copy)]
struct Entry {
    q: Question,
    kind: Option<OtherKind>,
}

/// The control side of T.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent flags of the protocol"
)]
pub struct ControlTx {
    viewers: Vec<Viewer>,
    pairs: Vec<Pair>,
    holder: Option<u64>,
    queue: VecDeque<Entry>,
    shown: Option<(Question, u64)>,
    locked: bool,
    whole_desktop: bool,
    lock_signal: bool,
    layout: Option<Layout>,
    next_layout: Option<Layout>,
    block_super: bool,
    /// The switch of control without confirmation of the device, in force
    /// (section 6.7, bit 5).
    switch: bool,
    /// The device is in use (section 28.1); true until the application
    /// says otherwise, so a device that cannot tell is always in use.
    in_use: bool,
    out: Vec<Action>,
}

impl Default for ControlTx {
    fn default() -> Self {
        Self::new()
    }
}

fn blocked(keys: &[u16], code: u16, block_super: bool) -> bool {
    let has = |k: u16| k == code || keys.contains(&k);
    if block_super && (code == hid::LEFT_GUI || code == hid::RIGHT_GUI) {
        return true;
    }
    let ctrl = has(hid::LEFT_CTRL) || has(hid::RIGHT_CTRL);
    let alt = has(hid::LEFT_ALT) || has(hid::RIGHT_ALT);
    let f = (hid::F1..=hid::F12).any(has);
    (ctrl && alt && (has(hid::DELETE) || has(hid::KEYPAD_DELETE) || has(hid::BACKSPACE) || f))
        || (alt && has(hid::PRINT_SCREEN))
}

impl ControlTx {
    /// No viewers, no layout, the screen not locked, conditions 3 and 4 not
    /// known (false until `set_conditions`).
    #[must_use]
    pub fn new() -> Self {
        Self {
            viewers: Vec::new(),
            pairs: Vec::new(),
            holder: None,
            queue: VecDeque::new(),
            shown: None,
            locked: false,
            whole_desktop: false,
            lock_signal: false,
            layout: None,
            next_layout: None,
            block_super: false,
            switch: false,
            in_use: true,
            out: Vec::new(),
        }
    }

    /// The option that blocks the downs of Super (section 33.5).
    pub fn set_block_super(&mut self, on: bool) {
        self.block_super = on;
    }

    /// The viewer that holds the grant (state 1 or 6).
    #[must_use]
    pub fn holder(&self) -> Option<u64> {
        self.holder
    }

    /// The state and the epoch of a viewer.
    #[must_use]
    pub fn state(&self, viewer: u64) -> Option<(u8, u16)> {
        self.viewers
            .iter()
            .find(|x| x.id == viewer)
            .map(|x| (x.state, x.epoch))
    }

    /// The question shown.
    #[must_use]
    pub fn shown(&self) -> Option<Question> {
        self.shown.map(|(q, _)| q)
    }

    /// The tokens of the bucket of a viewer.
    #[must_use]
    pub fn tokens(&self, viewer: u64) -> Option<u16> {
        self.viewers
            .iter()
            .find(|x| x.id == viewer)
            .map(|x| x.tokens)
    }

    /// The requests of a viewer that T ignored (section 30.6): for an
    /// honest R always 0.
    #[must_use]
    pub fn ignored(&self, viewer: u64) -> Option<u32> {
        self.viewers
            .iter()
            .find(|x| x.id == viewer)
            .map(|x| x.ignored)
    }

    /// The pair is in the pause after a no at `boot`.
    #[must_use]
    pub fn paused(&self, pair: u64, boot: u64) -> bool {
        self.pairs
            .iter()
            .find(|p| p.id == pair)
            .and_then(|p| p.pause_until)
            .is_some_and(|t| boot < t)
    }

    /// The actions so far.
    pub fn take(&mut self) -> Vec<Action> {
        core::mem::take(&mut self.out)
    }

    fn at(&self, id: u64) -> Option<usize> {
        self.viewers.iter().position(|x| x.id == id && !x.closed)
    }

    fn pair_mut(&mut self, id: u64) -> Option<&mut Pair> {
        if !self.pairs.iter().any(|p| p.id == id) {
            self.pairs.push(Pair::new(id));
        }
        self.pairs.iter_mut().find(|p| p.id == id)
    }

    fn policy(&self, pair: u64) -> Policy {
        self.pairs
            .iter()
            .find(|p| p.id == pair)
            .map_or(Policy::NEVER, |p| p.policy)
    }

    fn permission(&self, pair: u64) -> u8 {
        self.policy(pair).level
    }

    /// A request of this pair that reaches its turn now goes without a
    /// question (section 28.1).
    fn without_confirmation(&self, pair: u64) -> bool {
        let p = self.policy(pair);
        self.switch && p.level == 2 && (p.while_used || !self.in_use)
    }

    /// The request or the grant of the viewer had no confirmation.
    #[must_use]
    pub fn unattended(&self, viewer: u64) -> bool {
        self.viewers
            .iter()
            .any(|x| x.id == viewer && !x.closed && x.unattended)
    }

    fn id_of(&self, i: usize) -> Option<u64> {
        self.viewers.get(i).map(|x| x.id)
    }

    /// A session of a viewer of the pair `pair`, with its `K_code` and what
    /// it may ask; the control permission of the pair in force is `policy`.
    /// [`Error::State`] if the viewer is already there.
    pub fn add(
        &mut self,
        viewer: u64,
        pair: u64,
        k_code: &[u8; 32],
        can: Grantable,
        policy: Policy,
    ) -> Result<(), Error> {
        if self.viewers.iter().any(|x| x.id == viewer) {
            return Err(Error::State);
        }
        if let Some(p) = self.pair_mut(pair) {
            p.policy = policy;
        }
        self.viewers.push(Viewer {
            id: viewer,
            pair,
            k_code: Secret::new(*k_code),
            can,
            state: 0,
            epoch: 0,
            ack: None,
            pending: None,
            answered_at: None,
            tokens: T_TOKENS,
            text: None,
            keys: Vec::new(),
            buttons: 0,
            pointer: None,
            last_record: None,
            echo_base: None,
            rtt: None,
            six: None,
            granted_at: 0,
            last_cmd: 0,
            unattended: false,
            closed: false,
            ignored: 0,
        });
        Ok(())
    }

    /// T sent `VIEW_STATE` 1 in the session of the viewer.
    pub fn view_opened(&mut self, viewer: u64) {
        if let Some(x) = self.viewers.iter_mut().find(|x| x.id == viewer) {
            x.can.view_open = true;
        }
    }

    /// The session of the viewer ended: its request is withdrawn and counts
    /// as a no, its grant ends without an answer.
    pub fn remove(&mut self, viewer: u64, now: Now) {
        if let Some(i) = self.viewers.iter().position(|x| x.id == viewer) {
            self.gone(i, now);
            self.viewers.retain(|x| x.id != viewer);
        }
        self.show_next(now);
    }

    /// The viewer leaves: everything released, its request withdrawn (a
    /// no), its grant ended, the portal closed.
    fn gone(&mut self, i: usize, now: Now) {
        self.release_everything(i);
        let Some(x) = self.viewers.get_mut(i) else {
            return;
        };
        if x.closed {
            return;
        }
        x.closed = true;
        let (id, pair) = (x.id, x.pair);
        if let Some((_, stage)) = x.pending.take() {
            self.unask(id, stage);
            self.register_no(pair, now.boot);
        }
        if self.holder == Some(id) {
            self.holder = None;
            self.out.push(Action::ClosePortal(id));
            self.out.push(Action::Ended {
                viewer: id,
                state: 0,
            });
        }
    }

    fn bye4(&mut self, i: usize, now: Now) {
        let Some(id) = self.id_of(i) else { return };
        self.gone(i, now);
        self.out.push(Action::Close {
            viewer: id,
            reason: 4,
        });
        self.show_next(now);
    }

    /// Remove the question of a viewer from the queue or from the screen,
    /// and close the portal session of its window.
    fn unask(&mut self, id: u64, stage: Stage) {
        let q = Question::Control(id);
        self.queue.retain(|e| e.q != q);
        if self.shown.map(|(s, _)| s) == Some(q) {
            self.shown = None;
            if matches!(stage, Stage::Asking { .. }) {
                self.out.push(Action::Hide(q));
            }
        }
        if matches!(stage, Stage::Window { .. }) {
            self.out.push(Action::ClosePortal(id));
        }
    }

    fn release_everything(&mut self, i: usize) {
        let Some(x) = self.viewers.get_mut(i) else {
            return;
        };
        let id = x.id;
        let keys = core::mem::take(&mut x.keys);
        let buttons = core::mem::take(&mut x.buttons);
        x.text = None;
        x.pointer = None;
        for k in keys {
            if let Some(code) = hid::evdev(k) {
                self.out.push(Action::Inject {
                    viewer: id,
                    input: Inject::Key { code, down: false },
                });
            }
        }
        for &(b, code) in &hid::BUTTONS {
            if buttons & (1u8 << b) != 0 {
                self.out.push(Action::Inject {
                    viewer: id,
                    input: Inject::Button { code, down: false },
                });
            }
        }
    }

    /// T changes the state of viewer `i` to `s`, then says it.
    fn change(&mut self, i: usize, s: u8, now: Now) {
        self.release_everything(i);
        let Some(x) = self.viewers.get_mut(i) else {
            return;
        };
        let id = x.id;
        let was = x.state;
        x.state = s;
        x.six = None;
        let pending = x.pending.take();
        if pending.is_some() {
            x.answered_at = Some(now.raw);
        }
        if s == 1 && was != 6 {
            x.granted_at = now.boot;
            x.last_cmd = now.boot;
        }
        let next = x.epoch.saturating_add(1);
        x.epoch = next;
        if let Some((_, stage)) = pending {
            // The window accepted keeps its portal session for the grant.
            let kept = if s == 1 { Stage::Queued } else { stage };
            self.unask(id, kept);
        }
        if s == 1 && was != 6 {
            self.holder = Some(id);
            self.out.push(Action::Granted(id));
            self.refuse_pairings();
        } else if s != 1 && s != 6 && self.holder == Some(id) {
            self.holder = None;
            self.out.push(Action::ClosePortal(id));
            self.out.push(Action::Ended {
                viewer: id,
                state: s,
            });
        }
        if s != 1
            && s != 6
            && let Some(x) = self.viewers.get_mut(i)
        {
            x.unattended = false;
        }
        if next == CONTROL_EPOCH_MAX {
            // Never the epoch 65535: the session closes (section 30.1).
            self.gone(i, now);
            self.out.push(Action::Close {
                viewer: id,
                reason: 0,
            });
            return;
        }
        self.out.push(Action::Send {
            viewer: id,
            frame: Owned::ControlState {
                state: s,
                epoch: next,
            },
        });
    }

    /// At the start of a grant the pairing approvals waiting are
    /// answered no.
    fn refuse_pairings(&mut self) {
        let mut refused = Vec::new();
        self.queue.retain(|e| match (e.kind, e.q) {
            (Some(OtherKind::Pairing), Question::Other(o)) => {
                refused.push(o);
                false
            }
            _ => true,
        });
        for o in refused {
            self.out.push(Action::Refused(o));
        }
    }

    /// An answer to a request that leaves nothing pending (section 30.6).
    fn answer(&mut self, i: usize, s: u8, now: Now) {
        if let Some(x) = self.viewers.get_mut(i) {
            x.answered_at = Some(now.raw);
        }
        self.change(i, s, now);
    }

    fn suspend(&mut self, i: usize, why: Six, now: Now) {
        self.change(i, 6, now);
        if let Some(x) = self.viewers.get_mut(i)
            && !x.closed
        {
            x.six = Some((now.raw, now.boot, why, false));
        }
    }

    /// Condition 10: the round trip of the last PONG and the age of the
    /// echo.
    fn fast(&self, i: usize, raw: u64) -> bool {
        self.viewers.get(i).is_some_and(|x| {
            x.rtt.is_some_and(|r| r <= CONTROL_RESUME_RTT_MS)
                && x.echo_base
                    .is_some_and(|b| raw.saturating_sub(b) <= CONTROL_ECHO_MAX_MS)
        })
    }

    /// Conditions 3, 4 and 5, and the video with the current geometry.
    fn desktop_ok(&self) -> bool {
        self.whole_desktop
            && self.lock_signal
            && !self.locked
            && self.layout.is_some()
            && self.next_layout.is_none()
    }

    fn register_no(&mut self, pair: u64, boot: u64) {
        let Some(p) = self.pair_mut(pair) else {
            return;
        };
        p.noes.retain(|&t| boot.saturating_sub(t) < HOUR_MS);
        p.noes.push(boot);
        let mut until = boot.saturating_add(CONTROL_PAUSE_MS);
        let ten_from = p.ten_from;
        let in_ten = p
            .noes
            .iter()
            .filter(|&&t| t >= ten_from && boot.saturating_sub(t) < CONTROL_NOS_WINDOW_MS)
            .count();
        if in_ten >= CONTROL_NOS {
            until = until.max(boot.saturating_add(CONTROL_NOS_PAUSE_MS));
        }
        p.pause_until = Some(p.pause_until.map_or(until, |u| u.max(until)));
        if p.noes.len() == CONTROL_NOS_HOUR {
            self.out.push(Action::ProposeLowering(pair));
        }
    }

    /// A change that counts as a no: the pause (section 31.4).
    fn no_with(&mut self, i: usize, s: u8, now: Now) {
        let Some(pair) = self.viewers.get(i).map(|x| x.pair) else {
            return;
        };
        self.change(i, s, now);
        self.register_no(pair, now.boot);
        self.show_next(now);
    }

    fn show_next(&mut self, now: Now) {
        while self.shown.is_none() && self.holder.is_none() {
            let Some(e) = self.queue.pop_front() else {
                return;
            };
            if let Question::Control(v) = e.q {
                let Some(i) = self.at(v) else { continue };
                // Condition 10 before the question.
                if !self.fast(i, now.raw) {
                    self.change(i, 9, now);
                    continue;
                }
                let pair = self.viewers.get(i).map(|x| x.pair);
                let auto = pair.is_some_and(|p| self.without_confirmation(p));
                if auto && !self.grantable(i, now) {
                    // The conditions of a grant are gone while it waited:
                    // as a yes that finds them gone (section 31.1).
                    self.change(i, 9, now);
                    continue;
                }
                if let Some(x) = self.viewers.get_mut(i)
                    && let Some((code, _)) = x.pending
                {
                    if auto {
                        // Section 28.1: no question and no code; the
                        // window of the portal, as after a yes. It holds
                        // the place of the question until it ends.
                        x.unattended = true;
                        x.pending = Some((code, Stage::Window { since: now.boot }));
                        self.shown = Some((e.q, now.boot));
                        self.out.push(Action::OpenPortal(v));
                        return;
                    }
                    x.pending = Some((
                        code,
                        Stage::Asking {
                            since: now.boot,
                            tries: 0,
                        },
                    ));
                }
            }
            self.shown = Some((e.q, now.boot));
            self.out.push(Action::Show(e.q));
        }
    }

    /// A question of another kind (screen, guest, pairing approval), in the
    /// queue of the device. [`Error::State`] while a grant is active (busy)
    /// or for an id already there.
    pub fn ask(&mut self, id: u64, kind: OtherKind, now: Now) -> Result<(), Error> {
        let q = Question::Other(id);
        if self.holder.is_some()
            || self.queue.iter().any(|e| e.q == q)
            || self.shown.map(|(s, _)| s) == Some(q)
        {
            return Err(Error::State);
        }
        self.queue.push_back(Entry {
            q,
            kind: Some(kind),
        });
        self.show_next(now);
        Ok(())
    }

    /// The person answered the question of the application `id`, or it is
    /// no longer needed.
    pub fn answered(&mut self, id: u64, now: Now) {
        let q = Question::Other(id);
        self.queue.retain(|e| e.q != q);
        if self.shown.map(|(s, _)| s) == Some(q) {
            self.shown = None;
        }
        self.show_next(now);
    }

    /// The control question shown: its viewer, code and stage.
    fn asking(&self) -> Option<(usize, u16, Stage)> {
        let (Question::Control(v), _) = self.shown? else {
            return None;
        };
        let i = self.at(v)?;
        let (code, stage) = self.viewers.get(i)?.pending?;
        Some((i, code, stage))
    }

    fn grantable(&self, i: usize, now: Now) -> bool {
        self.viewers.get(i).is_some_and(|x| {
            self.desktop_ok() && self.permission(x.pair) >= 1 && self.holder.is_none()
        }) && self.fast(i, now.raw)
    }

    /// The person typed a code in the question shown and pressed Yes.
    /// `Ok(true)`: the right code, the window of the portal opens (or the
    /// request ends with 9 if the grant is no longer possible); `Ok(false)`:
    /// a wrong code (the third is a no). [`Error::State`] without a control
    /// question shown, or within 1 s of its appearance.
    pub fn yes(&mut self, code: u16, now: Now) -> Result<bool, Error> {
        let Some((i, want, Stage::Asking { since, tries })) = self.asking() else {
            return Err(Error::State);
        };
        if now.boot < since.saturating_add(CONTROL_YES_DELAY_MS) {
            return Err(Error::State);
        }
        if code != want {
            let tries = tries.saturating_add(1);
            if tries >= CONTROL_CODE_TRIES {
                self.no_with(i, 2, now);
            } else if let Some(x) = self.viewers.get_mut(i) {
                x.pending = Some((want, Stage::Asking { since, tries }));
            }
            return Ok(false);
        }
        if !self.grantable(i, now) {
            self.change(i, 9, now);
            self.show_next(now);
            return Ok(true);
        }
        let Some(x) = self.viewers.get_mut(i) else {
            return Err(Error::State);
        };
        x.pending = Some((want, Stage::Window { since: now.boot }));
        let id = x.id;
        self.out.push(Action::Hide(Question::Control(id)));
        self.out.push(Action::OpenPortal(id));
        Ok(true)
    }

    /// The person answered No to the question shown.
    pub fn no_answer(&mut self, now: Now) -> Result<(), Error> {
        let Some((i, _, Stage::Asking { .. })) = self.asking() else {
            return Err(Error::State);
        };
        self.no_with(i, 2, now);
        Ok(())
    }

    fn in_window(&self, viewer: u64) -> Option<usize> {
        let i = self.at(viewer)?;
        matches!(
            self.viewers.get(i)?.pending,
            Some((_, Stage::Window { .. }))
        )
        .then_some(i)
    }

    /// The person accepted the window of the system for the viewer: the
    /// grant, if every condition still holds (else 9).
    pub fn portal_accepted(&mut self, viewer: u64, now: Now) -> Result<(), Error> {
        let i = self.in_window(viewer).ok_or(Error::State)?;
        self.shown = None;
        let s = if self.grantable(i, now) { 1 } else { 9 };
        self.change(i, s, now);
        self.show_next(now);
        Ok(())
    }

    /// The window of the system was refused or failed: as an expiry, 2 and
    /// the pause.
    pub fn portal_refused(&mut self, viewer: u64, now: Now) -> Result<(), Error> {
        let i = self.in_window(viewer).ok_or(Error::State)?;
        self.shown = None;
        self.no_with(i, 2, now);
        Ok(())
    }

    /// The viewers with a request pending or the grant, in the order of the
    /// list.
    fn involved(&self, pair: Option<u64>) -> Vec<usize> {
        self.viewers
            .iter()
            .enumerate()
            .filter(|(_, x)| {
                !x.closed
                    && pair.is_none_or(|p| x.pair == p)
                    && (x.pending.is_some() || self.holder == Some(x.id))
            })
            .map(|(i, _)| i)
            .collect()
    }

    /// The screen is locked (or the system is about to sleep), or unlocked:
    /// the lock ends the grant and withdraws the requests with 5.
    pub fn set_locked(&mut self, locked: bool, now: Now) {
        if locked && !self.locked {
            self.locked = true;
            for i in self.involved(None) {
                self.change(i, 5, now);
            }
        }
        self.locked = locked;
        self.show_next(now);
    }

    /// "Stop and revoke": 3 and the control permission of the pair to 0.
    pub fn switch(&mut self, now: Now) {
        if let Some(i) = self.holder.and_then(|v| self.at(v))
            && let Some(pair) = self.viewers.get(i).map(|x| x.pair)
        {
            self.change(i, 3, now);
            if let Some(p) = self.pair_mut(pair) {
                p.policy = Policy::NEVER;
            }
            self.out.push(Action::PermissionLowered(pair));
        }
        self.show_next(now);
    }

    /// The control permission of a pair, in force. Lowering to 0 ends its
    /// grant and its request with 7; lowering below 2 ends with 7 those
    /// that had no confirmation (section 28.1); a shorter limit holds at
    /// once for the grant in course (4 at once if it is over).
    /// Raising any field is refused during a grant (section 32.3).
    pub fn set_permission(&mut self, pair: u64, policy: Policy, now: Now) -> Result<(), Error> {
        if policy.raises(&self.policy(pair)) && self.holder.is_some() {
            return Err(Error::State);
        }
        if let Some(p) = self.pair_mut(pair) {
            p.policy = policy;
        }
        for i in self.involved(Some(pair)) {
            let Some(x) = self.viewers.get(i) else {
                continue;
            };
            let over = self.holder == Some(x.id)
                && policy
                    .limit_ms
                    .is_some_and(|m| now.boot.saturating_sub(x.granted_at) >= m);
            if policy.level == 0 || (policy.level < 2 && x.unattended) {
                self.change(i, 7, now);
            } else if over {
                // A shorter limit holds at once (section 32.1).
                self.change(i, 4, now);
            }
        }
        self.show_next(now);
        Ok(())
    }

    /// The switch of control without confirmation of the device, in force
    /// (section 6.7, bit 5). Turned off, it ends with 7 every grant and
    /// request that had no confirmation; turning it on is refused during a
    /// grant (section 32.3).
    pub fn set_unattended(&mut self, on: bool, now: Now) -> Result<(), Error> {
        if on && !self.switch && self.holder.is_some() {
            return Err(Error::State);
        }
        self.switch = on;
        if !on {
            for i in self.involved(None) {
                if self.viewers.get(i).is_some_and(|x| x.unattended) {
                    self.change(i, 7, now);
                }
            }
        }
        self.show_next(now);
        Ok(())
    }

    /// The device is in use, or not (section 28.1): it decides only for the
    /// requests that reach their turn after it, never a grant in course.
    pub fn set_in_use(&mut self, in_use: bool) {
        self.in_use = in_use;
    }

    /// The button "accept the requests of `<name>` again" (section 31.4): a
    /// protected screen, refused during a grant.
    pub fn reaccept(&mut self, pair: u64, now: Now) -> Result<(), Error> {
        if self.holder.is_some() {
            return Err(Error::State);
        }
        if let Some(p) = self.pair_mut(pair) {
            p.pause_until = None;
            p.ten_from = now.boot.saturating_add(1);
        }
        Ok(())
    }

    /// Conditions 3 (the whole desktop shared in both portal sessions) and
    /// 4 (the lock signal known and proved for the desktop). One that fails
    /// ends the grant and the request with 9.
    pub fn set_conditions(&mut self, whole_desktop: bool, lock_signal: bool, now: Now) {
        self.whole_desktop = whole_desktop;
        self.lock_signal = lock_signal;
        if !(whole_desktop && lock_signal) {
            self.conditions_gone(now);
        }
    }

    /// The lock settings changed during a grant, a monitor not covered
    /// appeared, the portal session was closed by the desktop: 9.
    pub fn conditions_gone(&mut self, now: Now) {
        for i in self.involved(None) {
            self.change(i, 9, now);
        }
        self.show_next(now);
    }

    /// A new geometry of the shared monitors: 6 for the viewer in state 1;
    /// it holds when its video starts (`video_started`).
    pub fn geometry(&mut self, layout: Layout, now: Now) {
        self.next_layout = Some(layout);
        if let Some(i) = self.holder.and_then(|v| self.at(v))
            && self.viewers.get(i).is_some_and(|x| x.state == 1)
        {
            self.suspend(i, Six::Geometry, now);
        }
    }

    /// The video with the new geometry started (a new CONFIG and its
    /// keyframe): the holder in 6 resumes, with conditions 3 to 5 again.
    pub fn video_started(&mut self, now: Now) {
        if let Some(l) = self.next_layout.take() {
            self.layout = Some(l);
        }
        if let Some(i) = self.holder.and_then(|v| self.at(v)) {
            self.try_resume(i, now);
        }
        self.show_next(now);
    }

    fn try_resume(&mut self, i: usize, now: Now) {
        let Some(x) = self.viewers.get(i) else { return };
        let Some((_, _, why, pong)) = x.six else {
            return;
        };
        if x.state != 6 || self.holder != Some(x.id) || self.next_layout.is_some() {
            return;
        }
        let echo_ok = x
            .echo_base
            .is_some_and(|b| now.raw.saturating_sub(b) <= CONTROL_ECHO_MAX_MS);
        if !(pong || (why == Six::Geometry && echo_ok)) {
            return;
        }
        let s = if self.desktop_ok() { 1 } else { 9 };
        self.change(i, s, now);
    }

    /// A valid record of R in the session of the viewer, before its frames.
    pub fn record(&mut self, viewer: u64, rec: &RecordIn, now: Now) {
        let Some(i) = self.at(viewer) else { return };
        let Some(x) = self.viewers.get_mut(i) else {
            return;
        };
        x.last_record = Some(rec.at);
        x.echo_base = rec.echo_base;
        if let Some((sent, rtt)) = rec.pong {
            x.rtt = Some(rtt);
            if let Some((t6, b6, why, _)) = x.six
                && sent >= t6
                && rtt <= CONTROL_RESUME_RTT_MS
            {
                x.six = Some((t6, b6, why, true));
            }
        }
        x.tokens = x.tokens.saturating_add(T_TOKENS_PER_RECORD).min(T_TOKENS);
        let age_over = x
            .echo_base
            .is_some_and(|b| rec.at.saturating_sub(b) > CONTROL_ECHO_MAX_MS);
        let state = x.state;
        if state == 1 && age_over {
            self.suspend(i, Six::Echo, now);
        } else if state == 6 {
            self.try_resume(i, now);
            self.show_next(now);
        }
    }

    /// A frame of the session of the viewer, in the order of the session.
    pub fn frame(&mut self, viewer: u64, f: &Owned, now: Now) {
        let Some(i) = self.at(viewer) else { return };
        match f {
            Owned::ControlAck(e) => {
                let Some(x) = self.viewers.get_mut(i) else {
                    return;
                };
                if *e > x.epoch {
                    self.bye4(i, now);
                } else if *e == x.epoch {
                    x.ack = Some(*e);
                }
            }
            Owned::ControlRequest => self.on_request(i, now),
            Owned::ControlRelease => self.on_release(i, now),
            Owned::Command { ty, body } => match cmd::parse(*ty, body) {
                Ok(c) => self.on_command(i, &c, now),
                Err(_) => self.bye4(i, now),
            },
            _ => {}
        }
    }

    fn on_request(&mut self, i: usize, now: Now) {
        let Some(x) = self.viewers.get(i) else { return };
        let id = x.id;
        if !x.can.view_open
            || x.answered_at
                .is_some_and(|a| now.raw < a.saturating_add(CONTROL_REQUEST_GAP_MS))
            || (matches!(x.state, 1 | 6) && self.holder == Some(id))
            || x.pending.is_some()
        {
            if let Some(x) = self.viewers.get_mut(i) {
                x.ignored = x.ignored.saturating_add(1);
            }
            return;
        }
        let refuse = !x.can.control
            || x.can.guest
            || self.permission(x.pair) == 0
            || self.locked
            || self.paused(x.pair, now.boot)
            || !self.whole_desktop
            || !self.lock_signal
            || self.layout.is_none();
        let other = self.holder.is_some()
            || self
                .viewers
                .iter()
                .any(|w| w.id != id && !w.closed && w.pending.is_some());
        let code = request_code(x.k_code.expose(), x.epoch);
        if refuse {
            self.answer(i, 2, now);
        } else if other {
            self.answer(i, 8, now);
        } else if !self.fast(i, now.raw) {
            self.answer(i, 9, now);
        } else if let (Ok(code), Some(x)) = (code, self.viewers.get_mut(i)) {
            x.pending = Some((code, Stage::Queued));
            self.queue.push_back(Entry {
                q: Question::Control(id),
                kind: None,
            });
            self.show_next(now);
        } else {
            self.answer(i, 9, now);
        }
    }

    fn on_release(&mut self, i: usize, now: Now) {
        let Some(x) = self.viewers.get(i) else { return };
        if matches!(x.state, 1 | 6) && self.holder == Some(x.id) {
            self.change(i, 0, now);
            self.show_next(now);
        } else if x.pending.is_some() {
            // Withdrawn: 0, and it counts as a no.
            self.no_with(i, 0, now);
        }
    }

    /// The tokens of a command; `false` (and BYE 4) without them.
    fn pay(&mut self, i: usize, cost: u16, now: Now) -> bool {
        let Some(x) = self.viewers.get_mut(i) else {
            return false;
        };
        if x.tokens < cost {
            self.bye4(i, now);
            return false;
        }
        x.tokens -= cost;
        true
    }

    fn on_command(&mut self, i: usize, c: &Command<'_>, now: Now) {
        let Some(id) = self.id_of(i) else { return };
        match *c {
            Command::ReleaseAll => {
                if self.pay(i, 1, now) {
                    self.release_everything(i);
                }
                return;
            }
            Command::VideoWanted(on) => {
                if self.pay(i, 1, now) {
                    self.out.push(Action::VideoWanted { viewer: id, on });
                }
                return;
            }
            _ => {}
        }
        let Some(x) = self.viewers.get(i) else { return };
        if x.ack != Some(x.epoch) {
            // In flight when T changed state: dropped without cost.
            return;
        }
        let between = x.text.is_some() && !matches!(c, Command::Text { .. });
        if x.state != 1 || between {
            // After the ACK of an epoch not granted, or an input between
            // two pieces of a text.
            self.bye4(i, now);
            return;
        }
        let cost = match *c {
            Command::Text { last, piece } => {
                let total = x
                    .text
                    .as_ref()
                    .map_or(0, SecretVec::len)
                    .saturating_add(piece.len());
                if total > TEXT_MAX {
                    self.bye4(i, now);
                    return;
                }
                if last { text_cost(total) } else { 0 }
            }
            _ => 1,
        };
        if !self.pay(i, cost, now) {
            return;
        }
        if let Some(x) = self.viewers.get_mut(i) {
            x.last_cmd = now.boot;
        }
        self.apply(i, id, c);
    }

    fn point(&mut self, i: usize, id: u64, p: (u32, u32)) {
        if let Some(x) = self.viewers.get_mut(i) {
            x.pointer = Some(p);
        }
        if let Some(pt) = self.layout.as_ref().and_then(|l| l.locate(p.0, p.1)) {
            self.out.push(Action::Inject {
                viewer: id,
                input: Inject::Pointer(pt),
            });
        }
    }

    fn apply(&mut self, i: usize, id: u64, command: &Command<'_>) {
        let block = self.block_super;
        let input = match *command {
            Command::MouseAbs { x, y } => {
                if let Some(p) = self.layout.as_ref().map(|l| l.pixel(x, y)) {
                    self.point(i, id, p);
                }
                return;
            }
            Command::MouseRel { dx, dy } => {
                let from = self.viewers.get(i).and_then(|x| x.pointer);
                if let Some(p) = self
                    .layout
                    .as_ref()
                    .map(|l| l.moved(from.unwrap_or_else(|| l.centre()), dx, dy))
                {
                    self.point(i, id, p);
                }
                return;
            }
            Command::Scroll { v, h } => Inject::Scroll { v, h },
            Command::Button { button, down } => {
                let Some(x) = self.viewers.get_mut(i) else {
                    return;
                };
                let bit = 1u8 << button;
                if (x.buttons & bit != 0) == down {
                    return;
                }
                if down {
                    x.buttons |= bit;
                } else {
                    x.buttons &= !bit;
                }
                let Some(code) = hid::button(button) else {
                    return;
                };
                Inject::Button { code, down }
            }
            Command::Key { code, down } => {
                let Some(x) = self.viewers.get_mut(i) else {
                    return;
                };
                if down {
                    if x.keys.contains(&code)
                        || x.keys.len() >= KEYS_DOWN_MAX
                        || blocked(&x.keys, code, block)
                    {
                        return;
                    }
                    x.keys.push(code);
                } else {
                    if !x.keys.contains(&code) {
                        return;
                    }
                    x.keys.retain(|&k| k != code);
                }
                let Some(e) = hid::evdev(code) else { return };
                Inject::Key { code: e, down }
            }
            Command::Text { last, piece } => {
                let Some(x) = self.viewers.get_mut(i) else {
                    return;
                };
                let mut whole = x
                    .text
                    .take()
                    .unwrap_or_else(|| SecretVec::with_capacity(TEXT_MAX));
                // The length was checked against TEXT_MAX with the cost.
                if whole.push(piece.as_bytes()).is_err() {
                    return;
                }
                if !last {
                    x.text = Some(whole);
                    return;
                }
                if x.keys.iter().any(|&k| hid::modifier(k)) {
                    return;
                }
                let text = core::str::from_utf8(whole.as_slice())
                    .map(filter)
                    .unwrap_or_default();
                if text.is_empty() {
                    return;
                }
                Inject::Text(text)
            }
            Command::ReleaseAll | Command::VideoWanted(_) => return,
        };
        self.out.push(Action::Inject { viewer: id, input });
    }

    /// The timers, at `now`: silence and echo of the holder in 1, its 30 s
    /// in 6, its 10 and 30 minutes, the 30 s of the question shown and of
    /// the window.
    pub fn poll(&mut self, now: Now) {
        if let Some(i) = self.holder.and_then(|v| self.at(v))
            && let Some(x) = self.viewers.get(i)
        {
            let silent = x
                .last_record
                .is_none_or(|t| now.raw.saturating_sub(t) > CONTROL_SILENCE_MS);
            let old = x
                .echo_base
                .is_none_or(|b| now.raw.saturating_sub(b) > CONTROL_ECHO_MAX_MS);
            let limit = self.policy(x.pair).limit_ms;
            let too_long = limit.is_some_and(|m| now.boot.saturating_sub(x.granted_at) >= m)
                || now.boot.saturating_sub(x.last_cmd) >= CONTROL_IDLE_MS;
            let six_over = x
                .six
                .is_some_and(|(_, b6, _, _)| now.boot.saturating_sub(b6) >= CONTROL_SUSPEND_MAX_MS);
            match x.state {
                6 if six_over => self.change(i, 9, now),
                1 | 6 if too_long => self.change(i, 4, now),
                1 if silent || old => self.suspend(i, Six::Echo, now),
                _ => {}
            }
        }
        match self.shown {
            Some((Question::Control(v), since)) => {
                if let Some(i) = self.at(v) {
                    let stage = self.viewers.get(i).and_then(|x| x.pending).map(|(_, s)| s);
                    let over = match stage {
                        Some(Stage::Asking { .. }) => {
                            now.boot.saturating_sub(since) >= CONTROL_QUESTION_MS
                        }
                        Some(Stage::Window { since: y }) => {
                            now.boot.saturating_sub(y) >= CONTROL_WINDOW_MS
                        }
                        _ => false,
                    };
                    if over {
                        self.shown = None;
                        self.no_with(i, 2, now);
                    }
                }
            }
            Some((q @ Question::Other(o), since))
                if now.boot.saturating_sub(since) >= CONTROL_QUESTION_MS =>
            {
                self.shown = None;
                self.out.push(Action::Hide(q));
                self.out.push(Action::Expired(o));
            }
            _ => {}
        }
        self.show_next(now);
    }
}
