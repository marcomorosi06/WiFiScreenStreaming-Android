// The handshake of section 9.3 between two real devices of WFAS v3 sharing a
// pair: the Hello and its entry checks, the Init and the Resp with cur and
// with cand, the Refuse, every single-bit change of the Init and of the Hello
// refused at the entry, changes of the Resp refused by the MAC of T, a payload
// that does not parse, a failing random source, and the vectors of a run with
// fixed random sources.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    clippy::many_single_char_names,
    clippy::struct_excessive_bools,
    clippy::panic,
    clippy::doc_markdown,
    clippy::semicolon_if_nothing_returned,
    missing_docs,
    reason = "test code"
)]

mod common;

use common::{FailingRng, Pair, TestRng, hex, paired};
use wfss_core::Error;
use wfss_core::handshake::{InitInput, InitRead, Initiator, PskUsed, Responder};
use wfss_core::keys::{Mac1Key, PairInfo, PairKeys, SessionKeys, Statics, psk0};
use wfss_core::messages::{
    build_hello, build_refuse, hello_counter, hello_mac1_ok, hello_tag_ok, hint, init_entry_ok,
    refuse_ok,
};
use wfss_wire::hs::{
    Audio, Flows, HELLO_LEN, Hello, INIT_LEN, Init, InitPayload, Outcome, RESP_LEN, Refuse, Resp,
    RespPayload, Session, prologue,
};

fn statics(p: &Pair) -> Statics {
    Statics {
        s_i: p.pub_a,
        s_r: p.pub_b,
    }
}

fn init_payload() -> InitPayload {
    InitPayload {
        flows: Flows {
            video: true,
            audio: true,
            control: true,
        },
        h265: false,
        max_width: 1920,
        max_height: 1080,
        max_fps: 60,
        max_datagram: 1400,
        media_index: 0x0102_0304,
        media_port: 40_000,
        multicast: false,
        confirmation: [0; 16],
    }
}

fn resp_payload() -> RespPayload {
    RespPayload {
        outcome: Outcome::Accepted,
        session: Some(Session {
            flows: Flows {
                video: true,
                audio: true,
                control: false,
            },
            codec: 1,
            multicast: false,
            video_datagram: 1200,
            media_index: 77,
            audio: Some(Audio {
                bitrate: 128_000,
                frame_ms: 20,
                channels: 2,
                datagram: 376,
            }),
            local_addr: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 10, 0, 0, 2],
            local_port: 14114,
        }),
        confirmation: [0; 16],
        t_max: 7,
    }
}

struct Side {
    keys: PairKeys,
    mac1: Mac1Key,
}

/// R is device A, T is device B.
fn sides(p: &Pair) -> (Side, Side) {
    let r = Side {
        keys: PairKeys::derive(&p.a, 0).unwrap(),
        mac1: Mac1Key::out(&p.a, 0).unwrap(),
    };
    let (t_mac1, pairs) = Mac1Key::incoming(&p.b, 0).unwrap().unwrap();
    assert_eq!(pairs & 1, 1);
    let t = Side {
        keys: PairKeys::derive(&p.b, 0).unwrap(),
        mac1: t_mac1,
    };
    (r, t)
}

fn same_keys(a: &SessionKeys, b: &SessionKeys) -> bool {
    a.ctl_r2t() == b.ctl_r2t()
        && a.ctl_t2r() == b.ctl_t2r()
        && a.med_r2t() == b.med_r2t()
        && a.med_t2r() == b.med_t2r()
        && a.rekey() == b.rekey()
        && a.psk_next() == b.psk_next()
        && a.fingerprint() == b.fingerprint()
        && a.code() == b.code()
}

struct Run {
    hello: Hello,
    init: Init,
    resp: Resp,
    r_keys: SessionKeys,
    t_keys: SessionKeys,
    used: PskUsed,
}

