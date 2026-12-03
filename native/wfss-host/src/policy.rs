// The choices that the specification leaves to the application of T, kept
// apart from the plumbing: the decision of step 8 (section 8.7, part 2),
// the values of the encoder for all the viewers (section 26, through
// wfss_core::encoder), the rate control fed by the REPORTs (section 25.5),
// the audio parameters (section 19.5), the padding of an Opus packet to
// the exact size of its epoch, and the level of the parameter sets (24.6).
//
// Copyright (c) 2026 Marco Morosi
// SPDX-License-Identifier: EUPL-1.2

use std::collections::{BTreeMap, BTreeSet};

use wfss_core::encoder;
use wfss_core::ingress::Admission;
use wfss_wire::ctl::{AudioParams, Config};
use wfss_wire::hs::{Audio, Flows, InitPayload, Outcome, RespPayload, Session};
use wfss_wire::media::Report;

/// The largest datagram of T, bytes.
pub const T_MAX_DATAGRAM: u16 = 1400;

/// The audio of T: Opus at 48 kHz, stereo, 20 ms, 128 kbit/s when it fits.
pub const AUDIO_BITRATES: [u32; 6] = [64_000, 96_000, 128_000, 160_000, 192_000, 256_000];
pub const AUDIO_DEFAULT_BPS: u32 = 128_000;

/// A of a unicast audio datagram (section 8.7).
#[must_use]
pub fn audio_a(bitrate: u32, frame_ms: u8) -> u16 {
    u16::try_from(bitrate * u32::from(frame_ms) / 8000 + 56).unwrap_or(u16::MAX)
}

/// A of a group audio datagram (section 19.5).
#[must_use]
pub fn audio_a_group(bitrate: u32, frame_ms: u8) -> u16 {
    u16::try_from(bitrate * u32::from(frame_ms) / 8000 + 188).unwrap_or(u16::MAX)
}

/// The highest audio parameters whose A fits in `max_datagram`.
#[must_use]
pub fn audio_for(epoch: u8, max_datagram: u16) -> AudioParams {
    let mut bitrate = AUDIO_BITRATES[0];
    for b in AUDIO_BITRATES {
        if b <= AUDIO_DEFAULT_BPS && audio_a(b, 20) <= max_datagram {
            bitrate = b;
        }
    }
    AudioParams {
        epoch,
        channels: 2,
        frame_ms: 20,
        bitrate,
        a: audio_a(bitrate, 20),
        a_group: audio_a_group(bitrate, 20),
    }
}

/// What T can do now, from the application (the capture and the desktop).
#[derive(Clone, Copy, Debug)]
#[allow(clippy::struct_excessive_bools)]
pub struct Caps {
    /// Native size of the shared monitors.
    pub native: (u16, u16),
    /// Highest fps of T (the rate of the monitors, at most 144).
    pub max_fps: u16,
    /// Highest video bitrate of T, bit/s.
    pub max_bps: u64,
    /// The video can be captured.
    pub video: bool,
    /// The audio can be captured.
    pub audio: bool,
    /// This desktop offers remote control (RemoteDesktop, section 38).
    pub control: bool,
    /// Condition 3 (the whole desktop shared).
    pub whole_desktop: bool,
    /// Condition 4 (the lock signal known and proved).
    pub lock_signal: bool,
}

impl Default for Caps {
    fn default() -> Self {
        Self {
            native: (1920, 1080),
            max_fps: 60,
            max_bps: 20_000_000,
            video: false,
            audio: false,
            control: false,
            whole_desktop: false,
            lock_signal: false,
        }
    }
}

/// A copy of an Init payload (the type of the bundle erases itself and
/// has no Clone).
#[must_use]
pub fn copy_init(p: &InitPayload) -> InitPayload {
    InitPayload {
        flows: p.flows,
        h265: p.h265,
        max_width: p.max_width,
        max_height: p.max_height,
        max_fps: p.max_fps,
        max_datagram: p.max_datagram,
        media_index: p.media_index,
        media_port: p.media_port,
        multicast: p.multicast,
        confirmation: p.confirmation,
    }
}

