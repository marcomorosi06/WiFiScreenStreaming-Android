// Copyright (c) 2026 Marco Morosi
// SPDX-License-Identifier: EUPL-1.2

// End to end: two hosts, each in its own network namespace joined by a
// veth pair (made by tools/netns_setup.py), pair with a PIN, then R watches
// T: consent question, video, audio, the control grant and one key.
//
// Needs root and the namespaces `wa` (192.168.77.1/24) and `wb`
// (192.168.77.2/24): run with WFSS_NETNS=1, otherwise the test does
// nothing.

use std::fs::File;
use std::os::fd::AsRawFd;
use std::time::{Duration, Instant};

use wfss_host::Handle;
use wfss_host::api::{Rd, Wr, cmd, ev, question, watch};

unsafe extern "C" {
    fn setns(fd: i32, nstype: i32) -> i32;
}

const CLONE_NEWNET: i32 = 0x4000_0000;

fn enter(ns: &str) {
    let f = File::open(format!("/var/run/netns/{ns}")).expect("netns");
    // SAFETY: a namespace file descriptor and its type.
    let r = unsafe { setns(f.as_raw_fd(), CLONE_NEWNET) };
    assert_eq!(r, 0, "setns {ns}");
}

fn spawn_in(ns: &'static str, dir: std::path::PathBuf, name: &'static str, k: [u8; 32]) -> Handle {
    std::thread::spawn(move || {
        enter(ns);
        Handle::spawn(dir.to_string_lossy().as_bytes(), &k, name.as_bytes(), b"").expect("start")
    })
    .join()
    .expect("thread")
}

struct Peer {
    h: Handle,
    name: &'static str,
    seen: Vec<Vec<u8>>,
}

impl Peer {
    fn cmd(&self, w: Wr) {
        assert!(self.h.command(w.0));
    }

    /// Wait for an event of type `ty` that `f` accepts; other events are
    /// kept in `seen` and handed to `side`.
    fn wait<F: FnMut(&[u8]) -> bool>(&mut self, ty: u8, secs: u64, mut f: F) -> Vec<u8> {
        if let Some(i) = self.seen.iter().position(|e| e[0] == ty && f(e)) {
            return self.seen.remove(i);
        }
        let end = Instant::now() + Duration::from_secs(secs);
        while Instant::now() < end {
            if let Some(e) = self.h.poll(50) {
                assert!(!e.is_empty(), "{}: host gone", self.name);
                if e[0] == ev::FATAL {
                    panic!("{}: fatal", self.name);
                }
                if e[0] == ty && f(&e) {
                    return e;
                }
                self.seen.push(e);
            }
        }
        let types: Vec<u8> = self.seen.iter().map(|e| e[0]).collect();
        panic!("{}: no event {ty:#x} in {secs} s; seen {types:x?}", self.name);
    }

    fn drain(&mut self) {
        while let Some(e) = self.h.poll(0) {
            if e.is_empty() {
                break;
            }
            self.seen.push(e);
        }
    }
}

fn links(ip: [u8; 4]) -> Wr {
    let mut a = [0u8; 16];
    a[12..].copy_from_slice(&ip);
    Wr::new(cmd::LINKS).u8(1).bool(false).bytes(&a).u8(24).u32(0)
}

fn name32(s: &str) -> [u8; 32] {
    let mut n = [0u8; 32];
    n[..s.len()].copy_from_slice(s.as_bytes());
    n
}

/// The frames of a fixture of the bundle, as the encoder writes them: the
/// descriptor of a keyframe removed.
fn fixture() -> Vec<(bool, Vec<u8>)> {
    let b = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../wfss/crates/wfss-wire/tests/data/video/x264_cb_64x64.bin"
    ))
    .expect("fixture");
    let mut out = Vec::new();
    let mut i = 0;
    while i + 5 <= b.len() {
        let kind = b[i];
        let n = u32::from_be_bytes([b[i + 1], b[i + 2], b[i + 3], b[i + 4]]) as usize;
        let f = &b[i + 5..i + 5 + n];
        i += 5 + n;
        if kind == b'k' {
            out.push((true, f[6..].to_vec()));
        } else {
            out.push((false, f.to_vec()));
        }
    }
    out
}

