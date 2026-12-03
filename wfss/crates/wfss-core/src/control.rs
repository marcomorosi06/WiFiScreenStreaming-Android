// What both sides of WFSS-control compute in the same way (part 5 of the
// specification): the code of a request (section 31.2),
// the cost of a text in tokens (section 33.9), and the filter of a
// text with the Unicode tables (section 33.7), which R applies before it
// sends and T before it injects.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The code of a request, the cost of a text, the filter of a text.

use alloc::string::String;

use wfss_wire::text;

use crate::Error;
use crate::consts::{CONTROL_CODE_MOD, TEXT_BYTES_PER_TOKEN};
use crate::crypto::hmac;
use crate::secret::SecretText;

/// The code of a request: u32 of the first 4 bytes of HMAC-SHA256(K_code,
/// epoch u16 big-endian), big-endian, modulo 1000; shown with 3 digits.
pub fn request_code(k_code: &[u8; 32], epoch: u16) -> Result<u16, Error> {
    let mut tag = [0u8; 32];
    hmac(k_code, &[&epoch.to_be_bytes()], &mut tag)?;
    let (first, _) = tag.split_first_chunk::<4>().ok_or(Error::State)?;
    let v = u32::from_be_bytes(*first) % CONTROL_CODE_MOD;
    u16::try_from(v).map_err(|_| Error::State)
}

/// The tokens of a whole text of `len` bytes: ceil(len / 4), at least 1.
#[must_use]
pub fn text_cost(len: usize) -> u16 {
    let t = len.div_ceil(TEXT_BYTES_PER_TOKEN).max(1);
    u16::try_from(t).unwrap_or(u16::MAX)
}

/// The text without the characters that close and those not assigned in
/// the version of the tables: what R sends, and what T injects of a text
/// that passed the checks of its pieces. Built in a buffer of the length of
/// `s`, which it never passes: no copy is left by a reallocation.
#[must_use]
pub fn filter(s: &str) -> SecretText {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().filter(|&c| text::kept(c)) {
        out.push(c);
    }
    SecretText::new(out)
}