/// A copy of a Resp payload.
#[must_use]
pub fn copy_resp(p: &RespPayload) -> RespPayload {
    RespPayload {
        outcome: p.outcome,
        session: p.session,
        confirmation: p.confirmation,
        t_max: p.t_max,
    }
}

/// What the decision of step 8 knows of a pair.
#[derive(Clone, Copy, Debug, Default)]
pub struct PairView {
    pub pair: u32,
    /// Screen permission: 0 never, 1 ask, 2 always.
    pub screen: u8,
    /// Control permission: 0 never, 1 ask.
    pub control: u8,
    pub guest: bool,
    /// A guest that has had its confirmed session.
    pub guest_used: bool,
    /// In the pause after a no.
    pub paused: bool,
    /// A question of this pair is already in the queue.
    pub asking: bool,
}

/// The decision of step 8, made on a snapshot of the state of T.
pub struct Admit<'a> {
    pub chains: &'a [PairView],
    pub sharing: bool,
    pub viewers: usize,
    pub max_viewers: usize,
    pub grant: bool,
    pub caps: Caps,
    pub audio: Option<AudioParams>,
    pub used_indices: BTreeSet<u32>,
    /// The decisions made, by chain: the Init and the Resp.
    pub made: BTreeMap<usize, (InitPayload, RespPayload)>,
}

impl Admit<'_> {
    fn index(&mut self) -> u32 {
        loop {
            let mut b = [0u8; 4];
            if crate::sys::random(&mut b).is_err() {
                return 0;
            }
            let v = u32::from_be_bytes(b);
            if v != 0 && !self.used_indices.contains(&v) {
                self.used_indices.insert(v);
                return v;
            }
        }
    }

    fn refuse(outcome: Outcome) -> RespPayload {
        RespPayload {
            outcome,
            session: None,
            confirmation: [0; 16],
            t_max: 0,
        }
    }

    fn decide_inner(&mut self, chain: usize, guest: bool, asked: &InitPayload) -> RespPayload {
        let Some(p) = self.chains.get(chain).copied() else {
            return Self::refuse(Outcome::NotAllowed);
        };
        // The order of the outcomes: 2, 1, 3, then 4 or 0.
        let not_allowed = !self.sharing
            || p.paused
            || (guest && p.guest_used)
            || (!guest && p.screen == 0);
        if not_allowed {
            return Self::refuse(Outcome::NotAllowed);
        }
        if self.viewers >= self.max_viewers || self.grant || p.asking {
            return Self::refuse(Outcome::Busy);
        }
        let video = asked.flows.video && self.caps.video;
        let audio = asked.flows.audio && self.caps.audio;
        if !video && !audio {
            return Self::refuse(Outcome::NothingInCommon);
        }
        let control = video
            && asked.flows.control
            && !guest
            && self.caps.control
            && p.control >= 1
            && !(1..=9).contains(&asked.max_fps);
        let d = if video {
            asked.max_datagram.min(T_MAX_DATAGRAM)
        } else {
            0
        };
        let audio_params = if audio {
            let current = self
                .audio
                .unwrap_or_else(|| audio_for(0, asked.max_datagram));
            let a = if current.a <= asked.max_datagram {
                current
            } else {
                audio_for(current.epoch, asked.max_datagram)
            };
            Some(Audio {
                bitrate: a.bitrate,
                frame_ms: a.frame_ms,
                channels: a.channels,
                datagram: a.a,
            })
        } else {
            None
        };
        let waiting = !guest && p.screen == 1;
        let media_index = self.index();
        RespPayload {
            outcome: if waiting {
                Outcome::Waiting
            } else {
                Outcome::Accepted
            },
            session: Some(Session {
                flows: Flows {
                    video,
                    audio,
                    control,
                },
                codec: if video { 1 } else { 0 },
                multicast: false,
                video_datagram: d,
                media_index,
                audio: audio_params,
                local_addr: [0; 16],
                local_port: 0,
            }),
            confirmation: [0; 16],
            t_max: 0,
        }
    }
}

impl Admission for Admit<'_> {
    fn decide(&mut self, chain: usize, guest: bool, asked: &InitPayload) -> RespPayload {
        let r = self.decide_inner(chain, guest, asked);
        self.made.insert(chain, (copy_init(asked), copy_resp(&r)));
        r
    }
}

