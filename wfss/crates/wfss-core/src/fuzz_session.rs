// The session machine (crate::session) against a peer written by the
// stream of choices: the peer holds the keys of the session and
// sends records with frames it picks (valid or not for the rules of part 3),
// plaintexts taken from the stream, records with a wrong tag, bytes cut
// anywhere; the application of the machine queues frames, sends its entry
// key, closes; the socket of the machine takes records or not; time moves
// by steps. Properties of every run:
//
//   S-1  every record the machine sends has the tag of its direction and
//        parses for it (order, lengths, limits, BYE alone): the machine
//        never sends what its peer would close for;
//   S-2  after its first record, at most one record per instant, and T puts
//        a PING in every record but the first and the one with BYE;
//   S-3  after `Action::Ended` nothing more: no record, no frame;
//   S-4  no panic, whatever the peer sends.
//
// Behind the feature `fuzz-api` (and in the tests of the crate), like
// crate::fuzz.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Fuzz entry point of the session machine. Not part of the API of the
//! protocol.

use alloc::vec::Vec;

use wfss_wire::ctl::{self, Dir, Frame, KeyBytes, PLAIN_LEN, RecordWriter};

use crate::Error;
use crate::fuzz::{Choices, Det};
use crate::keys::SessionKeys;
use crate::record::Channel;
use crate::session::{self, Action, Ctx, Event, Indices, Limits, Owned, Params, Role, Session};

const STEPS: usize = 400;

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

/// What a run reached, for the coverage check of the unit test.
#[derive(Clone, Copy, Debug, Default)]
pub struct SessionReached {
    /// Records the machine sent.
    pub sent: u32,
    /// Frames it gave to its application.
    pub frames: u32,
    /// It confirmed the session.
    pub confirmed: bool,
    /// It ended with a BYE it sent, with this reason.
    pub bye_sent: Option<u8>,
    /// It ended otherwise.
    pub ended: bool,
}

#[allow(
    clippy::struct_excessive_bools,
    reason = "independent flags of the simulation"
)]
struct Run<'a> {
    ch: Choices<'a>,
    role: Role,
    s: Session,
    rng: Det,
    idx: Idx,
    now: u64,
    writable: bool,
    /// The peer: its sending channel and its reading of the machine.
    tx: Channel,
    rx: Channel,
    last_ping: Option<[u8; 4]>,
    first_seen: bool,
    last_sent_at: Option<u64>,
    /// The period of the peer and the instant of its last record.
    peer_period: u64,
    peer_at: u64,
    /// The peer of this run breaks rules now and then.
    breaker: bool,
    /// The peer T sent `VIEW_STATE` 1 (or the session does not wait).
    view_open: bool,
    ended: bool,
    reached: SessionReached,
}

fn dir_of(role: Role) -> Dir {
    match role {
        Role::R => Dir::R,
        Role::T => Dir::T,
    }
}

impl<'a> Run<'a> {
    fn new(data: &'a [u8]) -> Result<Self, Error> {
        let mut ch = Choices { data, at: 0 };
        let role = if ch.below(2) == 0 { Role::R } else { Role::T };
        let control = ch.below(2) == 0;
        let waiting = ch.below(4) == 0;
        let guest = ch.below(4) == 0;
        let breaker = ch.below(4) == 0;
        let keys = SessionKeys::derive(&[0x5A; 32])?;
        let p = Params {
            role,
            control,
            waiting,
            guest,
            video: true,
            audio: ch.below(2) == 0,
            codec: 1,
            own_index: 3,
            peer_index: 4,
            limits: Limits {
                max_width: 1920,
                max_height: 1080,
                max_fps: 60,
                max_datagram: 1200,
                h265: false,
            },
        };
        let mut rng = Det::new(b"fuzz session")?;
        let mut idx = Idx(100);
        let mut cx = Ctx {
            rng: &mut rng,
            indices: &mut idx,
            raw: 0,
            writable: true,
        };
        let mut s = Session::new(p, &keys, &mut cx)?;
        let first = s.poll(&mut cx);
        let (tx, rx) = match role {
            Role::R => (keys.ctl_t2r(), keys.ctl_r2t()),
            Role::T => (keys.ctl_r2t(), keys.ctl_t2r()),
        };
        let mut run = Self {
            ch,
            role,
            s,
            rng,
            idx,
            now: 0,
            writable: true,
            tx: Channel::new(tx),
            rx: Channel::new(rx),
            last_ping: None,
            first_seen: false,
            last_sent_at: None,
            peer_period: if role == Role::T && control { 10 } else { 100 },
            peer_at: 0,
            breaker,
            view_open: !waiting,
            ended: false,
            reached: SessionReached::default(),
        };
        run.actions(first);
        Ok(run)
    }

