// The key codes of KEY (section 33.4 of the specification): the
// usages of the keyboard page (0x07) of the USB HID Usage Tables that a KEY
// may carry, 0x04 to 0x65 and 0xE0 to 0xE7, each with the evdev code that
// T gives the RemoteDesktop portal. The table is the same as `hid_keyboard`
// of the Linux kernel (drivers/hid/hid-input.c) for these usages; the
// rows are written from the usage names, and tools/spec_consts_check.py
// checks them against the table of the specification.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The key codes of KEY: USB HID usages to evdev codes.

/// Every usage a KEY may carry, in order, with its evdev code (one row per
/// usage, as `tools/spec_consts_check.py` reads them).
#[rustfmt::skip]
pub const KEYS: [(u8, u16); 106] = [
    (0x04, 30), // KEY_A
    (0x05, 48), // KEY_B
    (0x06, 46), // KEY_C
    (0x07, 32), // KEY_D
    (0x08, 18), // KEY_E
    (0x09, 33), // KEY_F
    (0x0A, 34), // KEY_G
    (0x0B, 35), // KEY_H
    (0x0C, 23), // KEY_I
    (0x0D, 36), // KEY_J
    (0x0E, 37), // KEY_K
    (0x0F, 38), // KEY_L
    (0x10, 50), // KEY_M
    (0x11, 49), // KEY_N
    (0x12, 24), // KEY_O
    (0x13, 25), // KEY_P
    (0x14, 16), // KEY_Q
    (0x15, 19), // KEY_R
    (0x16, 31), // KEY_S
    (0x17, 20), // KEY_T
    (0x18, 22), // KEY_U
    (0x19, 47), // KEY_V
    (0x1A, 17), // KEY_W
    (0x1B, 45), // KEY_X
    (0x1C, 21), // KEY_Y
    (0x1D, 44), // KEY_Z
    (0x1E, 2), // KEY_1
    (0x1F, 3), // KEY_2
    (0x20, 4), // KEY_3
    (0x21, 5), // KEY_4
    (0x22, 6), // KEY_5
    (0x23, 7), // KEY_6
    (0x24, 8), // KEY_7
    (0x25, 9), // KEY_8
    (0x26, 10), // KEY_9
    (0x27, 11), // KEY_0
    (0x28, 28), // KEY_ENTER
    (0x29, 1), // KEY_ESC
    (0x2A, 14), // KEY_BACKSPACE
    (0x2B, 15), // KEY_TAB
    (0x2C, 57), // KEY_SPACE
    (0x2D, 12), // KEY_MINUS
    (0x2E, 13), // KEY_EQUAL
    (0x2F, 26), // KEY_LEFTBRACE
    (0x30, 27), // KEY_RIGHTBRACE
    (0x31, 43), // KEY_BACKSLASH
    (0x32, 43), // KEY_BACKSLASH
    (0x33, 39), // KEY_SEMICOLON
    (0x34, 40), // KEY_APOSTROPHE
    (0x35, 41), // KEY_GRAVE
    (0x36, 51), // KEY_COMMA
    (0x37, 52), // KEY_DOT
    (0x38, 53), // KEY_SLASH
    (0x39, 58), // KEY_CAPSLOCK
    (0x3A, 59), // KEY_F1
    (0x3B, 60), // KEY_F2
    (0x3C, 61), // KEY_F3
    (0x3D, 62), // KEY_F4
    (0x3E, 63), // KEY_F5
    (0x3F, 64), // KEY_F6
    (0x40, 65), // KEY_F7
    (0x41, 66), // KEY_F8
    (0x42, 67), // KEY_F9
    (0x43, 68), // KEY_F10
    (0x44, 87), // KEY_F11
    (0x45, 88), // KEY_F12
    (0x46, 99), // KEY_SYSRQ
    (0x47, 70), // KEY_SCROLLLOCK
    (0x48, 119), // KEY_PAUSE
    (0x49, 110), // KEY_INSERT
    (0x4A, 102), // KEY_HOME
    (0x4B, 104), // KEY_PAGEUP
    (0x4C, 111), // KEY_DELETE
    (0x4D, 107), // KEY_END
    (0x4E, 109), // KEY_PAGEDOWN
    (0x4F, 106), // KEY_RIGHT
    (0x50, 105), // KEY_LEFT
    (0x51, 108), // KEY_DOWN
    (0x52, 103), // KEY_UP
    (0x53, 69), // KEY_NUMLOCK
    (0x54, 98), // KEY_KPSLASH
    (0x55, 55), // KEY_KPASTERISK
    (0x56, 74), // KEY_KPMINUS
    (0x57, 78), // KEY_KPPLUS
    (0x58, 96), // KEY_KPENTER
    (0x59, 79), // KEY_KP1
    (0x5A, 80), // KEY_KP2
    (0x5B, 81), // KEY_KP3
    (0x5C, 75), // KEY_KP4
    (0x5D, 76), // KEY_KP5
    (0x5E, 77), // KEY_KP6
    (0x5F, 71), // KEY_KP7
    (0x60, 72), // KEY_KP8
    (0x61, 73), // KEY_KP9
    (0x62, 82), // KEY_KP0
    (0x63, 83), // KEY_KPDOT
    (0x64, 86), // KEY_102ND
    (0x65, 127), // KEY_COMPOSE
    (0xE0, 29), // KEY_LEFTCTRL
    (0xE1, 42), // KEY_LEFTSHIFT
    (0xE2, 56), // KEY_LEFTALT
    (0xE3, 125), // KEY_LEFTMETA
    (0xE4, 97), // KEY_RIGHTCTRL
    (0xE5, 54), // KEY_RIGHTSHIFT
    (0xE6, 100), // KEY_RIGHTALT
    (0xE7, 126), // KEY_RIGHTMETA
];