/// The maxima of one admitted viewer (its Init and its PREFS).
#[derive(Clone, Copy, Debug)]
pub struct Maxima {
    pub width: u16,
    pub height: u16,
    pub fps: u16,
    pub bps: u64,
}

/// The values of the encoder for the viewers that count (section 26).
#[must_use]
pub fn encoder_values(caps: &Caps, viewers: &[Maxima], configuration: u8) -> Option<(Config, u64)> {
    if viewers.is_empty() || !caps.video {
        return None;
    }
    let maxima: Vec<encoder::Size> = viewers.iter().map(|m| (m.width, m.height)).collect();
    let (w, h) = encoder::size(caps.native, &maxima);
    let fps_cap = viewers
        .iter()
        .map(|m| if m.fps == 0 { caps.max_fps } else { m.fps })
        .min()
        .unwrap_or(caps.max_fps);
    let fps = encoder::fps(fps_cap, caps.max_fps);
    let bps = viewers.iter().map(|m| m.bps).min().unwrap_or(caps.max_bps);
    let bitrate = encoder::bitrate(bps, caps.max_bps);
    Some((
        Config {
            configuration,
            codec: 1,
            width: w,
            height: h,
            rotation: 0,
            fps,
        },
        bitrate,
    ))
}

/// The rate control of one viewer: an estimate of the bandwidth from its
/// REPORTs, raised slowly while the path is clean and lowered at once on
/// loss or queueing (section 25.5 leaves the method to T).
#[derive(Clone, Copy, Debug)]
pub struct Rate {
    pub estimate: u64,
    pub loss_permille: u16,
    pub rtt_100us: u16,
}

impl Rate {
    #[must_use]
    pub fn new(start: u64) -> Self {
        Self {
            estimate: start,
            loss_permille: 0,
            rtt_100us: 0,
        }
    }

    /// A REPORT; returns the new estimate.
    pub fn report(&mut self, r: &Report, rtt_us: Option<u32>, max: u64) -> u64 {
        let total = u32::from(r.received) + u32::from(r.lost);
        let loss = if total == 0 {
            0
        } else {
            u32::from(r.lost) * 1000 / total
        };
        self.loss_permille = u16::try_from(loss.min(1000)).unwrap_or(1000);
        if let Some(us) = rtt_us {
            self.rtt_100us = u16::try_from(us / 100).unwrap_or(u16::MAX);
        }
        let interval = u64::from(r.interval.max(1));
        let received_bps = u64::from(r.bytes) * 8 * 1000 / interval;
        let queue_ms = u64::from(r.queue) / 10;
        if loss > 50 || queue_ms > 40 {
            let base = received_bps.max(100_000);
            self.estimate = (base * 85 / 100).min(self.estimate).max(100_000);
        } else if loss < 20 && queue_ms < 15 {
            self.estimate = (self.estimate + self.estimate / 20 + 25_000).min(max);
        }
        self.estimate
    }
}

/// An Opus packet of one frame brought to exactly `target` bytes with the
/// padding of RFC 6716 (code 3, one frame, the padding flag): the length
/// of an AUDIO is fixed by its epoch (section 25.1). `None` if the packet
/// is longer, or not a packet of one frame.
#[must_use]
pub fn opus_pad(packet: &[u8], target: usize) -> Option<Vec<u8>> {
    let (&toc, body) = packet.split_first()?;
    if packet.len() == target {
        return Some(packet.to_vec());
    }
    if packet.len() > target {
        return None;
    }
    // Only code 0 (one frame): code 3 with count 1 holds the same frame.
    if toc & 0x03 != 0 {
        return None;
    }
    let code3 = (toc & !0x03) | 0x03;
    let f = body.len();
    if target == f + 2 {
        // Code 3, one frame, no padding.
        let mut out = Vec::with_capacity(target);
        out.extend_from_slice(&[code3, 0x01]);
        out.extend_from_slice(body);
        return Some(out);
    }
    // TOC, the count byte (padding flag, one frame), L bytes of padding
    // length, the frame, P zero bytes: P = 254 (L - 1) + v, so that
    // target = 3 + f + 255 (L - 1) + v.
    let r = target.checked_sub(3 + f)?;
    let ones = r / 255;
    let v = u8::try_from(r % 255).ok()?;
    let pad = 254 * ones + usize::from(v);
    let mut out = Vec::with_capacity(target);
    out.extend_from_slice(&[code3, 0x41]);
    out.extend(std::iter::repeat_n(255u8, ones));
    out.push(v);
    out.extend_from_slice(body);
    out.extend(std::iter::repeat_n(0u8, pad));
    (out.len() == target).then_some(out)
}

