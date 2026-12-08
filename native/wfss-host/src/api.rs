// The messages between the application (Kotlin, through JNI) and the host:
// commands in, events out. Binary, big-endian, every message one byte of
// type and then its fields; the Kotlin side (WfssHost.kt) mirrors this
// file. Strings are UTF-8 with a u16 length.
//
// Copyright (c) 2026 Marco Morosi
// SPDX-License-Identifier: EUPL-1.2

/// A reader of a command; every read past the end fails.
pub struct Rd<'a> {
    b: &'a [u8],
    at: usize,
}

impl<'a> Rd<'a> {
    #[must_use]
    pub fn new(b: &'a [u8]) -> Self {
        Self { b, at: 0 }
    }

    pub fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.at.checked_add(n)?;
        let s = self.b.get(self.at..end)?;
        self.at = end;
        Some(s)
    }

    pub fn arr<const N: usize>(&mut self) -> Option<[u8; N]> {
        let s = self.bytes(N)?;
        let mut a = [0u8; N];
        a.copy_from_slice(s);
        Some(a)
    }

    pub fn u8(&mut self) -> Option<u8> {
        Some(self.arr::<1>()?[0])
    }

    pub fn bool(&mut self) -> Option<bool> {
        Some(self.u8()? != 0)
    }

    pub fn u16(&mut self) -> Option<u16> {
        Some(u16::from_be_bytes(self.arr()?))
    }

    pub fn u32(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.arr()?))
    }

    pub fn i32(&mut self) -> Option<i32> {
        Some(i32::from_be_bytes(self.arr()?))
    }

    pub fn u64(&mut self) -> Option<u64> {
        Some(u64::from_be_bytes(self.arr()?))
    }

    pub fn rest(&mut self) -> &'a [u8] {
        let s = self.b.get(self.at..).unwrap_or(&[]);
        self.at = self.b.len();
        s
    }

    pub fn str16(&mut self) -> Option<&'a [u8]> {
        let n = usize::from(self.u16()?);
        self.bytes(n)
    }
}

/// A writer of an event.
#[derive(Default)]
pub struct Wr(pub Vec<u8>);

