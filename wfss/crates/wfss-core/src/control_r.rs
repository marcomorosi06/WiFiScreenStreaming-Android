// The control side of R (part 5 of the specification), owned by
// the session machine of R (crate::session), which calls it while it reads
// the records of T and while it fills its own. It keeps:
//
// - the state and the epoch of the last CONTROL_STATE seen, with the checks
//   of R on them (section 35): state 1 only as the first answer to a request
//   of R or as the resume from a 6 that came in state 1, and never without
//   bit 2; 6 only in state 1; the epoch of the previous
//   one plus 1 (section 35). A failure is BYE 4;
// - the CONTROL_ACK of every CONTROL_STATE, in the next record (section
//   30.1), and in state 1 RELEASE_ALL right after it, before any command;
// - the request (section 30.6): never in state 1 or 6, never while one is
//   pending or a CONTROL_RELEASE waits for its answer, never before
//   VIEW_STATE 1 with outcome 4, at least 2.1 s after the answer to the
//   previous one on the raw clock; its code (section 31.2), shown while it is
//   pending; the release (section 30.3);
// - the queue of the commands, in the order the person gave them (section
//   35): input only in state 1, with the video wanted and not paused;
//   a MOUSE_ABS replaces the one before it only when that one is the
//   last waiting (section 35); only changes of state of keys and buttons;
//   texts filtered with the Unicode tables, cut into pieces of at most 220
//   bytes between characters and into texts of at most 4096 bytes, held
//   while a modifier is down towards T, the other commands waiting
//   behind a text until its last piece; RELEASE_ALL and VIDEO_WANTED in any
//   state. What the person types is the activity of the control:
//   the texts are `SecretText`, the body of a command is erased before it
//   leaves the queue, and what is left is erased with the session;
// - the bucket of R (section 33.9): 1024 tokens, 8 more before each record
//   (section 33.9), one per command, nothing for a piece, ceil(L / 4) for a
//   whole text with its last piece.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The control side of R: the state seen, the request, the commands.

use alloc::collections::VecDeque;
use alloc::vec::Vec;

use wfss_wire::cmd::{self, COMMAND_MAX, Command};
use wfss_wire::ctl::{Frame, RecordWriter, TEXT_PIECE_MAX};
use wfss_wire::hid;
use zeroize::{Zeroize, Zeroizing};

use crate::Error;
use crate::consts::{CONTROL_REQUEST_GAP_R_MS, R_TOKENS, R_TOKENS_PER_RECORD, TEXT_MAX};
use crate::control::{filter, request_code, text_cost};
use crate::secret::{Secret, SecretText};

/// The commands and texts that may wait at most (an implementation
/// choice).
pub const WAITING_MAX: usize = 256;

/// An input command of the person (`01` to `05`; TEXT is `ControlRx::text`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Input {
    /// `MOUSE_ABS`, 0 to 65535 on the picture of CONFIG (section 33.3).
    MouseAbs {
        /// Horizontal.
        x: u16,
        /// Vertical.
        y: u16,
    },
    /// `MOUSE_REL`, logical pixels, each from -4096 to 4096.
    MouseRel {
        /// Horizontal.
        dx: i16,
        /// Vertical.
        dy: i16,
    },
    /// BUTTON, 1 to 5.
    Button {
        /// The button.
        button: u8,
        /// Down or up.
        down: bool,
    },
    /// SCROLL, in 1/120 of a notch, each from -1920 to 1920.
    Scroll {
        /// Vertical, positive down.
        v: i16,
        /// Horizontal, positive right.
        h: i16,
    },
    /// KEY, a usage of the list (section 33.4).
    Key {
        /// The usage.
        code: u16,
        /// Down or up.
        down: bool,
    },
}

/// A command waiting for its record.
#[derive(Debug, PartialEq, Eq)]
enum Waiting {
    /// A command of one frame: its type and content.
    One { ty: u8, body: [u8; 4], len: u8 },
    /// A whole text: its bytes, filtered, the start of the next piece and
    /// its cost.
    Text {
        bytes: SecretText,
        at: usize,
        cost: u16,
    },
}