/// Positions of the bytes of `nal` (header included) in its RBSP: the
/// emulation prevention bytes removed.
fn rbsp_index(nal: &[u8], rbsp_pos: usize) -> Option<usize> {
    let mut zeros = 0usize;
    let mut r = 0usize;
    for (i, &b) in nal.iter().enumerate() {
        if zeros >= 2 && b == 0x03 {
            zeros = 0;
            continue;
        }
        if r == rbsp_pos {
            return Some(i);
        }
        r += 1;
        zeros = if b == 0 { zeros + 1 } else { 0 };
    }
    None
}

/// The NAL units of an Annex B stream: (start, end) of each, start codes
/// excluded.
fn nal_units(s: &[u8]) -> Vec<(usize, usize)> {
    let mut starts = Vec::new();
    let mut i = 0usize;
    while i + 3 <= s.len() {
        if s[i] == 0 && s[i + 1] == 0 && s[i + 2] == 1 {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut out = Vec::new();
    for (k, &st) in starts.iter().enumerate() {
        let mut end = starts.get(k + 1).map_or(s.len(), |&n| n - 3);
        while end > st && s[end - 1] == 0 {
            end -= 1;
        }
        out.push((st, end));
    }
    out
}

/// Write `level` into the parameter sets of a keyframe in Annex B (H.264
/// SPS; H.265 VPS and SPS): the encoders of the systems do not always take
/// the level they are given, and R refuses a level above the one that the
/// sizes and the fps need (24.6).
pub fn set_level(codec: u8, au: &mut [u8], level: u8) {
    for (st, end) in nal_units(au) {
        let Some(nal) = au.get_mut(st..end) else {
            continue;
        };
        let Some(&h0) = nal.first() else {
            continue;
        };
        let pos = if codec == 2 {
            match (h0 >> 1) & 0x3F {
                // VPS: header 2, 4 bytes, then profile_tier_level: 1 + 4 + 6.
                32 => Some(2 + 4 + 11),
                // SPS: header 2, 1 byte, then profile_tier_level.
                33 => Some(2 + 1 + 11),
                _ => None,
            }
        } else if h0 & 0x1F == 7 {
            // SPS: header 1, profile_idc, constraint flags, level_idc.
            Some(3)
        } else {
            None
        };
        if let Some(p) = pos
            && let Some(i) = rbsp_index(nal, p)
            && let Some(b) = nal.get_mut(i)
            && level != 0
            && *b > level
        {
            *b = level;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pad_sizes() {
        let pkt = [0x78u8, 1, 2, 3, 4, 5];
        for target in [6usize, 7, 8, 9, 100, 264, 265, 266, 320, 600] {
            let p = opus_pad(&pkt, target).expect("pads");
            assert_eq!(p.len(), target);
            if target > 7 {
                assert_eq!(p[0] & 3, 3);
                assert_eq!(p[1], 0x41);
                // The padding length, read back as RFC 6716 3.2.5 reads it.
                let mut i = 2;
                let mut pad = 0usize;
                loop {
                    let b = usize::from(p[i]);
                    i += 1;
                    if b == 255 {
                        pad += 254;
                    } else {
                        pad += b;
                        break;
                    }
                }
                assert_eq!(&p[i..i + 5], &pkt[1..]);
                assert_eq!(target - i - 5, pad);
            }
        }
        assert!(opus_pad(&pkt, 5).is_none());
    }

    #[test]
    fn audio_fits() {
        let a = audio_for(0, 1400);
        assert_eq!(a.bitrate, 128_000);
        assert_eq!(a.a, 376);
        assert_eq!(a.a_group, 508);
    }
}