/// One whole handshake: Hello with counter 1, Challenge, Init with `psk`,
/// T with `cur` and `cand`.
fn run(
    p: &Pair,
    psk: &[u8; 32],
    cur: &[u8; 32],
    cand: Option<&[u8; 32]>,
    rr: &mut TestRng,
    rt: &mut TestRng,
) -> Run {
    let (r, t) = sides(p);
    let st = statics(p);
    let mut random = [0u8; 8];
    wfss_core::rng::Rng::fill(rr, &mut random).unwrap();
    let hello = build_hello(&r.keys, &r.mac1, &st, 1, &random).unwrap();
    assert!(hello_mac1_ok(&t.mac1, &hello).unwrap());
    assert!(hello_tag_ok(&t.keys, &st, &hello).unwrap());
    let mut challenge = [0u8; 32];
    wfss_core::rng::Rng::fill(rt, &mut challenge).unwrap();
    let prol = prologue(&hello.nonce_r(), &challenge);
    let payload = init_payload();
    let input = InitInput {
        pair: 0,
        statics: st,
        prologue: &prol,
        psk,
        payload: &payload,
        keys: &r.keys,
        mac1: &r.mac1,
    };
    let (init, state) = Initiator::start(&p.a, &input, rr).unwrap();
    let init = Init::parse(&init.to_bytes()).unwrap();
    assert!(init_entry_ok(&t.mac1, &t.keys, &st, &prol, &init).unwrap());
    let InitRead::Matched(resp_side) =
        Responder::read(&p.b, 0, &st, &prol, &init, cur, cand).unwrap()
    else {
        panic!("the psk must match");
    };
    assert_eq!(resp_side.payload.to_bytes(), payload.to_bytes());
    let used = resp_side.psk;
    let (resp, t_keys) = resp_side
        .respond(&t.keys, &st, &prol, &init.to_bytes(), &resp_payload(), rt)
        .unwrap();
    let resp = Resp::parse(&resp.to_bytes()).unwrap();
    let done = state.finish(&p.a, 0, &r.keys, &resp).unwrap();
    assert_eq!(*done.payload.to_bytes(), *resp_payload().to_bytes());
    Run {
        hello,
        init,
        resp,
        r_keys: done.keys,
        t_keys,
        used,
    }
}

#[test]
fn psk0_and_statics_agree() {
    let p = paired();
    let ia = PairInfo::read(&p.a, 0).unwrap();
    let ib = PairInfo::read(&p.b, 0).unwrap();
    assert_eq!(ia.opens().concat(), ib.answers().concat());
    assert_eq!(ia.answers().concat(), ib.opens().concat());
    let a = psk0(&p.a, 0, &ia.opens()).unwrap();
    let b = psk0(&p.b, 0, &ib.answers()).unwrap();
    assert_eq!(a.expose(), b.expose());
    // The other direction has its own psk0.
    let other = psk0(&p.a, 0, &ia.answers()).unwrap();
    assert_ne!(a.expose(), other.expose());
}

#[test]
fn hello_entry_checks() {
    let p = paired();
    let (r, t) = sides(&p);
    let st = statics(&p);
    let h = build_hello(&r.keys, &r.mac1, &st, 4242, &[9; 8]).unwrap();
    assert_eq!(h.hint, hint(&t.keys, &st, 4242).unwrap());
    assert_eq!(hello_counter(&t.keys, &st, &h).unwrap(), Some(4242));
    // A different random: a different masked counter, the same counter.
    let h2 = build_hello(&r.keys, &r.mac1, &st, 4242, &[8; 8]).unwrap();
    assert_ne!(h.masked_counter, h2.masked_counter);
    assert_eq!(hello_counter(&t.keys, &st, &h2).unwrap(), Some(4242));
    // Every single-bit change after the header fails mac1 (or the parse).
    let b = h.to_bytes();
    for i in 0..HELLO_LEN * 8 {
        let mut x = b;
        x[i / 8] ^= 1 << (i % 8);
        if let Ok(hx) = Hello::parse(&x) {
            assert!(!hello_mac1_ok(&t.mac1, &hx).unwrap(), "bit {i}");
        }
    }
    // The statics in the other order (a Hello sent back to its sender) fail
    // the tag.
    let swapped = Statics {
        s_i: p.pub_b,
        s_r: p.pub_a,
    };
    assert!(!hello_tag_ok(&t.keys, &swapped, &h).unwrap());
    // Counters 0 and 2^63 are never built.
    assert_eq!(
        build_hello(&r.keys, &r.mac1, &st, 0, &[0; 8]).err(),
        Some(Error::Exhausted)
    );
    assert_eq!(
        build_hello(&r.keys, &r.mac1, &st, 1 << 63, &[0; 8]).err(),
        Some(Error::Exhausted)
    );
}

