// The test vectors of section 41 of the specification, written to
// vectors/WFSS_VECTORS.txt: every input (keys, random bytes in the order in
// which they are drawn, fields) and every output (messages, records,
// datagrams, keys, files) of one pair, its handshake, its records, a rekey,
// its media, a group, the commands, the text filter and the archive. The
// test computes them again and compares them with the file, byte by byte,
// in debug and in release (tools/check.sh runs both). With the variable
// WFSS_WRITE_VECTORS=1 it writes the file instead: only when a byte of the
// protocol changes on purpose, with a line in the history of the
// specification.
//
// A second program, written from the specification only in a
// separate session, reproduces the outputs from the inputs. The values that
// cross the boundary of the WFAS v3 library (the keys it derives with K_fix
// and with the entry keys) are both given and checked here against
// HKDF-Expand with the inputs listed, so that the second program can take
// them either way.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    clippy::format_collect,
    clippy::doc_markdown,
    missing_docs,
    reason = "test code"
)]

mod common;

use common::{TestRng, paired};
use wfas3_sys::tp;
use wfss_core::Error;
use wfss_core::archive;
use wfss_core::control::{filter, request_code, text_cost};
use wfss_core::datagram::{GroupTx, UnicastTx};
use wfss_core::handshake::{InitInput, InitRead, Initiator, Responder};
use wfss_core::keys::{Mac1Key, PairKeys, SessionKeys, Statics, psk0};
use wfss_core::messages::{build_hello, build_refuse, hint};
use wfss_core::record::Channel;
use wfss_core::rekey::{RekeyInitiator, respond as rekey_respond};
use wfss_core::rng::Rng;
use wfss_wire::cmd::{COMMAND_MAX, Command};
use wfss_wire::ctl::{Config, Dir, Frame, RecordWriter};
use wfss_wire::hs::{
    Audio, Challenge, Flows, Init, InitPayload, Outcome, Resp, RespPayload, Session, prologue,
};
use wfss_wire::media::{
    self, GroupAddr, GroupFrame, Report, ToT, VideoHead, encode_audio, encode_to_t, encode_video,
};
use wfss_wire::store::{
    Control, IFNAME_LEN, Limit, Permissions, Screen, Settings, image_len, write_image,
};

const FILE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../vectors/WFSS_VECTORS.txt"
);

/// The license line of the file, written in two pieces so that this source
/// carries its own SPDX line only once (tools/source_check.py).
const LICENSE_LINE: &str = concat!(
    "SPDX-",
    "License-Identifier: MIT (the WFSS project license, file LICENSE)."
);

/// The text of the file: sections, `name = value` lines, comments.
struct Out(String);

impl Out {
    fn line(&mut self, s: &str) {
        self.0.push_str(s);
        self.0.push('\n');
    }

    fn note(&mut self, s: &str) {
        for l in s.lines() {
            if l.is_empty() {
                self.line("#");
            } else {
                self.line(&format!("# {l}"));
            }
        }
    }

    fn section(&mut self, name: &str, about: &str) {
        self.line("");
        self.line(&format!("[{name}]"));
        self.note(about);
    }

    /// Hex, lower case; a value longer than 24 bytes starts on the next
    /// line and goes on in lines of 32 bytes, each indented by 4 spaces; an
    /// empty value is nothing after the '='.
    fn hex(&mut self, name: &str, b: &[u8]) {
        let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
        if b.is_empty() {
            self.line(&format!("{name} ="));
            return;
        }
        if b.len() <= 24 {
            self.line(&format!("{name} = {h}"));
            return;
        }
        self.line(&format!("{name} ="));
        for chunk in h.as_bytes().chunks(64) {
            self.line(&format!("    {}", std::str::from_utf8(chunk).unwrap()));
        }
    }

    fn num(&mut self, name: &str, v: u64) {
        self.line(&format!("{name} = {v}"));
    }

    fn text(&mut self, name: &str, s: &str) {
        assert!(s.is_ascii() && !s.contains('"'));
        self.line(&format!("{name} = \"{s}\""));
    }
}