    /// A choice in `0..n`.
    fn b8(&mut self, n: u8) -> u8 {
        self.ch.byte() % n.max(1)
    }

    fn call(&mut self, ev: Option<&Event<'_>>) {
        let mut cx = Ctx {
            rng: &mut self.rng,
            indices: &mut self.idx,
            raw: self.now,
            writable: self.writable,
        };
        let out = match ev {
            Some(e) => self.s.handle(&mut cx, e),
            None => self.s.poll(&mut cx),
        };
        self.actions(out);
    }

    fn actions(&mut self, out: Vec<Action>) {
        for a in out {
            match a {
                Action::Send(rec) => self.check_record(&rec),
                Action::Frame(_) | Action::RecordIn(_) => {
                    assert!(!self.ended, "S-3: a frame after the end");
                    self.reached.frames = self.reached.frames.saturating_add(1);
                }
                Action::Confirm { .. } => self.reached.confirmed = true,
                Action::Ended(e) => {
                    assert!(!self.ended, "S-3: two ends");
                    self.ended = true;
                    self.reached.ended = true;
                    if let session::End::ByeSent(r) = e {
                        self.reached.bye_sent = Some(r);
                    }
                }
                Action::Wake { .. }
                | Action::Bye6
                | Action::EntryKey(_)
                | Action::EntryKeyAck(_)
                | Action::Forget
                | Action::MediaKeys(_) => {}
            }
        }
    }

    fn check_record(&mut self, rec: &[u8; 256]) {
        assert!(!self.ended, "S-3: a record after the end");
        self.reached.sent = self.reached.sent.saturating_add(1);
        let pt = self.rx.open(rec);
        // A rekey of R changes the key of the machine: the peer of this
        // run never completes one, so every record must open.
        assert!(pt.is_ok(), "S-1: the tag of a record of the machine");
        let Ok(pt) = pt else {
            return;
        };
        let frames = ctl::parse(dir_of(self.role), &pt);
        assert!(
            frames.is_ok(),
            "S-1: a record of the machine that does not parse"
        );
        let Ok(frames) = frames else {
            return;
        };
        let frames: Vec<Frame<'_>> = frames.collect();
        let first = !self.first_seen;
        self.first_seen = true;
        if !first {
            assert!(
                self.last_sent_at != Some(self.now),
                "S-2: two records at one instant"
            );
            self.last_sent_at = Some(self.now);
        }
        let bye = frames.iter().any(|f| matches!(f, Frame::Bye(_)));
        if self.role == Role::T {
            let ping = frames.iter().find_map(|f| match *f {
                Frame::Ping(v) => Some(v),
                _ => None,
            });
            assert_eq!(ping.is_some(), !first && !bye, "S-2: the PINGs of T");
            if ping.is_some() {
                self.last_ping = ping;
            }
        } else {
            for f in &frames {
                if let Frame::Ping(v) = *f {
                    self.last_ping = Some(v);
                }
            }
        }
    }