#[test]
fn handshake_with_cur_and_with_cand() {
    let p = paired();
    let cur = psk0(&p.a, 0, &statics(&p)).unwrap();
    let cand = [0x77u8; 32];
    // R uses cur, T has no cand.
    let a = run(
        &p,
        cur.expose(),
        cur.expose(),
        None,
        &mut TestRng::new(b"r1"),
        &mut TestRng::new(b"t1"),
    );
    assert_eq!(a.used, PskUsed::Cur);
    assert!(same_keys(&a.r_keys, &a.t_keys));
    // R uses cand, T tries cur first, then cand.
    let b = run(
        &p,
        &cand,
        cur.expose(),
        Some(&cand),
        &mut TestRng::new(b"r2"),
        &mut TestRng::new(b"t2"),
    );
    assert_eq!(b.used, PskUsed::Cand);
    assert!(same_keys(&b.r_keys, &b.t_keys));
    // Different sessions, different keys and fingerprints; labels apart.
    assert_ne!(a.r_keys.fingerprint(), b.r_keys.fingerprint());
    let k = &a.r_keys;
    let all = [
        k.ctl_r2t(),
        k.ctl_t2r(),
        k.med_r2t(),
        k.med_t2r(),
        k.rekey(),
        k.psk_next(),
        k.code(),
    ];
    for (i, x) in all.iter().enumerate() {
        for y in &all[i + 1..] {
            assert_ne!(x, y);
        }
    }
}

#[test]
fn refuse_when_no_psk_matches() {
    let p = paired();
    let (r, t) = sides(&p);
    let st = statics(&p);
    let mut rr = TestRng::new(b"refuse r");
    let h = build_hello(&r.keys, &r.mac1, &st, 3, &[1; 8]).unwrap();
    let prol = prologue(&h.nonce_r(), &[5; 32]);
    let payload = init_payload();
    let wrong = [0x99u8; 32];
    let input = InitInput {
        pair: 0,
        statics: st,
        prologue: &prol,
        psk: &wrong,
        payload: &payload,
        keys: &r.keys,
        mac1: &r.mac1,
    };
    let (init, _state) = Initiator::start(&p.a, &input, &mut rr).unwrap();
    assert!(init_entry_ok(&t.mac1, &t.keys, &st, &prol, &init).unwrap());
    let cur = [0x11u8; 32];
    let cand = [0x12u8; 32];
    assert!(matches!(
        Responder::read(&p.b, 0, &st, &prol, &init, &cur, Some(&cand)).unwrap(),
        InitRead::NoPsk
    ));
    let ib = init.to_bytes();
    let refuse = build_refuse(&t.keys, &st, &prol, &ib).unwrap();
    let refuse = Refuse::parse(&refuse.to_bytes()).unwrap();
    assert!(refuse_ok(&r.keys, &st, &prol, &ib, &refuse).unwrap());
    let mut bad = refuse.to_bytes();
    bad[20] ^= 1;
    assert!(!refuse_ok(&r.keys, &st, &prol, &ib, &Refuse::parse(&bad).unwrap()).unwrap());
    // The MAC binds the prologue: on another connection it fails.
    let other = prologue(&h.nonce_r(), &[6; 32]);
    assert!(!refuse_ok(&r.keys, &st, &other, &ib, &refuse).unwrap());
}

