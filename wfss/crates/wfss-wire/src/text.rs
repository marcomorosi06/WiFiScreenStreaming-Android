// The characters of TEXT (section 33.7 of the specification): the
// class of each code point from the tables of the Unicode Character
// Database 18.0.0 (unicode.rs, written by tools/gen_unicode.py), not from
// those of the system. A piece of TEXT is valid UTF-8 by itself and carries
// no character that closes (section 33.2); a character not
// assigned in that version is skipped when the text is applied.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The classes of the characters of TEXT.

use crate::unicode::{DANGER, UNASSIGNED};

/// The class of a character of TEXT.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// Letters, marks, numbers, punctuation, symbols, space (Zs), line feed,
    /// tab, ZWNJ and ZWJ.
    Allowed,
    /// Closes with BYE 4: controls, the other format characters, private
    /// use, surrogates, line and paragraph separators.
    Danger,
    /// Not assigned in the version of the tables: skipped.
    Unassigned,
}

fn within(table: &[(u32, u32)], cp: u32) -> bool {
    // The ranges are sorted and disjoint: the last range that starts at or
    // before cp is the only one that can hold it.
    let n = table.partition_point(|&(a, _)| a <= cp);
    n.checked_sub(1)
        .and_then(|i| table.get(i))
        .is_some_and(|&(_, b)| cp <= b)
}

/// The class of a character.
#[must_use]
pub fn class(c: char) -> Class {
    let cp = u32::from(c);
    if within(&DANGER, cp) {
        Class::Danger
    } else if within(&UNASSIGNED, cp) {
        Class::Unassigned
    } else {
        Class::Allowed
    }
}

/// A piece of TEXT as the field checks want it: valid UTF-8 by itself and
/// without a character that closes. `None` otherwise.
#[must_use]
pub fn piece(bytes: &[u8]) -> Option<&str> {
    let s = core::str::from_utf8(bytes).ok()?;
    if s.chars().any(|c| class(c) == Class::Danger) {
        None
    } else {
        Some(s)
    }
}

/// Whether R sends this character, and T applies it: allowed, not skipped.
#[must_use]
pub fn kept(c: char) -> bool {
    class(c) == Class::Allowed
}