/// A random source that keeps every draw, in order.
struct Recorder {
    inner: TestRng,
    draws: Vec<Vec<u8>>,
}

impl Recorder {
    fn new(label: &str) -> Self {
        Self {
            inner: TestRng::new(label.as_bytes()),
            draws: Vec::new(),
        }
    }

    /// Write the draws with their names, and check their number and sizes.
    fn write(&self, out: &mut Out, prefix: &str, names: &[(&str, usize)]) {
        write_draws(out, prefix, &self.draws, names);
    }
}

fn write_draws(out: &mut Out, prefix: &str, draws: &[Vec<u8>], names: &[(&str, usize)]) {
    assert_eq!(draws.len(), names.len(), "{prefix}: draws");
    for (d, (name, len)) in draws.iter().zip(names) {
        assert_eq!(d.len(), *len, "{prefix} {name}");
        out.hex(&format!("{prefix}_{name}"), d);
    }
}

impl Rng for Recorder {
    fn fill(&mut self, out: &mut [u8]) -> Result<(), Error> {
        self.inner.fill(out)?;
        self.draws.push(out.to_vec());
        Ok(())
    }
}

/// KDF3 of section 3.2: HKDF-Expand(PRK = k, info = "WFAS3 " || label ||
/// ctx, 32).
fn kdf3(k: &[u8; 32], label: &str, ctx: &[u8]) -> [u8; 32] {
    let mut info = b"WFAS3 ".to_vec();
    info.extend_from_slice(label.as_bytes());
    info.extend_from_slice(ctx);
    let mut out = [0u8; 32];
    tp::hkdf_expand(k, &info, &mut out).unwrap();
    out
}

fn ascii(b: &[u8]) -> &str {
    let s = std::str::from_utf8(b).unwrap();
    assert!(s.is_ascii());
    s
}

fn pattern(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| {
            u8::try_from(i % 251)
                .unwrap()
                .wrapping_mul(7)
                .wrapping_add(seed)
        })
        .collect()
}

fn session_keys(out: &mut Out, prefix: &str, k: &SessionKeys) {
    out.hex(&format!("{prefix}_ctl_r2t"), k.ctl_r2t());
    out.hex(&format!("{prefix}_ctl_t2r"), k.ctl_t2r());
    out.hex(&format!("{prefix}_med_r2t"), k.med_r2t());
    out.hex(&format!("{prefix}_med_t2r"), k.med_t2r());
    out.hex(&format!("{prefix}_rekey"), k.rekey());
    out.hex(&format!("{prefix}_psk_next"), k.psk_next());
    out.hex(&format!("{prefix}_fingerprint"), k.fingerprint());
    out.hex(&format!("{prefix}_code"), k.code());
}

fn same(a: &SessionKeys, b: &SessionKeys) -> bool {
    a.ctl_r2t() == b.ctl_r2t()
        && a.ctl_t2r() == b.ctl_t2r()
        && a.med_r2t() == b.med_r2t()
        && a.med_t2r() == b.med_t2r()
        && a.rekey() == b.rekey()
        && a.psk_next() == b.psk_next()
        && a.fingerprint() == b.fingerprint()
        && a.code() == b.code()
}

fn command_bytes(c: &Command<'_>) -> (u8, Vec<u8>) {
    let mut buf = [0u8; COMMAND_MAX];
    let n = c.write(&mut buf).unwrap();
    (c.ty(), buf[..n].to_vec())
}