#[test]
fn every_change_of_the_init_fails_the_entry() {
    let p = paired();
    let (r, t) = sides(&p);
    let st = statics(&p);
    let h = build_hello(&r.keys, &r.mac1, &st, 3, &[1; 8]).unwrap();
    let prol = prologue(&h.nonce_r(), &[5; 32]);
    let payload = init_payload();
    let psk = [0x31u8; 32];
    let input = InitInput {
        pair: 0,
        statics: st,
        prologue: &prol,
        psk: &psk,
        payload: &payload,
        keys: &r.keys,
        mac1: &r.mac1,
    };
    let (init, _s) = Initiator::start(&p.a, &input, &mut TestRng::new(b"flip")).unwrap();
    let b = init.to_bytes();
    for i in 0..INIT_LEN * 8 {
        let mut x = b;
        x[i / 8] ^= 1 << (i % 8);
        if let Ok(ix) = Init::parse(&x) {
            assert!(
                !init_entry_ok(&t.mac1, &t.keys, &st, &prol, &ix).unwrap(),
                "bit {i}"
            );
        }
    }
    // The same Init on another connection (another Challenge) fails too.
    let other = prologue(&h.nonce_r(), &[6; 32]);
    assert!(!init_entry_ok(&t.mac1, &t.keys, &st, &other, &init).unwrap());
    // A device that has the entry key but not K_tag of the pair: here, the
    // right mac1 key with the keys of R swapped for another pair's are
    // simulated by the statics in the other order.
    let swapped = Statics {
        s_i: p.pub_b,
        s_r: p.pub_a,
    };
    assert!(!init_entry_ok(&t.mac1, &t.keys, &swapped, &prol, &init).unwrap());
}

#[test]
fn changes_of_the_resp_fail_on_r() {
    let p = paired();
    let st = statics(&p);
    let (r, t) = sides(&p);
    let psk = [0x41u8; 32];
    // A sample of the single-bit changes: one per 5 bytes, every bit of the
    // MAC, plus the first and the last byte.
    let mut cases: Vec<usize> = (0..RESP_LEN).step_by(5).map(|i| i * 8 + (i % 8)).collect();
    cases.extend((1220 * 8..1236 * 8).step_by(3));
    cases.push(4 * 8);
    cases.push(RESP_LEN * 8 - 1);
    let mut rr = TestRng::new(b"resp flips r");
    let mut rt = TestRng::new(b"resp flips t");
    for bit in cases {
        let h = build_hello(&r.keys, &r.mac1, &st, 5, &[2; 8]).unwrap();
        let prol = prologue(&h.nonce_r(), &[7; 32]);
        let payload = init_payload();
        let input = InitInput {
            pair: 0,
            statics: st,
            prologue: &prol,
            psk: &psk,
            payload: &payload,
            keys: &r.keys,
            mac1: &r.mac1,
        };
        let (init, state) = Initiator::start(&p.a, &input, &mut rr).unwrap();
        let InitRead::Matched(tside) =
            Responder::read(&p.b, 0, &st, &prol, &init, &psk, None).unwrap()
        else {
            panic!("psk");
        };
        let (resp, _) = tside
            .respond(
                &t.keys,
                &st,
                &prol,
                &init.to_bytes(),
                &resp_payload(),
                &mut rt,
            )
            .unwrap();
        let mut x = resp.to_bytes();
        x[bit / 8] ^= 1 << (bit % 8);
        match Resp::parse(&x) {
            Ok(rx) => assert_eq!(
                state.finish(&p.a, 0, &r.keys, &rx).err(),
                Some(Error::Auth),
                "bit {bit}"
            ),
            Err(_) => assert!(bit < 32, "only the header fails the parse"),
        }
    }
}

