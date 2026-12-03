// The media machine of R (crate::media_r) against a T written by the
// stream of choices: datagrams sealed with the key of the session
// (so past the tag) carrying fragments of frames with lengths, flags,
// configurations and numbers picked by the stream, or plaintexts taken from
// the stream; AUDIO of epochs announced or not; CONFIG, AUDIO_PARAMS, the
// RTT, what the decoder takes, its errors; datagrams with a wrong size or a
// wrong tag; time by steps. Properties of every run:
//
//   M-1  at most 256 incomplete frames and 64,000,000 bytes counted for
//        their L;
//   M-2  at most 180 frames and 64,000,000 bytes waiting for the decoder,
//        counted against what the decoder took;
//   M-3  every datagram of R opens with the key of R and parses as a
//        datagram towards T;
//   M-4  the frames go to the decoder in increasing order of their
//        numbers, each once, each of the configuration in force, each a
//        keyframe or after one;
//   M-5  after BYE 4 or the firewall, nothing more;
//   M-6  no panic, whatever arrives;
//   M-7  every frame given to the decoder passes the checks of 24.5
//        (section 24.6), read again here: the frames of T are valid H.264
//        for its CONFIG, and one in 32 is not (an SEI, a parameter set
//        out of place, bytes that are no stream), which R must refuse.
//
// Behind the feature `fuzz-api` (and in the tests of the crate).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Fuzz entry point of the media machine of R. Not part of the API of the
//! protocol.

use alloc::collections::VecDeque;
use alloc::vec;
use alloc::vec::Vec;

use wfss_wire::ctl::{AudioParams, Config};
use wfss_wire::media::{self, Audio, VideoHead, flags};
use wfss_wire::video::{self, Expect, InForce};
use wfss_wire::video_build::{self, Shape};

use crate::consts::{R_INCOMPLETE_BYTES, R_INCOMPLETE_FRAMES, R_WAITING_BYTES, R_WAITING_FRAMES};
use crate::datagram::{UnicastRx, UnicastTx};
use crate::fuzz::Choices;
use crate::media_r::{Action, Event, MediaRx, RxParams};

const STEPS: usize = 500;
const D: u16 = 700;
const F: usize = 700 - 58;
const T2R: [u8; 32] = [0x31; 32];
const R2T: [u8; 32] = [0x32; 32];

/// What a run reached, for the coverage check of the unit test.
#[derive(Clone, Copy, Debug, Default)]
pub struct MediaReached {
    /// Frames given to the decoder.
    pub frames: u32,
    /// Audio frames given.
    pub audio: u32,
    /// Datagrams of R.
    pub sent: u32,
    /// NACKs of R.
    pub nacks: u32,
    /// RECOVERs of R.
    pub recovers: u32,
    /// The run ended with BYE 4.
    pub bye4: bool,
    /// Frames made not to pass the checks before the decoder.
    pub bad: u32,
}

/// A frame that T sent, kept for its retransmissions.
struct Sent {
    head: VideoHead,
    data: Vec<u8>,
}

struct Run<'a> {
    ch: Choices<'a>,
    r: MediaRx,
    tx: UnicastTx,
    rx: UnicastRx,
    now: u64,
    // What R was told and gave.
    config: Option<u8>,
    waiting: VecDeque<usize>,
    last_frame: Option<u32>,
    keyed: Option<u8>,
    /// What the last keyframe given sets, for M-7.
    in_force: Option<InForce>,
    ended: bool,
    reached: MediaReached,
    // The T of the run.
    slow_decoder: bool,
    next_frame: u32,
    t_config: u8,
    t_keyed: bool,
    config_late: Option<Config>,
    epoch: Option<u8>,
    sent: VecDeque<Sent>,
    queue: Vec<Vec<u8>>,
}

fn config_of(n: u8) -> Config {
    Config {
        configuration: n,
        codec: 1,
        width: 640,
        height: 480,
        rotation: 0,
        fps: 30,
    }
}

impl<'a> Run<'a> {
    fn new(data: &'a [u8]) -> Self {
        let mut ch = Choices { data, at: 0 };
        let waiting = ch.below(4) == 0;
        let slow_decoder = ch.below(3) == 0;
        let p = RxParams {
            d: D,
            resp_a: 216,
            waiting,
            own_index: 5,
            peer_index: 6,
            origin: 77,
            can_join: false,
        };
        let r = MediaRx::new(p, &T2R, &R2T, 0);
        let mut run = Self {
            ch,
            r,
            tx: UnicastTx::new(&T2R, 5),
            rx: UnicastRx::new(&R2T, 6),
            now: 0,
            config: None,
            waiting: VecDeque::new(),
            last_frame: None,
            keyed: None,
            in_force: None,
            ended: false,
            reached: MediaReached::default(),
            slow_decoder,
            next_frame: 1,
            t_config: 1,
            t_keyed: false,
            config_late: None,
            epoch: None,
            sent: VecDeque::new(),
            queue: Vec::new(),
        };
        run.handle(Event::Config(config_of(1)));
        run
    }