impl Waiting {
    fn of(c: &Command<'_>) -> Result<Self, Error> {
        let mut out = Zeroizing::new([0u8; COMMAND_MAX]);
        let n = c.write(&mut out)?;
        let mut body = [0u8; 4];
        let src = out.get(..n).ok_or(Error::State)?;
        body.get_mut(..n).ok_or(Error::State)?.copy_from_slice(src);
        Ok(Self::One {
            ty: c.ty(),
            body,
            len: u8::try_from(n).map_err(|_| Error::State)?,
        })
    }

    fn ty(&self) -> u8 {
        match self {
            Self::One { ty, .. } => *ty,
            Self::Text { .. } => cmd::TEXT,
        }
    }

    /// An input command, under the rules of the epoch.
    fn input(&self) -> bool {
        !matches!(self.ty(), cmd::RELEASE_ALL | cmd::VIDEO_WANTED)
    }
}

/// The end of the next piece of `s` from `at`: at most 220 bytes, between
/// two characters.
fn cut(s: &str, at: usize) -> usize {
    let mut end = at.saturating_add(TEXT_PIECE_MAX).min(s.len());
    while end > at && !s.is_char_boundary(end) {
        end -= 1;
    }
    end
}

/// The control side of R in one session.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent flags of the protocol"
)]
pub struct ControlRx {
    /// Bit 2: control possible in this session.
    control: bool,
    /// `VIEW_STATE` 1 seen, or no outcome 4.
    view_open: bool,
    k_code: Secret<32>,
    /// The last `CONTROL_STATE` seen (0 and epoch 0 before any).
    state: u8,
    epoch: u16,
    /// A request sent and not yet answered.
    asked: bool,
    /// A `CONTROL_RELEASE` sent, until a state other than 1 and 6.
    releasing: bool,
    /// The raw instant of the last answer to a request.
    answered_at: Option<u64>,
    /// The code of the pending request.
    code: Option<u16>,
    /// Frames for the next record.
    request_due: bool,
    release_due: bool,
    ack_due: Option<u16>,
    /// The bucket.
    tokens: u16,
    queue: VecDeque<Waiting>,
    /// Texts waiting for the modifiers to be released.
    held: VecDeque<SecretText>,
    /// The keys and buttons down towards T, after every command queued.
    keys: Vec<u16>,
    buttons: u8,
    /// Commands paused: the video is behind or stopped.
    paused: bool,
    /// The last `VIDEO_WANTED` asked for was 0.
    video_off: bool,
    /// The session ended.
    stopped: bool,
}

impl Drop for ControlRx {
    /// What the person typed and did not leave yet is erased with the
    /// session.
    fn drop(&mut self) {
        for w in &mut self.queue {
            if let Waiting::One { body, .. } = w {
                body.zeroize();
            }
        }
        self.keys.as_mut_slice().zeroize();
    }
}

impl ControlRx {
    /// The control side of a session: `control` is bit 2, `view_open` false
    /// with outcome 4 until `VIEW_STATE` 1.
    pub(crate) fn new(control: bool, view_open: bool, k_code: &[u8; 32]) -> Self {
        Self {
            control,
            view_open,
            k_code: Secret::new(*k_code),
            state: 0,
            epoch: 0,
            asked: false,
            releasing: false,
            answered_at: None,
            code: None,
            request_due: false,
            release_due: false,
            ack_due: None,
            tokens: R_TOKENS,
            queue: VecDeque::new(),
            held: VecDeque::new(),
            keys: Vec::new(),
            buttons: 0,
            paused: false,
            video_off: false,
            stopped: false,
        }
    }

    /// The state of the last `CONTROL_STATE` seen, 0 before any.
    #[must_use]
    pub fn state(&self) -> u8 {
        self.state
    }

    /// The epoch of the last `CONTROL_STATE` seen, 0 before any.
    #[must_use]
    pub fn epoch(&self) -> u16 {
        self.epoch
    }

    /// R controls: the last state seen is 1.
    #[must_use]
    pub fn controlling(&self) -> bool {
        self.state == 1
    }

    /// The code to show in the frame while the request is pending (section
    /// 31.2), from the record that carries the request to its answer.
    #[must_use]
    pub fn code(&self) -> Option<u16> {
        self.code
    }

    /// A request is asked for or pending.
    #[must_use]
    pub fn asking(&self) -> bool {
        self.asked || self.request_due
    }