/// The first modifier (Left Control); the modifiers are 0xE0 to 0xE7.
pub const MODIFIER_FIRST: u16 = 0xE0;
/// The last modifier (Right GUI).
pub const MODIFIER_LAST: u16 = 0xE7;
/// Left Control.
pub const LEFT_CTRL: u16 = 0xE0;
/// Left Alt.
pub const LEFT_ALT: u16 = 0xE2;
/// Left GUI (Super).
pub const LEFT_GUI: u16 = 0xE3;
/// Right Control.
pub const RIGHT_CTRL: u16 = 0xE4;
/// Right Alt.
pub const RIGHT_ALT: u16 = 0xE6;
/// Right GUI (Super).
pub const RIGHT_GUI: u16 = 0xE7;
/// Backspace.
pub const BACKSPACE: u16 = 0x2A;
/// F1; F1 to F12 are 0x3A to 0x45.
pub const F1: u16 = 0x3A;
/// F12.
pub const F12: u16 = 0x45;
/// Print Screen (`SysRq` with Alt).
pub const PRINT_SCREEN: u16 = 0x46;
/// Delete.
pub const DELETE: u16 = 0x4C;
/// Keypad . and Delete (Delete with Num Lock off).
pub const KEYPAD_DELETE: u16 = 0x63;

/// The evdev codes of the buttons of BUTTON (section 33.4):
/// 1 left `BTN_LEFT`, 2 middle `BTN_MIDDLE`, 3 right `BTN_RIGHT`, 4 back
/// `BTN_SIDE`, 5 forward `BTN_EXTRA`.
#[rustfmt::skip]
pub const BUTTONS: [(u8, u16); 5] = [
    (1, 0x110), // BTN_LEFT
    (2, 0x112), // BTN_MIDDLE
    (3, 0x111), // BTN_RIGHT
    (4, 0x113), // BTN_SIDE
    (5, 0x114), // BTN_EXTRA
];

/// The evdev code of a button, `None` outside 1 to 5.
#[must_use]
pub fn button(b: u8) -> Option<u16> {
    BUTTONS.iter().find(|&&(k, _)| k == b).map(|&(_, e)| e)
}

/// Whether a KEY may carry this code.
#[must_use]
pub fn allowed(code: u16) -> bool {
    (0x04..=0x65).contains(&code) || (MODIFIER_FIRST..=MODIFIER_LAST).contains(&code)
}

/// The evdev code of a usage, `None` outside the list.
#[must_use]
pub fn evdev(code: u16) -> Option<u16> {
    let u = u8::try_from(code).ok()?;
    KEYS.iter().find(|&&(k, _)| k == u).map(|&(_, e)| e)
}

/// Whether the code is a modifier.
#[must_use]
pub fn modifier(code: u16) -> bool {
    (MODIFIER_FIRST..=MODIFIER_LAST).contains(&code)
}