    fn b8(&mut self, n: u8) -> u8 {
        self.ch.byte() % n.max(1)
    }

    fn acts(&mut self, out: Vec<Action>) {
        for a in out {
            assert!(
                !self.ended || matches!(a, Action::Wake { .. }),
                "M-5: an action after the end"
            );
            match a {
                Action::Send(dg) => {
                    let mut pt = [0u8; media::TO_T_PLAIN];
                    let ok =
                        self.rx.open(&dg[..], &mut pt).is_ok() && media::parse_to_t(&pt).is_ok();
                    assert!(ok, "M-3: a datagram of R");
                    self.reached.sent += 1;
                    match media::parse_to_t(&pt).map(|x| x.1) {
                        Ok(media::ToT::Nack(_)) => self.reached.nacks += 1,
                        Ok(media::ToT::Recover(_)) => self.reached.recovers += 1,
                        _ => {}
                    }
                }
                Action::Frame(f) => {
                    let n = f.head.frame;
                    assert!(
                        self.last_frame.is_none_or(|l| n > l),
                        "M-4: frames in increasing order, each once"
                    );
                    assert_eq!(
                        Some(f.head.config),
                        self.config,
                        "M-4: the configuration in force"
                    );
                    let key = f.head.flags & flags::KEYFRAME != 0;
                    assert!(
                        key || self.keyed == Some(f.head.config),
                        "M-4: a keyframe first, in every configuration"
                    );
                    let e = Expect {
                        codec: 1,
                        width: 640,
                        height: 480,
                        fps: 30,
                    };
                    let droppable = f.head.flags & flags::DROPPABLE != 0;
                    let checked = if key {
                        f.data
                            .get(6..)
                            .map(|au| video::check_keyframe(&e, au))
                            .and_then(Result::ok)
                            .inspect(|x| self.in_force = Some(*x))
                            .is_some()
                    } else {
                        self.in_force
                            .is_some_and(|x| video::check_frame(&e, &x, droppable, &f.data).is_ok())
                    };
                    assert!(checked, "M-7: a frame to the decoder that fails 24.5");
                    if key {
                        self.keyed = Some(f.head.config);
                    }
                    self.last_frame = Some(n);
                    self.waiting.push_back(f.data.len());
                    self.reached.frames += 1;
                }
                Action::Audio(_) => self.reached.audio += 1,
                Action::Bye4 => {
                    self.ended = true;
                    self.reached.bye4 = true;
                }
                Action::Firewall => self.ended = true,
                Action::GroupAck { .. }
                | Action::JoinGroup(_)
                | Action::LeaveGroup
                | Action::AudioAck(_)
                | Action::Wake { .. } => {}
            }
        }
        let (count, bytes) = self.r.incomplete();
        assert!(
            count <= R_INCOMPLETE_FRAMES && bytes <= R_INCOMPLETE_BYTES,
            "M-1: the incomplete frames"
        );
        let (frames, bytes) = self.r.waiting();
        assert!(
            frames <= R_WAITING_FRAMES && bytes <= R_WAITING_BYTES,
            "M-2: the frames waiting"
        );
        let (held, held_bytes) = self.r.held();
        assert_eq!(
            frames,
            self.waiting.len() + held,
            "M-2: the count of the frames waiting"
        );
        let given: usize = self.waiting.iter().sum();
        assert_eq!(bytes, given + held_bytes, "M-2: the bytes waiting");
    }

    fn handle(&mut self, ev: Event<'_>) {
        if let Event::Config(c) = ev {
            self.config = Some(c.configuration);
        }
        let out = self.r.handle(self.now, &ev);
        self.acts(out);
    }

    fn seal(&mut self, pt: &[u8]) -> Vec<u8> {
        let mut dg = vec![0u8; pt.len() + 32];
        let _ = self.tx.seal(pt, &mut dg);
        dg
    }

    fn video(&mut self, h: &VideoHead, data: &[u8], k: usize) -> Option<Vec<u8>> {
        let chunk = data.get(k * F..((k + 1) * F).min(data.len()))?;
        let h = VideoHead {
            fragment: u16::try_from(k).ok()?,
            ..*h
        };
        let mut pt = vec![0u8; usize::from(D) - 32];
        media::encode_video(1, &h, chunk, F, &mut pt).ok()?;
        Some(self.seal(&pt))
    }