    /// The tokens of the bucket.
    #[must_use]
    pub fn tokens(&self) -> u16 {
        self.tokens
    }

    /// The commands and texts waiting, held texts included.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.queue.len().saturating_add(self.held.len())
    }

    /// The instant from which a request may be asked for, if a previous
    /// answer sets it.
    #[must_use]
    pub fn next_request_at(&self) -> Option<u64> {
        self.answered_at
            .map(|a| a.saturating_add(CONTROL_REQUEST_GAP_R_MS))
    }

    fn may_request(&self, now: u64) -> bool {
        !self.stopped
            && self.control
            && self.view_open
            && !matches!(self.state, 1 | 6)
            && !self.asked
            && !self.releasing
            && !self.release_due
            && self.next_request_at().is_none_or(|t| now >= t)
    }

    /// Ask for control (`CONTROL_REQUEST`), at the raw instant `now`.
    /// [`Error::State`] when the rules of section 30.6 do not allow it now.
    pub fn request(&mut self, now: u64) -> Result<(), Error> {
        if self.request_due || !self.may_request(now) {
            return Err(Error::State);
        }
        self.request_due = true;
        Ok(())
    }

    /// Leave control, or withdraw the request (`CONTROL_RELEASE`). A request
    /// not yet sent is simply dropped. [`Error::State`] without a grant and
    /// without a request, or with a release already waiting.
    pub fn release(&mut self) -> Result<(), Error> {
        if self.stopped || self.releasing || self.release_due {
            return Err(Error::State);
        }
        if self.request_due && !self.asked && !matches!(self.state, 1 | 6) {
            self.request_due = false;
            return Ok(());
        }
        if !(matches!(self.state, 1 | 6) || self.asked) {
            return Err(Error::State);
        }
        self.request_due = false;
        self.release_due = true;
        self.drop_input();
        Ok(())
    }

    fn may_input(&self) -> bool {
        !self.stopped
            && self.state == 1
            && !self.releasing
            && !self.release_due
            && !self.paused
            && !self.video_off
    }

    fn push(&mut self, w: Waiting) -> Result<(), Error> {
        if self.waiting() >= WAITING_MAX {
            return Err(Error::Full);
        }
        self.queue.push_back(w);
        Ok(())
    }

    fn modifier_down(&self) -> bool {
        self.keys.iter().any(|&k| hid::modifier(k))
    }

    /// An input command of the person. [`Error::State`] out of state 1, with
    /// the commands paused or the video not wanted, or while a release
    /// waits; [`Error::Format`] for a value out of its limits;
    /// [`Error::Full`] with too many waiting. A down of a key or button
    /// already down, or an up of one that is not, sends nothing.
    pub fn input(&mut self, i: Input) -> Result<(), Error> {
        if !self.may_input() {
            return Err(Error::State);
        }
        let c = match i {
            Input::MouseAbs { x, y } => Command::MouseAbs { x, y },
            Input::MouseRel { dx, dy } => Command::MouseRel { dx, dy },
            Input::Button { button, down } => Command::Button { button, down },
            Input::Scroll { v, h } => Command::Scroll { v, h },
            Input::Key { code, down } => Command::Key { code, down },
        };
        let w = Waiting::of(&c)?;
        match i {
            Input::MouseAbs { .. } => {
                if let Some(
                    last @ Waiting::One {
                        ty: cmd::MOUSE_ABS, ..
                    },
                ) = self.queue.back_mut()
                {
                    *last = w;
                    return Ok(());
                }
                self.push(w)
            }
            Input::Button { button, down } => {
                let bit = 1u8.checked_shl(u32::from(button)).unwrap_or(0);
                if (self.buttons & bit != 0) == down {
                    return Ok(());
                }
                self.push(w)?;
                if down {
                    self.buttons |= bit;
                } else {
                    self.buttons &= !bit;
                }
                Ok(())
            }
            Input::Key { code, down } => {
                if self.keys.contains(&code) == down {
                    return Ok(());
                }
                self.push(w)?;
                if down {
                    self.keys.push(code);
                } else {
                    self.keys.retain(|&k| k != code);
                    if !self.modifier_down() {
                        // The texts held for the modifiers go right after
                        // the release of the last one.
                        while let Some(t) = self.held.pop_front() {
                            self.queue_text(t);
                        }
                    }
                }
                Ok(())
            }
            Input::MouseRel { .. } | Input::Scroll { .. } => self.push(w),
        }
    }

    fn queue_text(&mut self, t: SecretText) {
        let cost = text_cost(t.len());
        self.queue.push_back(Waiting::Text {
            bytes: t,
            at: 0,
            cost,
        });
    }

    /// A text of the person: filtered with the Unicode tables (characters
    /// that close and those not assigned removed), cut into texts of at most
    /// 4096 bytes, sent when no modifier is down towards T. A text left
    /// empty sends nothing. The same errors as `input`.
    pub fn text(&mut self, s: &str) -> Result<(), Error> {
        if !self.may_input() {
            return Err(Error::State);
        }
        let all = filter(s);
        let all = all.as_str();
        let mut parts: Vec<SecretText> = Vec::new();
        let mut at = 0usize;
        while at < all.len() {
            let mut end = at.saturating_add(TEXT_MAX).min(all.len());
            while end > at && !all.is_char_boundary(end) {
                end -= 1;
            }
            parts.push(SecretText::copy_of(all.get(at..end).ok_or(Error::State)?));
            at = end;
        }
        if self.waiting().saturating_add(parts.len()) > WAITING_MAX {
            return Err(Error::Full);
        }
        let hold = self.modifier_down();
        for p in parts {
            if hold {
                self.held.push_back(p);
            } else {
                self.queue_text(p);
            }
        }
        Ok(())
    }

    /// Drop the input commands waiting, the text being sent and the texts
    /// held; forget the keys and buttons down (T releases them).
    fn drop_input(&mut self) {
        for w in &mut self.queue {
            if w.input()
                && let Waiting::One { body, .. } = w
            {
                body.zeroize();
            }
        }
        self.queue.retain(|w| !w.input());
        self.held.clear();
        self.keys.as_mut_slice().zeroize();
        self.keys.clear();
        self.buttons = 0;
    }

    /// `RELEASE_ALL`, in any state (focus lost, view closed): the input
    /// commands waiting and the rest of a text are not sent.
    pub fn release_all(&mut self) -> Result<(), Error> {
        if self.stopped {
            return Err(Error::State);
        }
        self.drop_input();
        if self
            .queue
            .back()
            .is_some_and(|w| w.ty() == cmd::RELEASE_ALL)
        {
            return Ok(());
        }
        let w = Waiting::of(&Command::ReleaseAll)?;
        self.push(w)
    }

    /// `VIDEO_WANTED`, in any state. With 0 no input commands until a 1, and
    /// in state 1 a `RELEASE_ALL` before it.
    pub fn video_wanted(&mut self, on: bool) -> Result<(), Error> {
        if self.stopped {
            return Err(Error::State);
        }
        if !on && self.state == 1 {
            self.release_all()?;
        }
        let w = Waiting::of(&Command::VideoWanted(on))?;
        self.push(w)?;
        self.video_off = !on;
        Ok(())
    }

    /// The video is behind or stopped: in state 1 one
    /// `RELEASE_ALL`, then no input commands until it is not.
    pub fn set_paused(&mut self, paused: bool) -> Result<(), Error> {
        if paused && !self.paused && self.state == 1 {
            self.release_all()?;
        }
        self.paused = paused;
        Ok(())
    }

    pub(crate) fn view_opened(&mut self) {
        self.view_open = true;
    }

    /// The session ended: nothing more.
    pub(crate) fn stop(&mut self) {
        self.stopped = true;
        self.request_due = false;
        self.release_due = false;
        self.ack_due = None;
        self.code = None;
        self.queue.clear();
        self.held.clear();
    }

    /// A `CONTROL_STATE` of T, at the raw instant `now`. `Err` is BYE 4.
    pub(crate) fn on_state(&mut self, s: u8, e: u16, now: u64) -> Result<(), ()> {
        if self.epoch.checked_add(1) != Some(e) {
            return Err(());
        }
        // A 6 is taken only in state 1, so a last state 6 is one that came
        // in state 1: the resume.
        match s {
            1 if !(self.control && (self.asked || self.state == 6)) => return Err(()),
            6 if self.state != 1 => return Err(()),
            _ => {}
        }
        if s != 6 {
            if self.asked {
                self.answered_at = Some(now);
            }
            self.asked = false;
            self.code = None;
        }
        if s != 1 && s != 6 {
            self.releasing = false;
        }
        self.state = s;
        self.epoch = e;
        self.ack_due = Some(e);
        self.drop_input();
        if s == 1 {
            // After the ACK, before any command (section 30.1).
            let w = Waiting::of(&Command::ReleaseAll).map_err(|_| ())?;
            self.queue.push_front(w);
        }
        Ok(())
    }

    /// Before each record that R fills: the 8 tokens (section 33.9).
    pub(crate) fn begin_record(&mut self) {
        self.tokens = self
            .tokens
            .saturating_add(R_TOKENS_PER_RECORD)
            .min(R_TOKENS);
    }

    /// `CONTROL_ACK`, at its place in the record.
    pub(crate) fn put_ack(&mut self, w: &mut RecordWriter) -> Result<(), Error> {
        if let Some(e) = self.ack_due {
            let f = Frame::ControlAck(e);
            if wfss_wire::ctl::wire_len(&f) <= w.free() {
                w.push(&f)?;
                self.ack_due = None;
            }
        }
        Ok(())
    }

    /// `CONTROL_RELEASE`, at its place in the record: only while it still
    /// has something to release.
    pub(crate) fn put_release(&mut self, w: &mut RecordWriter) -> Result<(), Error> {
        if !self.release_due {
            return Ok(());
        }
        if !(matches!(self.state, 1 | 6) || self.asked) {
            self.release_due = false;
            return Ok(());
        }
        let f = Frame::ControlRelease;
        if wfss_wire::ctl::wire_len(&f) <= w.free() {
            w.push(&f)?;
            self.release_due = false;
            self.releasing = true;
        }
        Ok(())
    }

    /// `CONTROL_REQUEST`, at its place in the record, at the raw instant
    /// `now`: only if the rules still allow it; its code from the epoch of
    /// the last state seen.
    pub(crate) fn put_request(&mut self, w: &mut RecordWriter, now: u64) -> Result<(), Error> {
        if !self.request_due {
            return Ok(());
        }
        if !self.may_request(now) {
            if self.stopped || !self.control || matches!(self.state, 1 | 6) {
                self.request_due = false;
            }
            return Ok(());
        }
        let f = Frame::ControlRequest;
        if wfss_wire::ctl::wire_len(&f) <= w.free() {
            let code = request_code(self.k_code.expose(), self.epoch)?;
            w.push(&f)?;
            self.request_due = false;
            self.asked = true;
            self.code = Some(code);
        }
        Ok(())
    }

    /// The commands, last in the record, while they fit and the bucket has
    /// their tokens.
    pub(crate) fn put_commands(&mut self, w: &mut RecordWriter) -> Result<(), Error> {
        while let Some(front) = self.queue.front_mut() {
            match front {
                Waiting::One { ty, body, len } => {
                    let b = body.get(..usize::from(*len)).ok_or(Error::State)?;
                    let f = Frame::Command { ty: *ty, body: b };
                    if self.tokens == 0 || wfss_wire::ctl::wire_len(&f) > w.free() {
                        break;
                    }
                    w.push(&f)?;
                    self.tokens -= 1;
                    // The slot of the ring keeps no command once it leaves.
                    body.zeroize();
                    self.queue.pop_front();
                }
                Waiting::Text { bytes, at, cost } => {
                    let text = bytes.as_str();
                    let end = cut(text, *at);
                    let last = end == text.len();
                    if last && self.tokens < *cost {
                        break;
                    }
                    let piece = text.get(*at..end).ok_or(Error::State)?;
                    let mut out = Zeroizing::new([0u8; COMMAND_MAX]);
                    let n = Command::Text { last, piece }.write(&mut out)?;
                    let f = Frame::Command {
                        ty: cmd::TEXT,
                        body: out.get(..n).ok_or(Error::State)?,
                    };
                    if wfss_wire::ctl::wire_len(&f) > w.free() {
                        break;
                    }
                    w.push(&f)?;
                    *at = end;
                    if last {
                        self.tokens = self.tokens.saturating_sub(*cost);
                        self.queue.pop_front();
                    }
                }
            }
        }
        Ok(())
    }
}