    /// A frame of the peer, picked by the stream: mostly frames an honest
    /// peer sends, now and then one that breaks a rule of part 3.
    fn peer_frame(&mut self) -> Option<Frame<'static>> {
        const KEY: [u8; 32] = [0x33; 32];
        const GROUP: [u8; 100] = [0x44; 100];
        const PIECE: [u8; 220] = [0x55; 220];
        let peer_r = self.role == Role::T;
        let rare = self.breaker && self.b8(8) == 0;
        if rare {
            return Some(match self.b8(5) {
                0 => Frame::EntryKey(KeyBytes(&KEY)),
                1 => Frame::EntryKeyAck([self.ch.byte(); 8]),
                2 => Frame::RekeyPart {
                    phase: if peer_r { 1 } else { 2 },
                    piece: self.b8(7),
                    pieces: 6,
                    data: PIECE.get(..usize::from(self.b8(221)).max(1))?,
                },
                3 if peer_r => Frame::AudioAck(self.b8(4)),
                3 => Frame::Config(ctl::Config {
                    configuration: 1,
                    codec: 2,
                    width: 1280,
                    height: 720,
                    rotation: 0,
                    fps: 30,
                }),
                _ => return None,
            });
        }
        Some(match (self.b8(5), peer_r) {
            (0, true) => Frame::ControlAck(u16::from(self.ch.byte())),
            (1, true) => Frame::Command {
                ty: 0x07,
                body: &[],
            },
            (2, true) => Frame::ControlRequest,
            (3, true) => Frame::GroupAck {
                group: 1,
                epoch: u32::from(self.ch.byte()),
            },
            (_, true) => Frame::ControlRelease,
            (_, false) if !self.view_open => {
                let v = self.b8(2);
                self.view_open = v == 1;
                Frame::ViewState(v)
            }
            (0, false) => Frame::ViewState(1),
            (1, false) => Frame::Config(ctl::Config {
                configuration: self.ch.byte(),
                codec: 1,
                width: 1280,
                height: 720,
                rotation: 0,
                fps: 30,
            }),
            (2, false) => Frame::Path(self.b8(2)),
            (3, false) => Frame::Group(&GROUP),
            (_, false) => Frame::Clock {
                video: u64::from(self.ch.byte()),
                audio: 0,
            },
        })
    }

    /// A valid record of the peer: the PONG or PING the rules want (unless
    /// the stream says otherwise), then frames picked by the stream.
    fn peer_record(&mut self) -> Option<[u8; 256]> {
        let peer_dir = if self.role == Role::T { Dir::R } else { Dir::T };
        let mut w = RecordWriter::new(peer_dir);
        let honest = self.b8(8) != 0;
        if self.role == Role::T {
            if honest && let Some(v) = self.last_ping.take() {
                let _ = w.push(&Frame::Pong(v));
            }
        } else if honest {
            let v = [self.ch.byte(), self.ch.byte(), 0, 1];
            let _ = w.push(&Frame::Ping(v));
        }
        let n = self.b8(4);
        for _ in 0..n {
            if let Some(f) = self.peer_frame() {
                let _ = w.push(&f);
            }
        }
        if self.b8(255) == 0 {
            let mut w2 = RecordWriter::new(peer_dir);
            if self.b8(2) == 0 {
                let _ = w2.push(&Frame::Forget);
                let _ = w2.push(&Frame::Bye(8));
            } else {
                let _ = w2.push(&Frame::Bye(self.b8(8)));
            }
            w = w2;
        }
        let pt = w.finish().ok()?;
        self.tx.seal(&pt).ok()
    }

    /// Hand bytes to the machine, sometimes in two pieces.
    fn deliver(&mut self, rec: &[u8]) {
        let cut = usize::from(self.b8(4));
        if cut == 1 {
            let at = usize::from(self.ch.byte()).min(rec.len());
            let (a, b) = rec.split_at(at);
            self.call(Some(&Event::Bytes(a)));
            self.call(Some(&Event::Bytes(b)));
        } else {
            self.call(Some(&Event::Bytes(rec)));
        }
    }

    fn app(&mut self) {
        let own_t = self.role == Role::T;
        let f = match (self.b8(9), own_t) {
            (0, _) => {
                let _ = self.s.send_entry_key(&[9; 32]);
                return;
            }
            (1, _) if self.b8(4) == 0 => {
                let reason = self.b8(9);
                self.call(Some(&Event::Close(reason)));
                return;
            }
            (2, _) => {
                let mut h = [0u8; 8];
                h.fill(self.ch.byte());
                self.call(Some(&Event::EntryKeyWritten(h)));
                return;
            }
            (3, true) => Owned::ViewState(self.b8(3)),
            (4, true) => Owned::Config(ctl::Config {
                configuration: 1,
                codec: 1,
                width: 640,
                height: 480,
                rotation: 0,
                fps: 30,
            }),
            (5, true) => Owned::ControlState {
                state: 1,
                epoch: u16::from(self.ch.byte()),
            },
            (6, true) => Owned::AudioParams(ctl::AudioParams {
                epoch: self.b8(4),
                channels: 1,
                frame_ms: 10,
                bitrate: 64_000,
                a: 136,
                a_group: 268,
            }),
            (3..=8, false) => {
                // The control side of R (part 5): whatever the state, it
                // either takes the command or refuses it.
                let now = self.now;
                let pick = self.b8(9);
                let x = self.ch.byte();
                let len = usize::from(self.b8(250));
                if let Some(c) = self.s.control() {
                    let _ = match pick {
                        3 => c.input(crate::control_r::Input::MouseAbs {
                            x: u16::from(x),
                            y: 7,
                        }),
                        4 => c.text(&"a\u{e9}\u{202e}".repeat(len)),
                        5 => c.request(now),
                        6 => c.release(),
                        7 => c.release_all(),
                        8 => c.input(crate::control_r::Input::Key {
                            code: 0xE0 + u16::from(x % 8),
                            down: x.is_multiple_of(2),
                        }),
                        _ => c.video_wanted(x.is_multiple_of(2)),
                    };
                }
                return;
            }
            _ => Owned::Path(0),
        };
        let _ = self.s.queue(f);
    }

    fn step(&mut self) {
        // A raw plaintext, a wrong tag and a reset end most runs: rare.
        match self.b8(200) {
            0..=69 => {
                self.now = self.now.saturating_add(self.ch.below64(150));
                self.writable = self.b8(8) != 0;
                self.call(None);
            }
            70..=139 => {
                // Mostly at the rate of the peer; now and then a burst.
                let due = self.peer_at.saturating_add(self.peer_period);
                if self.now < due && self.b8(16) != 0 {
                    self.now = due;
                    self.call(None);
                }
                self.peer_at = self.now;
                if let Some(rec) = self.peer_record() {
                    self.deliver(&rec);
                }
            }
            140 => {
                let mut pt = [0u8; PLAIN_LEN];
                for b in &mut pt {
                    *b = self.ch.byte();
                }
                if let Ok(rec) = self.tx.seal(&pt) {
                    self.deliver(&rec);
                }
            }
            141 => {
                if let Some(mut rec) = self.peer_record() {
                    let at = usize::from(self.ch.byte());
                    if let Some(b) = rec.get_mut(at) {
                        *b ^= 1;
                    }
                    self.deliver(&rec);
                }
            }
            142..=181 => self.app(),
            _ => {
                if self.b8(64) == 0 {
                    self.call(Some(&Event::PeerClosed));
                } else {
                    self.now = self.now.saturating_add(1);
                    self.call(None);
                }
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
pub fn run(data: &[u8]) -> SessionReached {
    let r = Run::new(data);
    assert!(r.is_ok(), "the session is built");
    let Ok(mut r) = r else {
        return SessionReached::default();
    };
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
pub fn session(data: &[u8]) {
    let _ = run(data);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "test code")]
mod tests {

    use alloc::vec::Vec;

    use super::{SessionReached, run};
    use wfas3_sys::tp;

    fn stream(i: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut j = 0u32;
        let mut d = [0u8; 32];
        while out.len() < 600 {
            let mut m = [0u8; 15];
            m[..7].copy_from_slice(b"session");
            m[7..11].copy_from_slice(&i.to_be_bytes());
            m[11..].copy_from_slice(&j.to_be_bytes());
            tp::sha256(&m, &mut d).unwrap();
            out.extend_from_slice(&d);
            j += 1;
        }
        out
    }

    #[test]
    fn deterministic_session_streams() {
        let mut all = SessionReached::default();
        let mut confirmed = 0;
        let mut byes = [0u32; 9];
        for i in 0..400 {
            let r = run(&stream(i));
            all.sent += r.sent;
            all.frames += r.frames;
            confirmed += u32::from(r.confirmed);
            if let Some(b) = r.bye_sent {
                byes[usize::from(b)] += 1;
            }
        }
        assert!(all.sent > 1000 && all.frames > 100, "{all:?}");
        assert!(confirmed > 200, "{confirmed}");
        // BYE 4 (protocol errors) and BYE 5 (silence, echo) are reached,
        // and the closes the application asks.
        assert!(byes[4] > 20 && byes[5] > 5 && byes[0] > 5, "{byes:?}");
    }
}