    fn push(&mut self, dg: Vec<u8>) {
        if self.queue.len() >= 64 {
            self.queue.remove(0);
        }
        self.queue.push(dg);
    }

    /// T makes its next frame and queues its fragments.
    fn new_frame(&mut self) {
        let keyframe = !self.t_keyed || self.b8(10) == 0;
        let fl = if keyframe {
            flags::KEYFRAME
        } else if self.b8(3) == 0 {
            flags::DROPPABLE
        } else {
            0
        };
        let huge = self.b8(24) == 0;
        let len = if huge {
            F * (1000 + usize::from(self.ch.byte()) * 28)
        } else {
            1 + usize::from(self.ch.byte()) * (1 + usize::from(self.b8(8)))
        };
        let len = len.max(if keyframe { 64 } else { 8 });
        let data = self.frame_bytes(keyframe, fl & flags::DROPPABLE != 0, len.min(F * 8));
        let head = VideoHead {
            config: self.t_config,
            flags: fl,
            frame: self.next_frame,
            fragment: 0,
            len: u32::try_from(len).unwrap_or(0),
            capture: u64::from(self.next_frame) * 33_333,
        };
        self.next_frame = self.next_frame.wrapping_add(1 + u32::from(self.b8(8) == 0));
        self.t_keyed = true;
        // A huge frame: only its first fragments are sent (and lost).
        let count = len.div_ceil(F).min(8);
        for k in 0..count {
            if let Some(dg) = self.video(&head, &data, k) {
                self.push(dg);
            }
        }
        if self.sent.len() >= 8 {
            self.sent.pop_front();
        }
        self.sent.push_back(Sent { head, data });
    }

    fn deliver_one(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        let i = usize::from(self.ch.byte()) % self.queue.len();
        let dg = self.queue.swap_remove(i);
        // One in twelve is lost.
        if self.b8(12) != 0 {
            self.handle(Event::Datagram(&dg));
        }
    }

    fn retransmit(&mut self) {
        if self.sent.is_empty() {
            return;
        }
        let i = usize::from(self.ch.byte()) % self.sent.len();
        let k = usize::from(self.b8(8));
        let Some(s) = self.sent.get(i) else {
            return;
        };
        let head = VideoHead {
            flags: s.head.flags | flags::RETRANSMISSION,
            ..s.head
        };
        let data = s.data.clone();
        if let Some(dg) = self.video(&head, &data, k) {
            self.handle(Event::Datagram(&dg));
        }
    }

    fn audio(&mut self, epoch: u8, size: usize) {
        let opus = vec![1u8; size - 56];
        let mut pt = vec![0u8; size - 32];
        let a = Audio {
            epoch,
            position: 0,
            capture: 0,
            opus: &opus,
        };
        if media::encode_audio(1, &a, &mut pt).is_ok() {
            let dg = self.seal(&pt);
            self.push(dg);
        }
    }

    /// The bytes of a frame of `len` bytes for `config_of`: a valid stream,
    /// or, one time in 32, one that the checks before the decoder refuse.
    fn frame_bytes(&mut self, keyframe: bool, droppable: bool, len: usize) -> Vec<u8> {
        let shape = Shape {
            codec: 1,
            width: 640,
            height: 480,
            fps: 30,
            rotation: 0,
        };
        let mut v = vec![0u8; len];
        let n = video_build::frame(
            &mut v,
            &shape,
            keyframe,
            droppable,
            u64::from(self.next_frame),
            len,
        )
        .unwrap_or(0);
        v.truncate(n);
        if self.b8(32) == 0 {
            self.reached.bad += 1;
            match self.b8(3) {
                0 => v.extend_from_slice(&[0, 0, 0, 1, 0x06, 0x05, 0x01, 0x80]),
                1 if !keyframe => {
                    let mut ps = vec![0, 0, 0, 1];
                    let mut sps = [0u8; 64];
                    let k = video_build::Sps264::main(640, 480, 30).write(&mut sps);
                    ps.extend_from_slice(sps.get(..k).unwrap_or(&[]));
                    ps.extend_from_slice(&v);
                    v = ps;
                }
                _ => {
                    let from = if keyframe { 6 } else { 0 };
                    for b in v.iter_mut().skip(from) {
                        *b = u8::try_from(self.next_frame % 256).unwrap_or(0);
                    }
                }
            }
        }
        v
    }