#[test]
fn pair_watch_control() {
    if std::env::var("WFSS_NETNS").is_err() {
        return;
    }
    let base = std::env::temp_dir().join(format!("wfss-netns-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let mut kt = [0u8; 32];
    let mut kr = [0u8; 32];
    wfss_host::sys::random(&mut kt).expect("random");
    wfss_host::sys::random(&mut kr).expect("random");
    let mut t = Peer {
        h: spawn_in("wa", base.join("t"), "Desk T", kt),
        name: "T",
        seen: Vec::new(),
    };
    let mut r = Peer {
        h: spawn_in("wb", base.join("r"), "Phone R", kr),
        name: "R",
        seen: Vec::new(),
    };
    t.wait(ev::READY, 10, |_| true);
    r.wait(ev::READY, 10, |_| true);
    t.cmd(links([192, 168, 77, 1]));
    r.cmd(links([192, 168, 77, 2]));
    t.cmd(Wr::new(cmd::NAME).bytes(&name32("Desk T")));
    r.cmd(Wr::new(cmd::NAME).bytes(&name32("Phone R")));
    // T: 64 x 64 at 30 fps, video, audio, control offered, conditions met.
    t.cmd(
        Wr::new(cmd::CAPS)
            .u16(64)
            .u16(64)
            .u16(30)
            .u32(2_000_000)
            .bool(true)
            .bool(true)
            .bool(true)
            .bool(true)
            .bool(true),
    );
    // One monitor, the stream of the portal 1 (section 31.3).
    t.cmd(Wr::new(cmd::GEOMETRY).u8(1).u32(1).i32(0).i32(0).u32(64).u32(64));
    t.cmd(Wr::new(cmd::SHARING).bool(true));
    t.wait(ev::SHARING, 5, |e| e[1] == 1);

    // Pairing with a PIN (WFAS v3 13).
    t.cmd(Wr::new(cmd::WINDOW_OPEN).u8(3));
    let w = t.wait(ev::WINDOW, 5, |_| true);
    let mut rd = Rd::new(&w[1..]);
    assert_eq!(rd.u8(), Some(3));
    let pin: [u8; 8] = rd.str16().expect("pin").try_into().expect("8 digits");
    r.cmd(Wr::new(cmd::BEACONS).bool(true));
    let b = r.wait(ev::BEACON, 10, |_| true);
    let mut rd = Rd::new(&b[1..]);
    let ip: [u8; 16] = rd.arr().unwrap();
    let port = rd.u16().unwrap();
    let used = rd.u32().unwrap();
    let nonce: [u8; 16] = rd.arr().unwrap();
    let bname: [u8; 32] = rd.arr().unwrap();
    r.cmd(
        Wr::new(cmd::PAIR_PIN)
            .bool(false)
            .u32(u32::MAX)
            .bytes(&pin)
            .bytes(&ip)
            .u16(port)
            .u32(used)
            .bytes(&nonce)
            .bytes(&bname),
    );
    let q = t.wait(ev::QUESTION, 20, |e| e[9] == question::PAIRING);
    let qid = u64::from_be_bytes(q[1..9].try_into().unwrap());
    t.cmd(Wr::new(cmd::ANSWER).u64(qid).bool(true));
    r.wait(ev::PAIR_CODE, 20, |_| true);
    r.cmd(Wr::new(cmd::PAIR_CONFIRM).bool(true));
    let pr = r.wait(ev::PAIRED, 20, |_| true);
    let pt = t.wait(ev::PAIRED, 20, |_| true);
    let pair_r = u32::from_be_bytes(pr[1..5].try_into().unwrap());
    let pair_t = u32::from_be_bytes(pt[1..5].try_into().unwrap());
    t.cmd(Wr::new(cmd::WINDOW_CLOSE));
    r.cmd(Wr::new(cmd::BEACONS).bool(false));
    // Screen: ask every time; control: ask.
    t.cmd(Wr::new(cmd::PERMISSION).u32(pair_t).u8(1).u8(1).u8(0).bool(false));
    std::thread::sleep(Duration::from_millis(500));

    // R watches: video, audio, control.
    r.cmd(
        Wr::new(cmd::WATCH)
            .u32(pair_r)
            .bool(true)
            .bool(true)
            .bool(true)
            .bool(false)
            .u16(1920)
            .u16(1080)
            .u16(30),
    );
    let q = t.wait(ev::QUESTION, 30, |e| e[9] == question::SCREEN);
    let viewer = u64::from_be_bytes(q[1..9].try_into().unwrap());
    r.wait(ev::WATCH, 10, |e| e[5] == watch::WAITING);
    std::thread::sleep(Duration::from_millis(1100));
    t.cmd(Wr::new(cmd::ANSWER).u64(viewer).bool(true));

    // T: the encoder is asked for; feed the fixture on every request.
    let frames = fixture();
    let enc = t.wait(ev::ENCODER, 10, |e| e[1] == 1);
    let config = enc[2];
    assert_eq!(u16::from_be_bytes([enc[4], enc[5]]), 64);
    let ae = t.wait(ev::AUDIO_ENCODER, 10, |e| e[1] == 1);
    let epoch = ae[2];
    let mut next = 0usize;
    let mut got_video = 0;
    let mut got_audio = 0;
    let mut position = 0u64;
    let start = Instant::now();
    let mut configured = false;
    while start.elapsed() < Duration::from_secs(20) && (got_video < 20 || got_audio < 20) {
        t.drain();
        for e in std::mem::take(&mut t.seen) {
            if e[0] == ev::ENCODE {
                let key = e[1] == 1 || next % frames.len() == 0;
                // Keyframes only where the fixture has one.
                if key {
                    next -= next % 6;
                }
                let (k, f) = &frames[next % frames.len()];
                next += 1;
                t.h.video(config, *k, false, wfss_host::sys::raw_us(), f.clone());
            }
        }
        // 20 ms of fake Opus: a TOC of CELT 20 ms stereo and some bytes.
        let mut opus = vec![0xFCu8];
        opus.extend_from_slice(&[0x55; 100]);
        t.h.audio(epoch, position, wfss_host::sys::raw_us(), opus);
        position += 960;
        r.drain();
        for e in std::mem::take(&mut r.seen) {
            match e[0] {
                ev::VIDEO_CONFIG => configured = true,
                ev::VIDEO_FRAME => {
                    got_video += 1;
                    let pair = u32::from_be_bytes(e[1..5].try_into().unwrap());
                    let n = (e.len() - 15) as u32;
                    r.cmd(Wr::new(cmd::DECODED).u32(pair).u32(n));
                }
                ev::AUDIO_FRAME => got_audio += 1,
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(configured, "R got no CONFIG");
    assert!(got_video >= 20, "R got {got_video} video frames");
    assert!(got_audio >= 20, "R got {got_audio} audio frames");

    // Control (part 5): request, the code, the yes with the code, the
    // window of the system, the grant, a key.
    r.cmd(Wr::new(cmd::CONTROL_REQUEST).u32(pair_r));
    let c = r.wait(ev::CONTROL, 10, |e| {
        eprintln!("R control: state {} code {:x}{:x}", e[5], e[8], e[9]);
        u16::from_be_bytes([e[8], e[9]]) != 0xFFFF
    });
    let code = u16::from_be_bytes([c[8], c[9]]);
    let q = t.wait(ev::QUESTION, 10, |e| e[9] == question::CONTROL);
    let _ = q;
    std::thread::sleep(Duration::from_millis(1100));
    t.cmd(Wr::new(cmd::CONTROL_YES).u16(code));
    let p = t.wait(ev::PORTAL, 10, |e| e[9] == wfss_host::api::portal::OPEN);
    let v = u64::from_be_bytes(p[1..9].try_into().unwrap());
    t.cmd(Wr::new(cmd::PORTAL).u64(v).bool(true));
    r.wait(ev::CONTROL, 10, |e| e[5] == 1 && e[11] == 1);
    // KEY "a" (USB HID usage 4), down and up.
    r.cmd(Wr::new(cmd::INPUT).u32(pair_r).u8(5).i32(4).i32(1));
    r.cmd(Wr::new(cmd::INPUT).u32(pair_r).u8(5).i32(4).i32(0));
    let inj = t.wait(ev::INJECT, 10, |e| e[9] == wfss_host::api::inject::KEY);
    // evdev KEY_A is 30.
    assert_eq!(u16::from_be_bytes([inj[10], inj[11]]), 30);

    r.cmd(Wr::new(cmd::STOP_WATCH).u32(pair_r));
    r.wait(ev::WATCH, 10, |e| e[5] == watch::CLOSED);

    // Stop sharing and share again in the same process: the sound encoder
    // is stopped, then asked for again under a new epoch, and a new viewer
    // gets pictures and sound again.
    t.drain();
    t.seen.clear();
    t.cmd(Wr::new(cmd::SHARING).bool(false));
    t.wait(ev::SHARING, 5, |e| e[1] == 0);
    t.wait(ev::AUDIO_ENCODER, 5, |e| e[1] == 0);
    t.cmd(Wr::new(cmd::SHARING).bool(true));
    let sh = t.wait(ev::SHARING, 5, |e| e[1] == 1);
    assert_eq!(sh[2], 1, "the port of the sessions opens again");
    let ae = t.wait(ev::AUDIO_ENCODER, 5, |e| e[1] == 1);
    assert_ne!(ae[2], epoch, "a new epoch for the new sharing");
    let epoch = ae[2];
    t.cmd(Wr::new(cmd::PERMISSION).u32(pair_t).u8(2).u8(0).u8(0).bool(false));
    std::thread::sleep(Duration::from_millis(500));
    r.drain();
    r.seen.clear();
    r.cmd(
        Wr::new(cmd::WATCH)
            .u32(pair_r)
            .bool(true)
            .bool(true)
            .bool(false)
            .bool(false)
            .u16(1920)
            .u16(1080)
            .u16(30),
    );
    r.wait(ev::WATCH, 30, |e| e[5] == watch::OPEN);
    let enc = t.wait(ev::ENCODER, 10, |e| e[1] == 1);
    let config = enc[2];
    let mut next = 0usize;
    let mut got_video = 0;
    let mut got_audio = 0;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) && (got_video < 20 || got_audio < 20) {
        t.drain();
        for e in std::mem::take(&mut t.seen) {
            if e[0] == ev::ENCODE {
                let key = e[1] == 1 || next % frames.len() == 0;
                if key {
                    next -= next % 6;
                }
                let (k, f) = &frames[next % frames.len()];
                next += 1;
                t.h.video(config, *k, false, wfss_host::sys::raw_us(), f.clone());
            }
        }
        let mut opus = vec![0xFCu8];
        opus.extend_from_slice(&[0x55; 100]);
        t.h.audio(epoch, position, wfss_host::sys::raw_us(), opus);
        position += 960;
        r.drain();
        for e in std::mem::take(&mut r.seen) {
            match e[0] {
                ev::VIDEO_FRAME => {
                    got_video += 1;
                    let pair = u32::from_be_bytes(e[1..5].try_into().unwrap());
                    let n = (e.len() - 15) as u32;
                    r.cmd(Wr::new(cmd::DECODED).u32(pair).u32(n));
                }
                ev::AUDIO_FRAME => got_audio += 1,
                _ => {}
            }
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(got_video >= 20, "after sharing again R got {got_video} video frames");
    assert!(got_audio >= 20, "after sharing again R got {got_audio} audio frames");
    r.cmd(Wr::new(cmd::STOP_WATCH).u32(pair_r));
    r.wait(ev::WATCH, 10, |e| e[5] == watch::CLOSED);

    // Both restart from their archives: the pair and its chains are kept,
    // and a second session opens on the advanced chains (section 11).
    t.h.stop();
    r.h.stop();
    std::thread::sleep(Duration::from_millis(500));
    let mut t = Peer {
        h: spawn_in("wa", base.join("t"), "Desk T", kt),
        name: "T2",
        seen: Vec::new(),
    };
    let mut r = Peer {
        h: spawn_in("wb", base.join("r"), "Phone R", kr),
        name: "R2",
        seen: Vec::new(),
    };
    t.wait(ev::READY, 10, |_| true);
    r.wait(ev::READY, 10, |_| true);
    let pairs = r.wait(ev::PAIRS, 5, |_| true);
    assert_eq!(pairs[1], 1, "R keeps its pair");
    t.cmd(links([192, 168, 77, 1]));
    r.cmd(links([192, 168, 77, 2]));
    t.cmd(
        Wr::new(cmd::CAPS)
            .u16(64)
            .u16(64)
            .u16(30)
            .u32(2_000_000)
            .bool(true)
            .bool(false)
            .bool(false)
            .bool(false)
            .bool(false),
    );
    t.cmd(Wr::new(cmd::PERMISSION).u32(pair_t).u8(2).u8(0).u8(0).bool(false));
    t.cmd(Wr::new(cmd::SHARING).bool(true));
    t.wait(ev::SHARING, 5, |e| e[1] == 1);
    std::thread::sleep(Duration::from_millis(500));
    r.cmd(
        Wr::new(cmd::WATCH)
            .u32(pair_r)
            .bool(true)
            .bool(false)
            .bool(false)
            .bool(false)
            .u16(1920)
            .u16(1080)
            .u16(30),
    );
    // Permission 2: no question; the session opens at once.
    r.wait(ev::WATCH, 30, |e| e[5] == watch::OPEN);
    t.wait(ev::ENCODER, 10, |e| e[1] == 1);
    r.cmd(Wr::new(cmd::STOP_WATCH).u32(pair_r));
    r.wait(ev::WATCH, 10, |e| e[5] == watch::CLOSED);
    assert!(
        !t.seen.iter().chain(r.seen.iter()).any(|e| e[0] == ev::ALARM),
        "no alarm"
    );
    t.h.stop();
    r.h.stop();
    let _ = std::fs::remove_dir_all(&base);
}
