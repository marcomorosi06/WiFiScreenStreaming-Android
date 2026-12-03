// A fixed-size secret that erases itself when dropped (zeroize, volatile
// writes) and has neither Clone nor Debug, so it cannot be copied or printed
// by accident. A copy, where the protocol needs one, is explicit
// (`duplicate`). `SecretBytes` is the same for a buffer whose length is
// known only at run time (the image of the archive): it is allocated once
// at its length and never grows, so erasing its bytes erases all of it.
//
// The activity of the control (the texts the person types, a password among
// them) is kept as the keys are (section 0.2 of the specification):
// `SecretText` holds a text and `SecretVec` gathers the pieces of one; each
// is allocated once, with a capacity it never goes past (so no copy is left
// behind by a reallocation), erases its whole buffer, spare capacity
// included, when dropped, and `Debug` does not show it.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Self-erasing secrets.

use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use zeroize::Zeroize;

use crate::Error;
use crate::ct::ct_eq;

/// `N` secret bytes.
pub struct Secret<const N: usize>([u8; N]);

impl<const N: usize> Secret<N> {
    /// All zero, to be filled in place.
    #[must_use]
    pub fn zero() -> Self {
        Self([0; N])
    }

    /// Takes the bytes; the caller erases its own copy if it has one.
    #[must_use]
    pub fn new(bytes: [u8; N]) -> Self {
        Self(bytes)
    }

    /// The bytes, read only.
    #[must_use]
    pub fn expose(&self) -> &[u8; N] {
        &self.0
    }

    /// The bytes, to be written in place.
    pub fn expose_mut(&mut self) -> &mut [u8; N] {
        &mut self.0
    }

    /// An explicit copy.
    #[must_use]
    pub fn duplicate(&self) -> Self {
        Self(self.0)
    }
}

impl<const N: usize> Drop for Secret<N> {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl<const N: usize> Zeroize for Secret<N> {
    fn zeroize(&mut self) {
        self.0.zeroize();
    }
}

/// Secret bytes of a length known at run time, allocated once, erased when
/// dropped.
pub struct SecretBytes(Vec<u8>);

impl SecretBytes {
    /// `len` zero bytes, to be filled in place.
    #[must_use]
    pub fn zero(len: usize) -> Self {
        Self(vec![0; len])
    }

    /// The bytes, read only.
    #[must_use]
    pub fn expose(&self) -> &[u8] {
        &self.0
    }

    /// The bytes, to be written in place. The length never changes.
    pub fn expose_mut(&mut self) -> &mut [u8] {
        &mut self.0
    }

    /// An explicit copy.
    #[must_use]
    pub fn duplicate(&self) -> Self {
        Self(self.0.clone())
    }
}

impl Drop for SecretBytes {
    fn drop(&mut self) {
        self.0.as_mut_slice().zeroize();
    }
}

/// Erase every byte of `v`, its spare capacity included.
fn erase_all(v: &mut Vec<u8>) {
    let cap = v.capacity();
    // Within the capacity: no reallocation, the same buffer.
    v.resize(cap, 0);
    v.as_mut_slice().zeroize();
    v.clear();
}

/// A text of the person (the activity of the control): erased when
/// dropped, never shown by `Debug`, compared in constant time.
#[derive(Default)]
pub struct SecretText(String);

impl SecretText {
    /// A copy of `s`, in a buffer of exactly its length.
    #[must_use]
    pub fn copy_of(s: &str) -> Self {
        let mut t = String::with_capacity(s.len());
        t.push_str(s);
        Self(t)
    }

    /// Takes `s`; the caller built it without growing past its first
    /// capacity (or accepts that a reallocation left a copy).
    #[must_use]
    pub fn new(s: String) -> Self {
        Self(s)
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Its length in bytes.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// A copy of exactly its length, erased as the original is.
impl Clone for SecretText {
    fn clone(&self) -> Self {
        Self::copy_of(&self.0)
    }
}

impl From<&str> for SecretText {
    fn from(s: &str) -> Self {
        Self::copy_of(s)
    }
}

impl Drop for SecretText {
    fn drop(&mut self) {
        let mut v = core::mem::take(&mut self.0).into_bytes();
        erase_all(&mut v);
    }
}

impl core::fmt::Debug for SecretText {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("SecretText(..)")
    }
}

impl PartialEq for SecretText {
    fn eq(&self, other: &Self) -> bool {
        ct_eq(self.0.as_bytes(), other.0.as_bytes())
    }
}

impl Eq for SecretText {}

/// Bytes gathered piece by piece up to a capacity fixed at the start: never
/// reallocated, erased when dropped, never shown by `Debug`.
pub struct SecretVec(Vec<u8>, usize);

impl SecretVec {
    /// An empty buffer that holds at most `cap` bytes. The allocator may
    /// give more room; the limit is `cap` all the same.
    #[must_use]
    pub fn with_capacity(cap: usize) -> Self {
        Self(Vec::with_capacity(cap), cap)
    }

    /// Append `b`; [`Error::Full`] past `cap`, and nothing changes. Within
    /// `cap` the buffer is never reallocated.
    pub fn push(&mut self, b: &[u8]) -> Result<(), Error> {
        let limit = self.1.min(self.0.capacity());
        let free = limit.saturating_sub(self.0.len());
        if b.len() > free {
            return Err(Error::Full);
        }
        self.0.extend_from_slice(b);
        Ok(())
    }

    /// The bytes.
    #[must_use]
    pub fn as_slice(&self) -> &[u8] {
        &self.0
    }

    /// Their number.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// None yet.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl Drop for SecretVec {
    fn drop(&mut self) {
        erase_all(&mut self.0);
    }
}

impl core::fmt::Debug for SecretVec {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("SecretVec(..)")
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test code")]
mod tests {
    extern crate std;

    use super::{SecretText, SecretVec};
    use crate::Error;

    #[test]
    fn texts_are_hidden_and_never_grow() {
        let t = SecretText::copy_of("hunter2");
        assert_eq!(t.as_str(), "hunter2");
        assert_eq!(std::format!("{t:?}"), "SecretText(..)");
        assert_eq!(t, SecretText::from("hunter2"));
        assert_ne!(t, SecretText::from("hunter3"));
        assert_eq!(t.len(), 7);
        let mut v = SecretVec::with_capacity(8);
        v.push(b"abc").unwrap();
        v.push(b"defgh").unwrap();
        let before = v.as_slice().as_ptr();
        assert_eq!(v.push(b"i"), Err(Error::Full));
        assert_eq!(v.as_slice(), b"abcdefgh");
        assert_eq!(v.as_slice().as_ptr(), before, "never reallocated");
        assert_eq!(std::format!("{v:?}"), "SecretVec(..)");
    }
}