    /// Something no honest T does: most of these close with BYE 4.
    fn breaker(&mut self) {
        match self.b8(4) {
            0 => {
                // A fragment of a frame sent, with another L.
                if let Some(s) = self.sent.back() {
                    let head = VideoHead {
                        len: s.head.len.wrapping_add(1),
                        ..s.head
                    };
                    let data = s.data.clone();
                    if let Some(dg) = self.video(&head, &data, 0) {
                        self.handle(Event::Datagram(&dg));
                    }
                }
            }
            1 => {
                let mut pt = vec![0u8; usize::from(D) - 32];
                for b in pt.iter_mut().take(40) {
                    *b = self.ch.byte();
                }
                let dg = self.seal(&pt);
                self.handle(Event::Datagram(&dg));
            }
            2 => {
                // A known epoch in a datagram of D bytes.
                if let Some(e) = self.epoch {
                    self.audio(e, usize::from(D));
                }
            }
            _ => {
                // A P-frame of a new configuration, before its keyframe.
                self.t_config = 1 + self.t_config % 3;
                self.handle(Event::Config(config_of(self.t_config)));
                self.t_keyed = true;
            }
        }
    }

    fn step(&mut self) {
        match self.b8(24) {
            0..=4 => {
                self.now += u64::from(self.b8(40));
                let out = self.r.poll(self.now);
                self.acts(out);
            }
            5..=7 => self.new_frame(),
            8..=12 => self.deliver_one(),
            13 => self.retransmit(),
            14 => {
                // A new configuration: its CONFIG now, or a little later.
                self.t_config = 1 + self.t_config % 3;
                self.t_keyed = false;
                let c = config_of(self.t_config);
                if self.b8(3) == 0 {
                    self.config_late = Some(c);
                } else {
                    self.handle(Event::Config(c));
                }
            }
            15 => {
                if let Some(c) = self.config_late.take() {
                    self.handle(Event::Config(c));
                }
            }
            16 => {
                let epoch = self.epoch.map_or(0, |e| e.wrapping_add(1));
                self.epoch = Some(epoch);
                let a = AudioParams {
                    epoch,
                    channels: 2,
                    frame_ms: 10,
                    bitrate: 128_000,
                    a: 216,
                    a_group: 348,
                };
                self.handle(Event::AudioParams(a));
            }
            17 => {
                // The current epoch, or one not announced yet.
                let e = self.epoch.map_or(0, |e| e.wrapping_add(self.b8(2)));
                self.audio(e, 216);
            }
            18 | 19 => {
                if (!self.slow_decoder || self.b8(8) == 0)
                    && let Some(bytes) = self.waiting.pop_front()
                {
                    self.handle(Event::Decoded(bytes));
                }
            }
            20 => {
                let rtt = u16::from(self.ch.byte());
                self.handle(Event::Rtt(rtt));
            }
            21 => match self.b8(3) {
                0 => self.handle(Event::DecoderError),
                1 => self.handle(Event::ViewOpen),
                _ => {
                    self.now += 700;
                    let out = self.r.poll(self.now);
                    self.acts(out);
                }
            },
            22 => {
                // A wrong size or a wrong tag: dropped before the AEAD.
                let mut dg = vec![0u8; usize::from(self.ch.byte()) * 6];
                dg.fill(self.ch.byte());
                self.handle(Event::Datagram(&dg));
            }
            _ => {
                if self.b8(16) == 0 {
                    self.breaker();
                } else {
                    self.deliver_one();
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
pub fn run(data: &[u8]) -> MediaReached {
    let mut r = Run::new(data);
    let mut steps = 0;
    while r.ch.left() && steps < STEPS && !r.ended {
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
pub fn media_r(data: &[u8]) {
    let _ = run(data);
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "test code")]
mod tests {
    use alloc::vec::Vec;

    use super::{MediaReached, run};
    use wfas3_sys::tp;

    fn stream(i: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut j = 0u32;
        let mut d = [0u8; 32];
        while out.len() < 1200 {
            let mut m = [0u8; 13];
            m[..5].copy_from_slice(b"media");
            m[5..9].copy_from_slice(&i.to_be_bytes());
            m[9..].copy_from_slice(&j.to_be_bytes());
            tp::sha256(&m, &mut d).unwrap();
            out.extend_from_slice(&d);
            j += 1;
        }
        out
    }

    #[test]
    fn deterministic_media_r_streams() {
        let mut all = MediaReached::default();
        let mut byes = 0;
        for i in 0..300 {
            let r = run(&stream(i));
            all.frames += r.frames;
            all.audio += r.audio;
            all.sent += r.sent;
            all.nacks += r.nacks;
            all.recovers += r.recovers;
            byes += u32::from(r.bye4);
            all.bad += r.bad;
        }
        assert!(all.frames > 1500 && all.audio > 1000, "{all:?}");
        assert!(all.nacks > 2000 && all.recovers > 1000, "{all:?}");
        assert!(byes > 40 && byes < 250, "{byes}");
        assert!(all.bad > 100, "{all:?}");
    }
}
