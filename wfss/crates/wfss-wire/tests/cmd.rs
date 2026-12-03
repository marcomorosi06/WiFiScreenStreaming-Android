// Tests of the commands of WFSS-control (section 33 of the
// specification): the fields and limits of section 33.2, the key codes of
// section 33.4 and the classes of TEXT of section 33.7.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::too_many_lines,
    missing_docs,
    reason = "test code"
)]

use wfss_wire::WireError;
use wfss_wire::cmd::{self, COMMAND_MAX, Command};
use wfss_wire::ctl::{self, Dir, Frame, RecordWriter};
use wfss_wire::hid;
use wfss_wire::text::{self, Class};
use wfss_wire::unicode::{DANGER, UNASSIGNED, VERSION};

fn written(c: &Command<'_>) -> Vec<u8> {
    let mut out = [0u8; COMMAND_MAX];
    let n = c.write(&mut out).expect("a valid command");
    out[..n].to_vec()
}

#[test]
fn every_command_is_written_and_read_again() {
    let cases = [
        Command::MouseAbs { x: 0, y: 65535 },
        Command::MouseRel {
            dx: -4096,
            dy: 4096,
        },
        Command::Button {
            button: 1,
            down: true,
        },
        Command::Button {
            button: 5,
            down: false,
        },
        Command::Scroll { v: -1920, h: 1920 },
        Command::Key {
            code: 0x04,
            down: true,
        },
        Command::Key {
            code: 0xE7,
            down: false,
        },
        Command::Text {
            last: true,
            piece: "caf\u{e9}\t\n\u{200d}",
        },
        Command::Text {
            last: false,
            piece: "x",
        },
        Command::ReleaseAll,
        Command::VideoWanted(false),
        Command::VideoWanted(true),
    ];
    for c in cases {
        let body = written(&c);
        assert_eq!(cmd::parse(c.ty(), &body), Ok(c));
        // And as a frame of a record of R.
        let mut w = RecordWriter::new(Dir::R);
        w.push(&Frame::Command {
            ty: c.ty(),
            body: &body,
        })
        .expect("the record takes it");
        let pt = w.finish().expect("a record");
        let frames: Vec<_> = ctl::parse(Dir::R, &pt).expect("parses").collect();
        assert_eq!(
            frames,
            vec![Frame::Command {
                ty: c.ty(),
                body: &body
            }]
        );
    }
}

#[test]
fn input_commands_are_01_to_06() {
    let input = [
        Command::MouseAbs { x: 0, y: 0 },
        Command::MouseRel { dx: 0, dy: 0 },
        Command::Button {
            button: 1,
            down: true,
        },
        Command::Scroll { v: 0, h: 0 },
        Command::Key {
            code: 4,
            down: true,
        },
        Command::Text {
            last: true,
            piece: "a",
        },
    ];
    for c in input {
        assert!(c.input(), "{c:?}");
    }
    assert!(!Command::ReleaseAll.input());
    assert!(!Command::VideoWanted(true).input());
}

#[test]
fn the_exact_bytes_of_each_command() {
    assert_eq!(
        written(&Command::MouseAbs {
            x: 0x1234,
            y: 0xABCD
        }),
        [0x12, 0x34, 0xAB, 0xCD]
    );
    assert_eq!(
        written(&Command::MouseRel { dx: -1, dy: 2 }),
        [0xFF, 0xFF, 0x00, 0x02]
    );
    assert_eq!(
        written(&Command::Button {
            button: 3,
            down: true
        }),
        [3, 1]
    );
    assert_eq!(
        written(&Command::Scroll { v: 120, h: -120 }),
        [0x00, 0x78, 0xFF, 0x88]
    );
    assert_eq!(
        written(&Command::Key {
            code: 0x4C,
            down: true
        }),
        [0x00, 0x4C, 1]
    );
    assert_eq!(
        written(&Command::Text {
            last: true,
            piece: "ab"
        }),
        [1, b'a', b'b']
    );
    assert_eq!(written(&Command::ReleaseAll), [0u8; 0]);
    assert_eq!(written(&Command::VideoWanted(true)), [1]);
}

