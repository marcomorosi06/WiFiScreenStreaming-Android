// Kani proofs of the pure parts of the core, those that call nothing of
// WFAS v3: the constant-time comparisons are equalities; the anti-replay
// window of the media datagrams (sections 23.5 and 23.6) behaves as the
// set of the counters it saw, within 4096 of the highest; R never sends a
// Hello counter twice, nor one above the limit it wrote (rule 3, section 13.1);
// the five kinds of a Hello on T (section 13.4) and the twin window; the
// reserve of records never holds more than it started with (section 18.1);
// a command points inside the rectangle and the monitors of its video, for
// any input (section 33.3); the echo keeps at most 31 PINGs unanswered and a
// PONG answers its PING and the older ones (section 20); an IPv4 address
// inside IPv6 is IPv4, and the address checks of 7.1 and 12.1. Run with
// `cargo kani -p wfss-core` (README.md); where Kani cannot run,
// `tools/kani_shim.py` runs them as randomized tests.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

use alloc::vec::Vec;

use crate::Error;
use crate::addr::{Ip, accept, same_as_seen};
use crate::consts::{
    COUNTER_LIMIT, PINGS_UNANSWERED_MAX, RECENT, REPLAY_WINDOW, THRESHOLD, TWIN_MS,
};
use crate::counter::{Kind, RCounter, TCounter, Take};
use crate::ct::{ct_eq, ct_in, ct_is_zero};
use crate::datagram::Window;
use crate::echo::Pings;
use crate::geometry::{Layout, Monitor};
use crate::reserve::Reserve;
use crate::rng::Rng;
use wfss_wire::media::COUNTER_LIMIT as MEDIA_LIMIT;

#[kani::proof]
fn constant_time_comparisons_are_equalities() {
    let a: [u8; 4] = kani::any();
    let b: [u8; 4] = kani::any();
    let n: usize = kani::any();
    kani::assume(n <= 4);
    assert!(ct_eq(&a, &b) == (a == b));
    assert!(ct_is_zero(&a) == (a == [0; 4]));
    assert!(ct_in(&a, &[b, [0; 4]]) == (a == b || a == [0; 4]));
    let short = a.get(..n).unwrap_or(&[]);
    assert!(ct_eq(short, &b) == (n == 4 && a == b));
}

#[kani::proof]
#[kani::unwind(70)]
fn the_window_is_the_set_of_the_counters_it_saw() {
    // Four counters near a base, each marked if it passes, as the receiver
    // does after the tag; then the window answers as the set of what it
    // saw within 4096 of the highest. The steps can go past the window.
    let base: u64 = kani::any();
    kani::assume(base < MEDIA_LIMIT - 20_000);
    let mut w = Window::new();
    let mut seen: Vec<u64> = Vec::new();
    let mut top: Option<u64> = None;
    for _ in 0..4 {
        let d: u16 = kani::any();
        let c = base + u64::from(d % 10_000);
        let model = top.is_none_or(|t| c > t || (t - c < REPLAY_WINDOW && !seen.contains(&c)));
        assert!(w.fresh(c) == model);
        if model {
            w.mark(c);
            seen.push(c);
            top = Some(top.map_or(c, |t| t.max(c)));
        }
        assert!(w.top() == top);
    }
    let x: u64 = kani::any();
    let model = x < MEDIA_LIMIT
        && top.is_none_or(|t| x > t || (t - x < REPLAY_WINDOW && !seen.contains(&x)));
    assert!(w.fresh(x) == model);
    let near: u16 = kani::any();
    if let Some(t) = top {
        let y = t.saturating_sub(u64::from(near % 4200));
        let model = t - y < REPLAY_WINDOW && !seen.contains(&y);
        assert!(w.fresh(y) == model);
    }
}