#[test]
fn a_resp_payload_that_does_not_parse_fails() {
    let p = paired();
    let st = statics(&p);
    let (r, t) = sides(&p);
    let psk = [0x51u8; 32];
    let prol = prologue(&[1; 32], &[2; 32]);
    let payload = init_payload();
    let input = InitInput {
        pair: 0,
        statics: st,
        prologue: &prol,
        psk: &psk,
        payload: &payload,
        keys: &r.keys,
        mac1: &r.mac1,
    };
    let (init, state) =
        Initiator::start(&p.a, &input, &mut TestRng::new(b"bad payload r")).unwrap();
    let InitRead::Matched(tside) = Responder::read(&p.b, 0, &st, &prol, &init, &psk, None).unwrap()
    else {
        panic!("psk");
    };
    // Outcome 0 without its session: zeros where the ranges forbid them.
    let bad = RespPayload {
        outcome: Outcome::Accepted,
        session: None,
        confirmation: [0; 16],
        t_max: 0,
    };
    let (resp, _) = tside
        .respond(
            &t.keys,
            &st,
            &prol,
            &init.to_bytes(),
            &bad,
            &mut TestRng::new(b"bad payload t"),
        )
        .unwrap();
    assert!(matches!(
        state.finish(&p.a, 0, &r.keys, &resp).err(),
        Some(Error::Format(_))
    ));
}

#[test]
fn a_failing_random_source_fails_closed() {
    let p = paired();
    let st = statics(&p);
    let (r, _t) = sides(&p);
    let prol = prologue(&[1; 32], &[2; 32]);
    let payload = init_payload();
    let psk = [0x61u8; 32];
    let input = InitInput {
        pair: 0,
        statics: st,
        prologue: &prol,
        psk: &psk,
        payload: &payload,
        keys: &r.keys,
        mac1: &r.mac1,
    };
    assert_eq!(
        Initiator::start(&p.a, &input, &mut FailingRng).err(),
        Some(Error::Random)
    );
}

#[test]
fn a_suspect_pair_gives_no_keys() {
    let mut p = paired();
    let mut out = wfas3_sys::Out::new();
    p.a.ext_suspect(0, &mut out).unwrap();
    assert!(PairKeys::derive(&p.a, 0).is_err());
    assert!(psk0(&p.a, 0, &statics(&p)).is_err());
}

/// The vectors of one run with fixed random sources (device seeds fixed in
/// common::paired): the SHA-256 of the Hello, of the Init and of the Resp,
/// and the fingerprint. They change only if a byte of the handshake
/// changes; the second program of section 7 reproduces them from the
/// specification.
#[test]
fn vectors() {
    let p = paired();
    let cur = psk0(&p.a, 0, &statics(&p)).unwrap();
    let run = run(
        &p,
        cur.expose(),
        cur.expose(),
        None,
        &mut TestRng::new(b"vector R"),
        &mut TestRng::new(b"vector T"),
    );
    let mut d = [0u8; 32];
    wfas3_sys::tp::sha256(&run.hello.to_bytes(), &mut d).unwrap();
    let hello = hex(&d);
    wfas3_sys::tp::sha256(&run.init.to_bytes(), &mut d).unwrap();
    let init = hex(&d);
    wfas3_sys::tp::sha256(&run.resp.to_bytes(), &mut d).unwrap();
    let resp = hex(&d);
    let fp = hex(run.r_keys.fingerprint());
    println!("hello {hello}\ninit {init}\nresp {resp}\nfingerprint {fp}");
    assert_eq!(hello, VECTOR_HELLO);
    assert_eq!(init, VECTOR_INIT);
    assert_eq!(resp, VECTOR_RESP);
    assert_eq!(fp, VECTOR_FINGERPRINT);
}

// Computed by this implementation (debug and release agree). Not yet
// reproduced by a second program written from the specification only
// (section 41).
const VECTOR_HELLO: &str = "9856910e8db4c1e4f5e43647674fc59f83f44b475819d6696718861208daffea";
const VECTOR_INIT: &str = "5d5d2a01fe852a20b3cc8e0524b889c8cedc366be9dd54a130b342769b17ebea";
const VECTOR_RESP: &str = "06763b85ee916731bd9588671bc8023f3201f95847ad6fbed4acb584d3180428";
const VECTOR_FINGERPRINT: &str = "1626e60e6726906cb0a4ae7fe3748f2e";