#[test]
fn values_outside_their_limits_are_refused() {
    let bad: [(u8, &[u8], WireError); 22] = [
        (cmd::MOUSE_ABS, &[0, 0, 0], WireError::Length),
        (cmd::MOUSE_ABS, &[0, 0, 0, 0, 0], WireError::Length),
        (cmd::MOUSE_REL, &[0xEF, 0xFF, 0, 0], WireError::Range),
        (cmd::MOUSE_REL, &[0, 0, 0x10, 0x01], WireError::Range),
        (cmd::BUTTON, &[0, 1], WireError::Range),
        (cmd::BUTTON, &[6, 1], WireError::Range),
        (cmd::BUTTON, &[1, 2], WireError::Range),
        (cmd::SCROLL, &[0x07, 0x81, 0, 0], WireError::Range),
        (cmd::SCROLL, &[0, 0, 0xF8, 0x7F], WireError::Range),
        (cmd::KEY, &[0x00, 0x03, 1], WireError::Range),
        (cmd::KEY, &[0x00, 0x66, 1], WireError::Range),
        (cmd::KEY, &[0x00, 0xA4, 1], WireError::Range),
        (cmd::KEY, &[0x00, 0xDF, 1], WireError::Range),
        (cmd::KEY, &[0x00, 0xE8, 1], WireError::Range),
        (cmd::KEY, &[0x01, 0x04, 1], WireError::Range),
        (cmd::KEY, &[0x00, 0x04, 2], WireError::Range),
        (cmd::TEXT, &[0], WireError::Length),
        (cmd::TEXT, &[2, b'a'], WireError::Reserved),
        (cmd::TEXT, &[0x81, b'a'], WireError::Reserved),
        (cmd::TEXT, &[1, 0xC3], WireError::Range),
        (cmd::VIDEO_WANTED, &[2], WireError::Range),
        (cmd::RELEASE_ALL, &[0], WireError::Length),
    ];
    for (t, body, e) in bad {
        assert_eq!(cmd::parse(t, body), Err(e), "type {t:02x} body {body:02x?}");
    }
    // 221 bytes of text.
    let mut long = vec![0u8; 222];
    long[1..].fill(b'a');
    assert_eq!(cmd::parse(cmd::TEXT, &long), Err(WireError::Length));
    assert!(cmd::parse(cmd::TEXT, &long[..221]).is_ok());
    // The limits themselves pass.
    for body in [[0xF0u8, 0x00, 0x10, 0x00], [0x10, 0x00, 0xF0, 0x00]] {
        assert!(cmd::parse(cmd::MOUSE_REL, &body).is_ok());
    }
    for body in [[0xF8u8, 0x80, 0x07, 0x80], [0x07, 0x80, 0xF8, 0x80]] {
        assert!(cmd::parse(cmd::SCROLL, &body).is_ok());
    }
    // The writer refuses the same values.
    let mut out = [0u8; COMMAND_MAX];
    for c in [
        Command::MouseRel { dx: 4097, dy: 0 },
        Command::MouseRel { dx: 0, dy: -4097 },
        Command::Scroll { v: 1921, h: 0 },
        Command::Scroll { v: 0, h: -1921 },
        Command::Button {
            button: 0,
            down: true,
        },
        Command::Button {
            button: 6,
            down: true,
        },
        Command::Key {
            code: 0x66,
            down: true,
        },
        Command::Text {
            last: true,
            piece: "",
        },
        Command::Text {
            last: true,
            piece: "a\u{202e}b",
        },
    ] {
        assert!(c.write(&mut out).is_err(), "{c:?}");
    }
    let long = "a".repeat(221);
    assert!(
        Command::Text {
            last: true,
            piece: &long
        }
        .write(&mut out)
        .is_err()
    );
}

#[test]
fn a_record_with_a_command_outside_its_limits_does_not_parse() {
    // Built by hand: the writer would refuse it.
    let mut pt = [0u8; ctl::PLAIN_LEN];
    pt[..5].copy_from_slice(&[0x05, 3, 0x00, 0x66, 1]);
    assert!(ctl::parse(Dir::R, &pt).is_err());
    pt[..5].copy_from_slice(&[0x05, 3, 0x00, 0x65, 1]);
    assert!(ctl::parse(Dir::R, &pt).is_ok());
    // A CONTROL_STATE above 9.
    let mut pt = [0u8; ctl::PLAIN_LEN];
    pt[..5].copy_from_slice(&[0x31, 3, 10, 0, 1]);
    assert!(ctl::parse(Dir::T, &pt).is_err());
    pt[2] = 9;
    assert!(ctl::parse(Dir::T, &pt).is_ok());
    // A TEXT with a bidirectional control.
    let mut pt = [0u8; ctl::PLAIN_LEN];
    pt[..6].copy_from_slice(&[0x06, 4, 1, 0xE2, 0x80, 0xAE]);
    assert!(ctl::parse(Dir::R, &pt).is_err());
    // ZWJ passes.
    pt[..6].copy_from_slice(&[0x06, 4, 1, 0xE2, 0x80, 0x8D]);
    assert!(ctl::parse(Dir::R, &pt).is_ok());
}