/// Every vector, in the order of the file.
fn generate() -> String {
    let mut out = Out(String::new());
    out.note("WFSS and WFSS-control: test vectors, version 1 of the protocol.");
    out.note(LICENSE_LINE);
    out.note(
        "\n\
         Section 41 of WFSS_PROTOCOL.md describes this file. Format: lines\n\
         \"name = value\" in sections \"[name]\"; lines starting with '#' are\n\
         comments. A value is lower-case hex (bytes in their order on the\n\
         wire), a decimal integer, or an ASCII text in double quotes. A hex\n\
         value longer than 24 bytes starts on the next line and goes on in\n\
         lines of 32 bytes indented by 4 spaces; the value is their\n\
         concatenation. An empty value has nothing after the '='.\n\
         \n\
         Random bytes. Each side draws from its own deterministic stream\n\
         (test only, never in an application): block i is SHA-256(SHA-256(\n\
         label) || u64 i big-endian), i from 0, and each draw takes the next\n\
         bytes of the concatenated blocks. Every draw is also written out,\n\
         with a name, in the order in which it is taken.\n\
         \n\
         Generated by the reference implementation.",
    );

    // The pair. Device A is R (it opens), device B is T.
    let p = paired();
    let st = Statics {
        s_i: p.pub_a,
        s_r: p.pub_b,
    };
    let k_fix = [0x33u8; 32];
    out.section(
        "pair",
        "One pair of WFAS v3, slot 0 on both devices. A opens (R), B answers\n\
         (T): s_i is the static public key of A, s_r that of B. The static\n\
         private keys, K_fix and the entry keys never leave the library in\n\
         an application; they are given here so that every key can be\n\
         derived again. The entry key of a device is the current key of\n\
         its own entry (section 4.2).",
    );
    out.hex("k_fix", &k_fix);
    out.hex("a_static_private", &[0x11; 32]);
    out.hex("a_static_public", &p.pub_a);
    out.hex("b_static_private", &[0x22; 32]);
    out.hex("b_static_public", &p.pub_b);
    let entry_a: [u8; 32] = p.rec_a[..32].try_into().unwrap();
    let entry_b: [u8; 32] = p.rec_b[..32].try_into().unwrap();
    out.hex("a_entry_key", &entry_a);
    out.hex("b_entry_key", &entry_b);
    out.note("Section 4.1: KDF3(K_fix, label || context).");
    for (name, label) in [
        ("k_tag_hello", "wfss1 tag hello"),
        ("k_tag_init", "wfss1 tag i"),
        ("k_hint", "wfss1 hint"),
        ("k_hctr", "wfss1 hctr"),
        ("k_mac_r", "wfss1 mac r"),
    ] {
        let mut a = [0u8; 32];
        let mut b = [0u8; 32];
        p.a.ext_derive(0, label.as_bytes(), b"", &mut a).unwrap();
        p.b.ext_derive(0, label.as_bytes(), b"", &mut b).unwrap();
        assert_eq!(a, b, "{label}");
        assert_eq!(a, kdf3(&k_fix, label, b""), "{label}");
        out.hex(name, &a);
    }
    let psk_ab = psk0(&p.a, 0, &st).unwrap();
    let back = Statics {
        s_i: p.pub_b,
        s_r: p.pub_a,
    };
    let psk_ba = psk0(&p.a, 0, &back).unwrap();
    assert_eq!(psk_ab.expose(), psk0(&p.b, 0, &st).unwrap().expose());
    assert_eq!(
        *psk_ab.expose(),
        kdf3(&k_fix, "wfss1 psk", &[p.pub_a, p.pub_b].concat())
    );
    assert_eq!(
        *psk_ba.expose(),
        kdf3(&k_fix, "wfss1 psk", &[p.pub_b, p.pub_a].concat())
    );
    out.note("psk0 of the chain opened by A (context s_i || s_r = A || B), and of\nthe chain opened by B (context B || A).");
    out.hex("psk0_a_opens", psk_ab.expose());
    out.hex("psk0_b_opens", psk_ba.expose());
    out.note("Section 4.2: K_mac1 = KDF3(entry key of the receiver, \"wfss1 mac1\").");
    let mut to_b = [0u8; 32];
    p.a.ext_mac1_out(0, &mut to_b).unwrap();
    let mut b_in = [0u8; 32];
    let mut pairs = 0u64;
    p.b.ext_mac1_in(0, &mut b_in, &mut pairs).unwrap();
    assert_eq!(to_b, b_in);
    assert_eq!(to_b, kdf3(&entry_b, "wfss1 mac1", b""));
    let mut to_a = [0u8; 32];
    p.b.ext_mac1_out(0, &mut to_a).unwrap();
    assert_eq!(to_a, kdf3(&entry_a, "wfss1 mac1", b""));
    out.hex("k_mac1_to_b", &to_b);
    out.hex("k_mac1_to_a", &to_a);
    out.note("Section 6.5: the pair code.");
    out.text(
        "pair_code",
        ascii(&archive::pair_code(&p.pub_a, &p.pub_b).unwrap()),
    );

    // Hello and hints.
    let r_keys = PairKeys::derive(&p.a, 0).unwrap();
    let r_mac1 = Mac1Key::out(&p.a, 0).unwrap();
    let t_keys = PairKeys::derive(&p.b, 0).unwrap();
    out.section(
        "hints",
        "Section 13.3: hint(n) = MAC16(K_hint, s_i || s_r || u64 n).",
    );
    for (name, n) in [("hint_1", 1u64), ("hint_2", 2), ("hint_2_pow_62", 1 << 62)] {
        out.hex(name, &hint(&t_keys, &st, n).unwrap());
    }
    out.section(
        "hello",
        "Section 8.3: two Hellos of A to B. The first is the one of the\n\
         handshake below: counter 1, its random field the first draw of the\n\
         stream of R, label \"vector R\". The second has counter 4242 and the\n\
         random field 09 x 8.",
    );
    let mut rr = Recorder::new("vector R");
    let mut random = [0u8; 8];
    rr.fill(&mut random).unwrap();
    let hello = build_hello(&r_keys, &r_mac1, &st, 1, &random).unwrap();
    out.num("hello_counter", 1);
    out.hex("hello_random", &random);
    out.hex("hello", &hello.to_bytes());
    let hello2 = build_hello(&r_keys, &r_mac1, &st, 4242, &[9; 8]).unwrap();
    out.num("hello2_counter", 4242);
    out.hex("hello2", &hello2.to_bytes());
    rr.draws.clear();

    // The handshake.
    out.section(
        "handshake",
        "Sections 8.4 to 8.7, 9 and 10: the handshake of the Hello above, KK\n\
         with psk0_a_opens as the psk of R and as cur of T (no cand). The\n\
         stream of T has the label \"vector T\"; its first draw is the\n\
         challenge. Draws of R, in order: the request of the Init, the\n\
         ephemeral X25519 private key e, the 64 bytes of ML-KEM-768 key\n\
         generation (d || z of FIPS 203 ML-KEM.KeyGen_internal). Draws of\n\
         T: the challenge, its ephemeral private key, the 32 bytes m of\n\
         ML-KEM.Encaps_internal. The payloads are given in clear.",
    );
    let mut rt = Recorder::new("vector T");
    let mut challenge = [0u8; 32];
    rt.fill(&mut challenge).unwrap();
    let ch = Challenge { challenge };
    let prol = prologue(&hello.nonce_r(), &challenge);
    let payload = InitPayload {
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
        multicast: true,
        confirmation: [0; 16],
    };
    let input = InitInput {
        pair: 0,
        statics: st,
        prologue: &prol,
        psk: psk_ab.expose(),
        payload: &payload,
        keys: &r_keys,
        mac1: &r_mac1,
    };
    let (init, state) = Initiator::start(&p.a, &input, &mut rr).unwrap();
    let init_bytes = init.to_bytes();
    let init = Init::parse(&init_bytes).unwrap();
    let InitRead::Matched(side) =
        Responder::read(&p.b, 0, &st, &prol, &init, psk_ab.expose(), None).unwrap()
    else {
        panic!("the psk must match");
    };
    let resp_payload = RespPayload {
        outcome: Outcome::Accepted,
        session: Some(Session {
            flows: Flows {
                video: true,
                audio: true,
                control: true,
            },
            codec: 1,
            multicast: true,
            video_datagram: 1200,
            media_index: 77,
            audio: Some(Audio {
                bitrate: 128_000,
                frame_ms: 20,
                channels: 2,
                datagram: 376,
            }),
            local_addr: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 192, 168, 1, 20],
            local_port: 14114,
        }),
        confirmation: [0; 16],
        t_max: 7,
    };
    let (resp, t_session) = side
        .respond(&t_keys, &st, &prol, &init_bytes, &resp_payload, &mut rt)
        .unwrap();
    let resp_bytes = resp.to_bytes();
    let done = state
        .finish(&p.a, 0, &r_keys, &Resp::parse(&resp_bytes).unwrap())
        .unwrap();
    assert!(same(&done.keys, &t_session));
    out.hex("psk", psk_ab.expose());
    write_draws(&mut out, "t_draw", &rt.draws[..1], &[("challenge", 32)]);
    out.hex("challenge_message", &ch.to_bytes());
    out.hex("prologue", &prol);
    rr.write(
        &mut out,
        "r_draw",
        &[("request", 16), ("e", 32), ("mlkem_keygen", 64)],
    );
    out.hex("init_payload", &*payload.to_bytes());
    out.hex("init", &init_bytes);
    write_draws(
        &mut out,
        "t_draw",
        &rt.draws[1..],
        &[("e", 32), ("mlkem_encaps", 32)],
    );
    out.hex("resp_payload", &*resp_payload.to_bytes());
    out.hex("resp", &resp_bytes);
    out.note("Section 10: the keys of the session, the same on both sides.");
    session_keys(&mut out, "session", &t_session);
    out.note("Section 8.8: the Refuse T would send for this Init instead of the\nResp.");
    out.hex(
        "refuse",
        &build_refuse(&t_keys, &st, &prol, &init_bytes)
            .unwrap()
            .to_bytes(),
    );

    // The control records.
    let k = &t_session;
    out.section(
        "records",
        "Sections 18 and 19: the first record of each direction (counter 0),\n\
         its 240 bytes in clear and the 256 bytes sealed with ctl t2r or\n\
         ctl r2t. The GROUP inside is the one of the section group below.",
    );
    let mut rg = Recorder::new("vector group");
    let mut group_key = [0u8; 32];
    let mut tag_key = [0u8; 32];
    rg.fill(&mut group_key).unwrap();
    rg.fill(&mut tag_key).unwrap();
    let group = GroupFrame {
        group: 0x1A2B_3C4D,
        epoch: 1,
        next: 0,
        key: &group_key,
        tag_key: &tag_key,
        slot: 5,
        addr: GroupAddr::V4([239, 255, 10, 20]),
        dg: 576,
    };
    let group_bytes = group.encode().unwrap();
    let mut w = RecordWriter::new(Dir::T);
    w.push(&Frame::Ping([0xA1, 0xB2, 0xC3, 0xD4])).unwrap();
    w.push(&Frame::Group(&group_bytes)).unwrap();
    w.push(&Frame::Config(Config {
        configuration: 1,
        codec: 1,
        width: 1920,
        height: 1080,
        rotation: 0,
        fps: 60,
    }))
    .unwrap();
    w.push(&Frame::Clock {
        video: 1_000_000,
        audio: 48_000,
    })
    .unwrap();
    let pt_t = w.finish().unwrap();
    let rec_t = Channel::new(k.ctl_t2r()).seal(&pt_t).unwrap();
    out.note(
        "T to R: PING a1b2c3d4, GROUP, CONFIG 1 (H.264, 1920 x 1080, 0, 60),\nCLOCK 1000000 48000.",
    );
    out.hex("t2r_plain", &*pt_t);
    out.hex("t2r_record", &rec_t);
    let commands = [
        Command::MouseAbs {
            x: 0x8000,
            y: 0x4000,
        },
        Command::Button {
            button: 1,
            down: true,
        },
        Command::Button {
            button: 1,
            down: false,
        },
        Command::Key {
            code: 0x0004,
            down: true,
        },
        Command::Key {
            code: 0x0004,
            down: false,
        },
        Command::Text {
            last: true,
            piece: "Ciao, WFSS!",
        },
    ];
    let bodies: Vec<(u8, Vec<u8>)> = commands.iter().map(command_bytes).collect();
    let mut w = RecordWriter::new(Dir::R);
    w.push(&Frame::Pong([0xA1, 0xB2, 0xC3, 0xD4])).unwrap();
    w.push(&Frame::GroupAck {
        group: 0x1A2B_3C4D,
        epoch: 1,
    })
    .unwrap();
    for (ty, body) in &bodies {
        w.push(&Frame::Command { ty: *ty, body }).unwrap();
    }
    let pt_r = w.finish().unwrap();
    let rec_r = Channel::new(k.ctl_r2t()).seal(&pt_r).unwrap();
    out.note(
        "R to T: PONG a1b2c3d4, GROUP_ACK, then the commands MOUSE_ABS 32768\n\
         16384, BUTTON 1 down and up, KEY 0x0004 (a) down and up, TEXT last\n\
         \"Ciao, WFSS!\".",
    );
    out.hex("r2t_plain", &*pt_r);
    out.hex("r2t_record", &rec_r);
    let mut ch2 = Channel::new(k.ctl_t2r());
    let _ = ch2.seal(&pt_t).unwrap();
    out.note("The same clear bytes of T in its second record (counter 1).");
    out.hex("t2r_record_1", &ch2.seal(&pt_t).unwrap());

    // The commands, one by one, and their checks.
    out.section(
        "commands",
        "Section 33.1: type and content of each command, as in the record\n\
         above, and of the others.",
    );
    let more = [
        Command::MouseRel { dx: -5, dy: 4096 },
        Command::Scroll { v: -120, h: 240 },
        Command::ReleaseAll,
        Command::VideoWanted(true),
    ];
    for (i, c) in commands.iter().chain(more.iter()).enumerate() {
        let (ty, body) = command_bytes(c);
        out.num(&format!("command_{i}_type"), u64::from(ty));
        out.hex(&format!("command_{i}_body"), &body);
    }
    out.note("Section 31.2: the code of a request with K_code = session_code.");
    for epoch in [1u16, 2, 0xFFFF] {
        out.num(
            &format!("request_code_epoch_{epoch}"),
            u64::from(request_code(k.code(), epoch).unwrap()),
        );
    }

    // The text filter.
    out.section(
        "text",
        "Section 33.7: a text before and after the filter (the bytes of its\n\
         UTF-8), and section 33.9: the cost in tokens of the text after it.",
    );
    let raw = "Ciao\u{7}mondo\u{202E}!\u{1F600}\u{E000}x\u{378}e\u{301}\u{FEFF}\u{A0}";
    let kept = filter(raw);
    out.hex("text_in", raw.as_bytes());
    out.hex("text_out", kept.as_str().as_bytes());
    out.num("text_cost", u64::from(text_cost(kept.len())));

    // A rekey.
    out.section(
        "rekey",
        "Section 22: rekey number 1 of the session above, with psk =\n\
         session_rekey; the new media index of R 0x0a0b0c0d, that of T\n\
         0x0e0f1011. Streams \"vector rekey R\" and \"vector rekey T\". Draws of\n\
         R: e, the 64 bytes of ML-KEM key generation; of T: f, the 32 bytes\n\
         of encapsulation.",
    );
    let mut kr = Recorder::new("vector rekey R");
    let mut kt = Recorder::new("vector rekey T");
    let (msg_r, init_k) = RekeyInitiator::start(1, k.rekey(), 0x0A0B_0C0D, &mut kr).unwrap();
    let (idx_r, msg_t, keys_t) = rekey_respond(1, k.rekey(), &msg_r, 0x0E0F_1011, &mut kt).unwrap();
    assert_eq!(idx_r, 0x0A0B_0C0D);
    let (idx_t, keys_r) = init_k.finish(&msg_t).unwrap();
    assert_eq!(idx_t, 0x0E0F_1011);
    assert_eq!(keys_r.ctl_r2t(), keys_t.ctl_r2t());
    assert_eq!(keys_r.rekey(), keys_t.rekey());
    kr.write(&mut out, "r_draw", &[("e", 32), ("mlkem_keygen", 64)]);
    kt.write(&mut out, "t_draw", &[("f", 32), ("mlkem_encaps", 32)]);
    out.hex("prologue", &wfss_core::rekey::prologue(1));
    out.hex("message_r", &msg_r[..]);
    out.hex("message_t", &msg_t[..]);
    out.hex("new_ctl_r2t", keys_t.ctl_r2t());
    out.hex("new_ctl_t2r", keys_t.ctl_t2r());
    out.hex("new_med_r2t", keys_t.med_r2t());
    out.hex("new_med_t2r", keys_t.med_t2r());
    out.hex("new_rekey", keys_t.rekey());

    // Media, unicast.
    out.section(
        "unicast",
        "Sections 23 to 25: datagrams of the session above (before the rekey).\n\
         T to R with med t2r and the index of R, 0x01020304: a VIDEO with D =\n\
         576 (F = 518) carrying a whole frame of 40 bytes, counter 0; an\n\
         AUDIO of A = 376 (128 kbit/s, 20 ms), counter 1. R to T with med\n\
         r2t and the index of T, 77: a REPORT, counter 0. The frame and the\n\
         Opus bytes are a fixed pattern: byte i is (i mod 251) x 7 + seed,\n\
         modulo 256, with the seed given.",
    );
    let frame = pattern(40, 1);
    let head = VideoHead {
        config: 1,
        flags: media::flags::KEYFRAME,
        frame: 0,
        fragment: 0,
        len: 40,
        capture: 1_000_000,
    };
    let mut vpt = vec![0u8; 576 - 32];
    encode_video(5000, &head, &frame, 518, &mut vpt).unwrap();
    let mut tx = UnicastTx::new(k.med_t2r(), 0x0102_0304);
    let mut video = vec![0u8; 576];
    assert_eq!(tx.seal(&vpt, &mut video).unwrap(), 0);
    out.note("VIDEO: sent 5000, configuration 1, keyframe, frame 0, fragment 0,\nL 40, capture 1000000; frame: pattern seed 1.");
    out.hex("video_plain", &vpt);
    out.hex("video", &video);
    let opus = pattern(320, 2);
    let mut apt = vec![0u8; 376 - 32];
    encode_audio(
        25_000,
        &media::Audio {
            epoch: 1,
            position: 960,
            capture: 1_020_000,
            opus: &opus,
        },
        &mut apt,
    )
    .unwrap();
    let mut audio = vec![0u8; 376];
    assert_eq!(tx.seal(&apt, &mut audio).unwrap(), 1);
    out.note("AUDIO: sent 25000, epoch 1, position 960, capture 1020000; Opus\nframe: pattern seed 2, 320 bytes.");
    out.hex("audio_plain", &apt);
    out.hex("audio", &audio);
    let report = Report {
        highest: 0,
        received: 1,
        lost: 0,
        bytes: 576,
        interval: 50,
        queue: 0,
        echo: 5000,
        held: 3,
        last_frame: 0,
    };
    let rpt = encode_to_t(7000, &ToT::Report(report)).unwrap();
    let mut rtx = UnicastTx::new(k.med_r2t(), 77);
    let mut rdg = vec![0u8; 256];
    assert_eq!(rtx.seal(&rpt, &mut rdg).unwrap(), 0);
    out.note("REPORT: sent 7000, highest 0, received 1, lost 0, bytes 576,\ninterval 50, queue 0, echo 5000, held 3, last frame 0.");
    out.hex("report_plain", &rpt);
    out.hex("report", &rdg);

    // Media, group.
    out.section(
        "group",
        "Section 27: GROUP of the record above (id 0x1a2b3c4d, epoch 1, next\n\
         0, slot 5, 239.255.10.20, Dg 576); its two keys are the first two\n\
         draws of the stream \"vector group\". Then the datagram of the group\n\
         with counter 0 carrying the VIDEO above in Dg = 576 (Fg = 386):\n\
         slot 5 has its tag; the 15 free slots take, in the order of the\n\
         slots, the next 15 draws of 8 bytes.",
    );
    out.hex("group_key", &group_key);
    out.hex("tag_key", &tag_key);
    out.hex("group_frame", &*group_bytes);
    let mut gpt = vec![0u8; 576 - 164];
    encode_video(5000, &head, &frame, 386, &mut gpt).unwrap();
    let mut gtx = GroupTx::new(0x1A2B_3C4D, 1, &group_key, 0);
    gtx.set_slot(5, Some(&tag_key)).unwrap();
    rg.draws.clear();
    let mut gdg = vec![0u8; 576];
    assert_eq!(gtx.seal(&gpt, &mut rg, &mut gdg).unwrap(), 0);
    assert_eq!(rg.draws.len(), 15);
    for (i, d) in rg.draws.iter().enumerate() {
        assert_eq!(d.len(), 8);
        let slot = if i < 5 { i } else { i + 1 };
        out.hex(&format!("draw_slot_{slot}"), d);
    }
    out.hex("group_video_plain", &gpt);
    out.hex("group_video", &gdg);

    // The archive.
    out.section(
        "archive",
        "Sections 6.3 to 6.7: the WFSS record of the pair on A, new at a\n\
         pairing where B declared the name \"Office PC\" (both chains with cur\n\
         = psk0 of their direction), the default settings with the\n\
         interface wlan0, an image with that pair, and the archive file of\n\
         that image with K_arch = 66 x 32 and salt = 77 x 32. The WFAS v3\n\
         device record (40 bytes) and pair record (420 bytes) are opaque to\n\
         WFSS: here they are stand-ins, 5a x 40 and a5 x 420. Last, the\n\
         name of the temporary file for the random bytes 0123456789abcdef.\n\
         Then the same record with the screen \"always\", control without\n\
         confirmation for at most 4 hours, also while A is in use (bytes\n\
         788 to 791: 02 02 02 01), and the settings with the switch of\n\
         control without confirmation on (byte 1, bit 5).",
    );
    let mut declared = [0u8; 32];
    declared[..9].copy_from_slice(b"Office PC");
    let record = archive::new_pair(&p.a, 0, Some(&declared)).unwrap();
    out.hex("pair_record", &*record.to_bytes());
    assert_eq!(record.permissions(), Permissions::PAIRED);
    let mut free = archive::new_pair(&p.a, 0, Some(&declared)).unwrap();
    free.set_permissions(&Permissions {
        screen: Screen::Always,
        control: Control::Unattended,
        limit: Limit::Hours4,
        while_used: true,
    })
    .unwrap();
    let free_bytes = free.to_bytes();
    assert_eq!(&free_bytes[788..792], &[2, 2, 2, 1]);
    out.hex("pair_record_without_confirmation", &*free_bytes);
    let mut settings = Settings::default();
    let mut ifname = [0u8; IFNAME_LEN];
    ifname[..5].copy_from_slice(b"wlan0");
    settings.interfaces[0] = ifname;
    settings.interface_count = 1;
    out.hex("settings", &settings.to_bytes());
    let mut image = vec![0u8; image_len(1).unwrap()];
    let v3_pair = [0xA5u8; 420];
    write_image(&mut image, &[0x5A; 40], &settings, &[(&v3_pair, &record)]).unwrap();
    out.hex("image", &image);
    let file = archive::seal(&[0x66; 32], &[0x77; 32], &image).unwrap();
    assert_eq!(
        archive::open(&[0x66; 32], &file).unwrap().expose(),
        &image[..]
    );
    out.hex("archive_file", &file);
    let switched = Settings {
        unattended: true,
        ..settings.clone()
    };
    out.hex("settings_without_confirmation", &switched.to_bytes());
    out.text(
        "tmp_name",
        ascii(&archive::tmp_name(&[
            0x01, 0x23, 0x45, 0x67, 0x89, 0xAB, 0xCD, 0xEF,
        ])),
    );

    out.line("");
    out.0
}

#[test]
fn vectors() {
    let text = generate();
    assert!(text.is_ascii());
    assert!(text.lines().all(|l| l.len() <= 80), "a line over 80");
    if std::env::var_os("WFSS_WRITE_VECTORS").is_some() {
        std::fs::write(FILE, &text).unwrap();
        return;
    }
    let file = std::fs::read_to_string(FILE).unwrap();
    for (n, (a, b)) in text.lines().zip(file.lines()).enumerate() {
        assert_eq!(a, b, "line {} of WFSS_VECTORS.txt", n + 1);
    }
    assert_eq!(text, file, "WFSS_VECTORS.txt: length");
}

/// The same vectors twice: nothing depends on the time or on the order of
/// the tests.
#[test]
fn vectors_are_deterministic() {
    assert_eq!(generate(), generate());
}