#[kani::proof]
#[kani::unwind(8)]
fn r_never_sends_a_counter_twice_or_above_its_limit() {
    let limit: u64 = kani::any();
    let Ok(mut c) = RCounter::load(limit) else {
        assert!(limit >= COUNTER_LIMIT - 1);
        return;
    };
    // `written`: the limit on the disk. Every counter sent is at most the
    // limit written, so after a restart (load of that limit) none is
    // sent again; and every one is above all those before.
    let mut written = limit;
    let mut last = limit;
    let mut floor = limit;
    for _ in 0..6 {
        match kani::any::<u8>() % 5 {
            0 => match c.take() {
                Ok(Take::Ready(n)) => {
                    assert!(n <= written && n > last && n > floor);
                    last = n;
                }
                Ok(Take::WriteLimit(l)) => {
                    assert!(l > written && l < COUNTER_LIMIT);
                    if kani::any() {
                        c.written(l);
                        written = l;
                    }
                }
                Err(_) => {}
            },
            1 => {
                let _ = c.silent();
            }
            2 => c.challenge(),
            3 => {
                let m: u64 = kani::any();
                if c.resp(m).is_ok() {
                    floor = floor.max(m);
                }
            }
            _ => {
                if let Some(l) = c.limit_after_resp() {
                    assert!(l > written);
                    if kani::any() && l < COUNTER_LIMIT {
                        c.written(l);
                        written = l;
                    }
                }
            }
        }
        assert!(c.limit() == written);
    }
}

#[kani::proof]
fn the_kinds_of_a_hello_on_t() {
    let m: u64 = kani::any();
    let n: u64 = kani::any();
    let now: u64 = kani::any();
    kani::assume(m < 1 << 63 && n >= 1 && n < 1 << 63);
    let mut t = TCounter::load(m);
    let k = t.kind(n, now);
    let want = if n > m {
        if n - m <= THRESHOLD {
            Kind::New
        } else {
            Kind::Beyond
        }
    } else if m - n < RECENT {
        Kind::Recent
    } else {
        Kind::Old
    };
    assert!(k == want);
    // A new Hello burns its counter, and its twin passes only within the
    // window.
    let at: u64 = kani::any();
    let later: u32 = kani::any();
    t.burn(n, at);
    assert!(t.max() == m.max(n));
    if n > m {
        let k = t.kind(n, at.saturating_add(u64::from(later)));
        let within = at.saturating_add(u64::from(later)) - at < TWIN_MS;
        assert!((k == Kind::Twin) == within);
        if !within {
            assert!(k == Kind::Recent);
        }
    }
    // Burning never goes back.
    let before = t.max();
    let other: u64 = kani::any();
    t.burn(other, at);
    assert!(t.max() == before.max(other));
}

#[kani::proof]
#[kani::unwind(6)]
fn the_reserve_never_holds_more_than_it_started_with() {
    let t_side: bool = kani::any();
    let fast: bool = kani::any();
    let mut now: u64 = kani::any();
    kani::assume(now < 1 << 62);
    let mut r = Reserve::for_peer_of(t_side, fast, now);
    let full = r.records();
    assert!(full > 0);
    let mut held = full;
    for _ in 0..4 {
        let back: bool = kani::any();
        let dt: u32 = kani::any();
        // The raw clock never goes back; a stale instant changes nothing.
        let at = if back {
            now.saturating_sub(u64::from(dt))
        } else {
            now + u64::from(dt)
        };
        now = now.max(at);
        if r.has(at) {
            let before = r.records();
            assert!(before >= 1);
            if kani::any() {
                r.take();
                assert!(r.records() == before - 1);
            }
        }
        held = r.records();
        assert!(held <= full);
    }
    let _ = held;
}

