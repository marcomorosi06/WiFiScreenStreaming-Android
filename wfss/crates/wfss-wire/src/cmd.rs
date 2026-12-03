// The commands `01` to `08` of R (section 33 of the specification):
// their fields and the limits of section 33.2, which are
// checks of the record (section 19.1): a command outside them closes with
// BYE 4 in every state. `ctl::parse` checks every command with `parse`.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The commands of WFSS-control.

use crate::WireError;
use crate::codec::Reader;
use crate::ctl::{TEXT_PIECE_MAX, ty};
use crate::hid;
use crate::text;

/// `MOUSE_ABS`.
pub const MOUSE_ABS: u8 = 0x01;
/// `MOUSE_REL`.
pub const MOUSE_REL: u8 = 0x02;
/// BUTTON.
pub const BUTTON: u8 = 0x03;
/// SCROLL.
pub const SCROLL: u8 = 0x04;
/// KEY.
pub const KEY: u8 = 0x05;
/// TEXT.
pub const TEXT: u8 = ty::TEXT;
/// `RELEASE_ALL`.
pub const RELEASE_ALL: u8 = 0x07;
/// `VIDEO_WANTED`.
pub const VIDEO_WANTED: u8 = 0x08;

/// The largest step of `MOUSE_REL`, either sign.
pub const MOUSE_REL_MAX: i16 = 4096;
/// The largest SCROLL, either sign.
pub const SCROLL_MAX: i16 = 1920;
/// The highest button.
pub const BUTTON_MAX: u8 = 5;
/// The flag of the last piece of a text.
pub const TEXT_LAST: u8 = 0x01;
/// The longest command: TEXT with a piece of 220 bytes.
pub const COMMAND_MAX: usize = 1 + TEXT_PIECE_MAX;

/// A command, with its fields checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command<'a> {
    /// `MOUSE_ABS`: 0 to 65535 on the rectangle of the video.
    MouseAbs {
        /// Horizontal.
        x: u16,
        /// Vertical.
        y: u16,
    },
    /// `MOUSE_REL`, logical pixels, each from -4096 to 4096.
    MouseRel {
        /// Horizontal.
        dx: i16,
        /// Vertical.
        dy: i16,
    },
    /// BUTTON.
    Button {
        /// 1 left, 2 middle, 3 right, 4 back, 5 forward.
        button: u8,
        /// Down (1) or up (0).
        down: bool,
    },
    /// SCROLL, in 1/120 of a notch, each from -1920 to 1920.
    Scroll {
        /// Vertical, positive down.
        v: i16,
        /// Horizontal, positive right.
        h: i16,
    },
    /// KEY: a usage of the list of `hid`.
    Key {
        /// The usage.
        code: u16,
        /// Down (1) or up (0).
        down: bool,
    },
    /// A piece of TEXT.
    Text {
        /// The last piece of the text.
        last: bool,
        /// The piece: valid UTF-8, without a character that closes.
        piece: &'a str,
    },
    /// `RELEASE_ALL`.
    ReleaseAll,
    /// `VIDEO_WANTED`.
    VideoWanted(bool),
}

fn state(v: u8) -> Result<bool, WireError> {
    match v {
        0 => Ok(false),
        1 => Ok(true),
        _ => Err(WireError::Range),
    }
}

fn bounded(v: i16, max: i16) -> Result<i16, WireError> {
    if (-max..=max).contains(&v) {
        Ok(v)
    } else {
        Err(WireError::Range)
    }
}

fn i16_of(r: &mut Reader<'_>) -> Result<i16, WireError> {
    Ok(i16::from_be_bytes(r.u16()?.to_be_bytes()))
}