impl Wr {
    #[must_use]
    pub fn new(ty: u8) -> Self {
        Self(vec![ty])
    }
    pub fn u8(mut self, v: u8) -> Self {
        self.0.push(v);
        self
    }
    pub fn bool(self, v: bool) -> Self {
        self.u8(u8::from(v))
    }
    pub fn u16(mut self, v: u16) -> Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn u32(mut self, v: u32) -> Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn i32(mut self, v: i32) -> Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn u64(mut self, v: u64) -> Self {
        self.0.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn bytes(mut self, v: &[u8]) -> Self {
        self.0.extend_from_slice(v);
        self
    }
    pub fn str16(self, v: &[u8]) -> Self {
        let n = v.len().min(usize::from(u16::MAX));
        let s = self.u16(u16::try_from(n).unwrap_or(u16::MAX));
        s.bytes(&v[..n])
    }
}

/// Commands.
pub mod cmd {
    pub const LINKS: u8 = 0x01;
    pub const NAME: u8 = 0x02;
    pub const CAPS: u8 = 0x03;
    pub const SHARING: u8 = 0x04;
    pub const SETTINGS: u8 = 0x05;
    pub const WINDOW_OPEN: u8 = 0x06;
    pub const WINDOW_CLOSE: u8 = 0x07;
    pub const PAIR_ANSWER: u8 = 0x08;
    pub const PAIR_CODE: u8 = 0x09;
    pub const PAIR_PIN: u8 = 0x0A;
    pub const PAIR_CONFIRM: u8 = 0x0B;
    pub const PAIR_CANCEL: u8 = 0x0C;
    pub const BEACONS: u8 = 0x0D;
    pub const WATCH: u8 = 0x0E;
    pub const STOP_WATCH: u8 = 0x0F;
    pub const RENAME: u8 = 0x10;
    pub const REMOVE: u8 = 0x11;
    pub const PERMISSION: u8 = 0x12;
    pub const ANSWER: u8 = 0x13;
    pub const CONTROL_YES: u8 = 0x14;
    pub const CONTROL_NO: u8 = 0x15;
    pub const CONTROL_REQUEST: u8 = 0x16;
    pub const CONTROL_RELEASE: u8 = 0x17;
    pub const INPUT: u8 = 0x18;
    pub const TEXT: u8 = 0x19;
    pub const KICK: u8 = 0x1A;
    pub const STOP_ALL: u8 = 0x1B;
    pub const PORTAL: u8 = 0x1C;
    pub const LOCKED: u8 = 0x1D;
    pub const GEOMETRY: u8 = 0x1E;
    pub const DECODED: u8 = 0x1F;
    pub const DECODER_ERROR: u8 = 0x20;
    pub const VIDEO_WANTED: u8 = 0x21;
    pub const REACCEPT: u8 = 0x22;
    pub const SWITCH: u8 = 0x23;
    pub const NETWORK_CHANGED: u8 = 0x24;
    pub const CONDITIONS_GONE: u8 = 0x25;
    pub const PAUSED: u8 = 0x26;
    pub const KEEP_PAIR: u8 = 0x27;
    /// Milliseconds since the last physical input of this device, not
    /// counting what WFSS injected: u32, `u32::MAX` when it cannot be told
    /// (section 28.1: then the device is in use).
    pub const IN_USE: u8 = 0x28;
    /// The switch of control without confirmation (section 6.7, bit 5),
    /// from a gesture of the person: bool. `cmd::SETTINGS` never changes it.
    pub const UNATTENDED: u8 = 0x29;
}

/// Input kinds of `cmd::INPUT`.
pub mod input {
    pub const MOUSE_ABS: u8 = 1;
    pub const MOUSE_REL: u8 = 2;
    pub const BUTTON: u8 = 3;
    pub const SCROLL: u8 = 4;
    pub const KEY: u8 = 5;
    pub const RELEASE_ALL: u8 = 6;
}

/// Events.
pub mod ev {
    pub const READY: u8 = 0x01;
    pub const PAIRS: u8 = 0x02;
    pub const WINDOW: u8 = 0x03;
    pub const WINDOW_CLOSED: u8 = 0x04;
    pub const BEACON: u8 = 0x05;
    pub const PAIR_CODE: u8 = 0x07;
    pub const PAIRED: u8 = 0x08;
    pub const PAIR_FAILED: u8 = 0x09;
    pub const QUESTION: u8 = 0x0A;
    pub const QUESTION_HIDE: u8 = 0x0B;
    pub const WATCH: u8 = 0x0C;
    pub const VIDEO_CONFIG: u8 = 0x0D;
    pub const VIDEO_FRAME: u8 = 0x0E;
    pub const AUDIO_PARAMS: u8 = 0x0F;
    pub const AUDIO_FRAME: u8 = 0x10;
    pub const CONTROL: u8 = 0x11;
    pub const VIEWERS: u8 = 0x12;
    pub const ENCODER: u8 = 0x13;
    pub const ENCODE: u8 = 0x14;
    pub const AUDIO_ENCODER: u8 = 0x15;
    pub const INJECT: u8 = 0x16;
    pub const PORTAL: u8 = 0x17;
    pub const ALARM: u8 = 0x18;
    pub const NOTICE: u8 = 0x19;
    pub const BITRATE: u8 = 0x1A;
    pub const STATE: u8 = 0x1B;
    pub const SHARING: u8 = 0x1C;
    pub const PAUSE: u8 = 0x1D;
    pub const FATAL: u8 = 0x1E;
    pub const FORGET_ASKED: u8 = 0x1F;
    /// The switch of control without confirmation: in force, and as it
    /// will be written (section 6.7, bit 5).
    pub const SWITCH: u8 = 0x20;
}

/// States of `ev::WATCH`.
pub mod watch {
    pub const LOOKING: u8 = 1;
    pub const RETRYING: u8 = 2;
    pub const ENDED: u8 = 3;
    pub const WAITING: u8 = 4;
    pub const OPEN: u8 = 5;
    pub const CLOSED: u8 = 6;
    pub const FIREWALL: u8 = 8;
    pub const THROUGH_ANOTHER: u8 = 9;
    pub const REFUSED_VIEW: u8 = 10;
}

/// Kinds of `ev::QUESTION`.
pub mod question {
    pub const SCREEN: u8 = 1;
    pub const GUEST: u8 = 2;
    pub const PAIRING: u8 = 3;
    pub const CONTROL: u8 = 4;
}

/// Codes of `ev::NOTICE`.
pub mod notice {
    pub const DISK: u16 = 1;
    pub const PAIR_REFUSED: u16 = 2;
    pub const NO_PORT: u16 = 3;
    pub const SYNC_FOLDER: u16 = 4;
    pub const PROPOSE_LOWER: u16 = 5;
    pub const PERMISSION_LOWERED: u16 = 6;
    pub const UNUSABLE: u16 = 7;
    pub const ANOTHER_INSTANCE: u16 = 8;
    pub const SLOW_VIEWER: u16 = 9;
    pub const REMOVED_BY_PEER: u16 = 10;
    /// R closes because a media datagram failed its checks (value: the pair).
    pub const MEDIA_REFUSED: u16 = 11;
    /// The control without confirmation of a pair went back to "ask" after
    /// an alarm of its keys (value: the pair; section 28.1).
    pub const UNATTENDED_LOWERED: u16 = 12;
}

/// Kinds of `ev::INJECT`.
pub mod inject {
    pub const POINTER: u8 = 1;
    pub const BUTTON: u8 = 2;
    pub const SCROLL: u8 = 3;
    pub const KEY: u8 = 4;
    pub const TEXT: u8 = 5;
}

/// Operations of `ev::PORTAL`.
pub mod portal {
    pub const OPEN: u8 = 1;
    pub const CLOSE: u8 = 2;
    pub const GRANTED: u8 = 3;
    pub const ENDED: u8 = 4;
    pub const LOWERED: u8 = 5;
}

/// Constants of wfas.h that wfas3-sys does not mirror.
pub mod wfas {
    pub const PAIR_CODE: u32 = 1;
    pub const PAIR_PIN: u32 = 3;
    pub const PAIR_GUEST: u32 = 0x01;
    pub const PAIRF_WRONG: u32 = 2;
}