#[test]
fn the_key_codes() {
    assert_eq!(hid::KEYS.len(), 106);
    let usages: Vec<u16> = hid::KEYS.iter().map(|&(u, _)| u16::from(u)).collect();
    let want: Vec<u16> = (0x04..=0x65).chain(0xE0..=0xE7).collect();
    assert_eq!(usages, want);
    for code in 0..=0xFFFFu16 {
        assert_eq!(hid::allowed(code), want.contains(&code), "{code:#x}");
        assert_eq!(hid::evdev(code).is_some(), hid::allowed(code), "{code:#x}");
        assert_eq!(
            hid::modifier(code),
            (0xE0..=0xE7).contains(&code),
            "{code:#x}"
        );
    }
    // A few of the table (input-event-codes.h of Linux).
    for (u, e) in [
        (0x04, 30),
        (0x1D, 44),
        (0x1E, 2),
        (0x27, 11),
        (0x28, 28),
        (0x29, 1),
        (0x2A, 14),
        (0x31, 43),
        (0x32, 43),
        (0x3A, 59),
        (0x44, 87),
        (0x45, 88),
        (0x46, 99),
        (0x4C, 111),
        (0x52, 103),
        (0x63, 83),
        (0x64, 86),
        (0x65, 127),
        (0xE0, 29),
        (0xE3, 125),
        (0xE6, 100),
        (0xE7, 126),
    ] {
        assert_eq!(hid::evdev(u), Some(e), "{u:#x}");
    }
    // The buttons (section 33.4).
    assert_eq!(
        (1..=6u8).map(hid::button).collect::<Vec<_>>(),
        vec![
            Some(0x110),
            Some(0x112),
            Some(0x111),
            Some(0x113),
            Some(0x114),
            None
        ]
    );
    assert_eq!(hid::button(0), None);
    // Distinct evdev codes but for 0x31 and 0x32.
    let mut codes: Vec<u16> = hid::KEYS.iter().map(|&(_, e)| e).collect();
    codes.sort_unstable();
    codes.dedup();
    assert_eq!(codes.len(), 105);
}

#[test]
fn the_unicode_tables_are_sorted_and_disjoint() {
    assert_eq!(VERSION, (18, 0, 0));
    for table in [&DANGER[..], &UNASSIGNED[..]] {
        for w in table.windows(2) {
            assert!(w[0].0 <= w[0].1 && w[0].1 < w[1].0, "{w:x?}");
        }
        assert!(table.iter().all(|&(a, b)| a <= b && b <= 0x10_FFFF));
    }
    // No code point in both.
    for &(a, b) in &DANGER {
        for &(c, d) in &UNASSIGNED {
            assert!(b < c || d < a, "{a:x}..{b:x} and {c:x}..{d:x}");
        }
    }
}

#[test]
fn the_classes_of_text() {
    let allowed = [
        'a',
        'Z',
        '0',
        ' ',
        '\t',
        '\n',
        '\u{e9}',
        '\u{3042}',
        '\u{1f600}',
        '\u{200c}',
        '\u{200d}',
        '\u{301}',
        '\u{a0}',
        '\u{20ac}',
        '.',
        '\u{5d0}',
    ];
    for c in allowed {
        assert_eq!(text::class(c), Class::Allowed, "{c:?}");
        assert!(text::kept(c));
    }
    let danger = [
        '\0',
        '\r',
        '\u{1b}',
        '\u{7f}',
        '\u{85}',
        '\u{ad}',
        '\u{61c}',
        '\u{200b}',
        '\u{200e}',
        '\u{200f}',
        '\u{2028}',
        '\u{2029}',
        '\u{202a}',
        '\u{202e}',
        '\u{2066}',
        '\u{2069}',
        '\u{feff}',
        '\u{e000}',
        '\u{f8ff}',
        '\u{e0001}',
        '\u{e0020}',
        '\u{e007f}',
        '\u{f0000}',
        '\u{10fffd}',
    ];
    for c in danger {
        assert_eq!(text::class(c), Class::Danger, "{c:?}");
        assert!(!text::kept(c));
    }
    let unassigned = [
        '\u{378}',
        '\u{fdd0}',
        '\u{fffe}',
        '\u{ffff}',
        '\u{10ffff}',
        '\u{e0080}',
    ];
    for c in unassigned {
        assert_eq!(text::class(c), Class::Unassigned, "{c:?}");
        assert!(!text::kept(c));
    }
    // The edges of every range of the tables, and one past them.
    for &(a, b) in &DANGER {
        for cp in [a, b] {
            if let Some(c) = char::from_u32(cp) {
                assert_eq!(text::class(c), Class::Danger, "{cp:x}");
            }
        }
    }
    for &(a, b) in &UNASSIGNED {
        for cp in [a, b] {
            let c = char::from_u32(cp).expect("not a surrogate");
            assert_eq!(text::class(c), Class::Unassigned, "{cp:x}");
        }
        if let Some(c) = b.checked_add(1).and_then(char::from_u32) {
            assert_ne!(text::class(c), Class::Unassigned, "{:x}", b + 1);
        }
        if let Some(c) = a.checked_sub(1).and_then(char::from_u32) {
            assert_ne!(text::class(c), Class::Unassigned, "{:x}", a - 1);
        }
    }
    assert_eq!(text::piece(b"ok \xe2\x80\x8d"), Some("ok \u{200d}"));
    assert_eq!(text::piece(b"\xcd\xb8"), Some("\u{378}"));
    assert_eq!(text::piece(b"a\rb"), None);
    assert_eq!(text::piece(b"\xff"), None);
    assert_eq!(text::piece(b"\xe2\x80"), None);
}