/// The command of type `t` with content `body`, its length and its fields
/// checked.
pub fn parse(t: u8, body: &[u8]) -> Result<Command<'_>, WireError> {
    let mut r = Reader::new(body);
    let c = match t {
        MOUSE_ABS => Command::MouseAbs {
            x: r.u16()?,
            y: r.u16()?,
        },
        MOUSE_REL => Command::MouseRel {
            dx: bounded(i16_of(&mut r)?, MOUSE_REL_MAX)?,
            dy: bounded(i16_of(&mut r)?, MOUSE_REL_MAX)?,
        },
        BUTTON => {
            let button = r.u8()?;
            if !(1..=BUTTON_MAX).contains(&button) {
                return Err(WireError::Range);
            }
            Command::Button {
                button,
                down: state(r.u8()?)?,
            }
        }
        SCROLL => Command::Scroll {
            v: bounded(i16_of(&mut r)?, SCROLL_MAX)?,
            h: bounded(i16_of(&mut r)?, SCROLL_MAX)?,
        },
        KEY => {
            let code = r.u16()?;
            if !hid::allowed(code) {
                return Err(WireError::Range);
            }
            Command::Key {
                code,
                down: state(r.u8()?)?,
            }
        }
        TEXT => {
            let flags = r.u8()?;
            if flags & !TEXT_LAST != 0 {
                return Err(WireError::Reserved);
            }
            let rest = body.get(1..).ok_or(WireError::Length)?;
            if rest.is_empty() || rest.len() > TEXT_PIECE_MAX {
                return Err(WireError::Length);
            }
            r.skip(rest.len())?;
            Command::Text {
                last: flags & TEXT_LAST != 0,
                piece: text::piece(rest).ok_or(WireError::Range)?,
            }
        }
        RELEASE_ALL => Command::ReleaseAll,
        VIDEO_WANTED => Command::VideoWanted(state(r.u8()?)?),
        _ => return Err(WireError::Header),
    };
    r.end()?;
    Ok(c)
}

impl Command<'_> {
    /// The type of the frame.
    #[must_use]
    pub fn ty(&self) -> u8 {
        match self {
            Self::MouseAbs { .. } => MOUSE_ABS,
            Self::MouseRel { .. } => MOUSE_REL,
            Self::Button { .. } => BUTTON,
            Self::Scroll { .. } => SCROLL,
            Self::Key { .. } => KEY,
            Self::Text { .. } => TEXT,
            Self::ReleaseAll => RELEASE_ALL,
            Self::VideoWanted(_) => VIDEO_WANTED,
        }
    }

    /// Whether this is an input command (`01` to `06`), under the rules of
    /// the epoch.
    #[must_use]
    pub fn input(&self) -> bool {
        !matches!(self, Self::ReleaseAll | Self::VideoWanted(_))
    }

    /// The content of the frame into `out`; its length. The fields are
    /// checked as `parse` checks them.
    pub fn write(&self, out: &mut [u8; COMMAND_MAX]) -> Result<usize, WireError> {
        let mut n = 0usize;
        let mut put = |b: &[u8]| -> Result<(), WireError> {
            let end = n.checked_add(b.len()).ok_or(WireError::Length)?;
            out.get_mut(n..end)
                .ok_or(WireError::Length)?
                .copy_from_slice(b);
            n = end;
            Ok(())
        };
        match *self {
            Self::MouseAbs { x, y } => {
                put(&x.to_be_bytes())?;
                put(&y.to_be_bytes())?;
            }
            Self::MouseRel { dx, dy } => {
                put(&bounded(dx, MOUSE_REL_MAX)?.to_be_bytes())?;
                put(&bounded(dy, MOUSE_REL_MAX)?.to_be_bytes())?;
            }
            Self::Button { button, down } => {
                if !(1..=BUTTON_MAX).contains(&button) {
                    return Err(WireError::Range);
                }
                put(&[button, u8::from(down)])?;
            }
            Self::Scroll { v, h } => {
                put(&bounded(v, SCROLL_MAX)?.to_be_bytes())?;
                put(&bounded(h, SCROLL_MAX)?.to_be_bytes())?;
            }
            Self::Key { code, down } => {
                if !hid::allowed(code) {
                    return Err(WireError::Range);
                }
                put(&code.to_be_bytes())?;
                put(&[u8::from(down)])?;
            }
            Self::Text { last, piece } => {
                let b = piece.as_bytes();
                if b.is_empty() || b.len() > TEXT_PIECE_MAX {
                    return Err(WireError::Length);
                }
                if text::piece(b).is_none() {
                    return Err(WireError::Range);
                }
                put(&[if last { TEXT_LAST } else { 0 }])?;
                put(b)?;
            }
            Self::ReleaseAll => {}
            Self::VideoWanted(on) => put(&[u8::from(on)])?,
        }
        Ok(n)
    }
}