#[kani::proof]
#[kani::unwind(4)]
fn a_command_points_inside_its_video() {
    let two: bool = kani::any();
    let mut ms = Vec::new();
    for i in 0..(1 + u32::from(two)) {
        let x: i16 = kani::any();
        let y: i16 = kani::any();
        let w: u16 = kani::any();
        let h: u16 = kani::any();
        ms.push(Monitor {
            stream: i,
            x: i32::from(x),
            y: i32::from(y),
            w: u32::from(w),
            h: u32::from(h),
        });
    }
    let Ok(l) = Layout::new(&ms) else {
        return;
    };
    let (w, h) = l.size();
    assert!(w >= 1 && h >= 1 && w <= 65_536 && h <= 65_536);
    let c = l.centre();
    assert!(c.0 < w && c.1 < h);
    let p = l.pixel(kani::any(), kani::any());
    assert!(p.0 < w && p.1 < h);
    let q = l.moved(p, kani::any(), kani::any());
    assert!(q.0 < w && q.1 < h);
    let at = l.locate(q.0, q.1);
    assert!(at.is_some());
    if let Some(pt) = at {
        let m = l.monitors().iter().find(|m| m.stream == pt.stream);
        assert!(m.is_some_and(|m| pt.x < m.w && pt.y < m.h));
    }
    // Any pixel, even outside the rectangle, points somewhere: never a
    // panic.
    let far = l.locate(kani::any(), kani::any());
    assert!(far.is_some());
}

/// Distinct values, as a random source that never repeats would give.
struct Counting(u32);

impl Rng for Counting {
    fn fill(&mut self, out: &mut [u8]) -> Result<(), Error> {
        self.0 = self.0.wrapping_add(1);
        for (o, b) in out.iter_mut().zip(self.0.to_be_bytes().iter().cycle()) {
            *o = *b;
        }
        Ok(())
    }
}

#[kani::proof]
#[kani::unwind(34)]
fn the_echo_keeps_at_most_31_pings_unanswered() {
    let mut p = Pings::default();
    let mut rng = Counting(0);
    let n: u8 = kani::any();
    kani::assume(n <= 33);
    let mut values = Vec::new();
    for i in 0..n {
        let r = p.ping(u64::from(i), &mut rng);
        if usize::from(i) < PINGS_UNANSWERED_MAX {
            assert!(r.is_ok());
            if let Ok(v) = r {
                values.push(v);
            }
        } else {
            assert!(r == Err(Error::State));
        }
        assert!(p.unanswered() <= PINGS_UNANSWERED_MAX);
    }
    assert!(p.pong([0xEE; 4], 100) == Err(crate::echo::BadPong));
    let k: u8 = kani::any();
    if let Some(v) = values.get(usize::from(k)) {
        let rtt = p.pong(*v, 1_000);
        assert!(rtt == Ok(1_000 - u64::from(k)));
        assert!(p.unanswered() == values.len() - usize::from(k) - 1);
        assert!(p.base() == Some(u64::from(k)));
        // An answered PING, or an older one, does not answer twice.
        assert!(p.pong(*v, 1_001).is_err());
    }
}

#[kani::proof]
fn the_address_checks() {
    let b: [u8; 16] = kani::any();
    let l: [u8; 16] = kani::any();
    let port: u16 = kani::any();
    let ip = Ip::from_v6(b);
    let local = Ip::from_v6(l);
    let mapped = b.get(..12) == Some(&[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xFF][..]);
    match ip {
        Ip::V4(v) => {
            assert!(mapped && b.get(12..) == Some(&v[..]));
            let r = ip.to_resp();
            assert!(r.get(..12) == Some(&[0u8; 12][..]) && r.get(12..) == Some(&v[..]));
            assert!(ip.prefix64().is_none());
        }
        Ip::V6(v) => {
            assert!(!mapped && v == b && ip.to_resp() == b);
            assert!(ip.prefix64().is_some_and(|p| b.get(..8) == Some(&p[..])));
        }
    }
    if accept(ip, local) {
        assert!(ip.is_local() && local.is_local());
        assert!(!ip.is_v4_link_local() || local.is_v4_link_local());
    }
    assert!(same_as_seen(ip, port, &ip.to_resp(), port));
    let other: u16 = kani::any();
    assert!(same_as_seen(ip, port, &ip.to_resp(), other) == (port == other));
}
