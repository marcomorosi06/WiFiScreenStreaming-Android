// Constant-time comparisons. Every comparison of a MAC, a tag, a hint, a
// psk or a fingerprint in WFSS goes through these functions (section 14 of
// the specification). The time depends only on the lengths, which
// are public; `black_box` on the accumulator at every step keeps the
// optimizer from turning the loop into an early exit.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Constant-time equality and zero test.

use core::hint::black_box;

/// True if `a` and `b` are equal. Slices of different lengths are unequal;
/// the lengths are public, the contents are not.
#[must_use]
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut acc: u8 = 0;
    for (x, y) in a.iter().zip(b) {
        acc = black_box(acc | (x ^ y));
    }
    black_box(acc) == 0
}

/// True if every byte of `a` is zero.
#[must_use]
pub fn ct_is_zero(a: &[u8]) -> bool {
    let mut acc: u8 = 0;
    for x in a {
        acc = black_box(acc | x);
    }
    black_box(acc) == 0
}

/// True if `v` equals one of `set`, without stopping at the first match:
/// every element is compared.
#[must_use]
pub fn ct_in<const N: usize>(v: &[u8; N], set: &[[u8; N]]) -> bool {
    let mut found: u8 = 0;
    for s in set {
        found = black_box(found | u8::from(ct_eq(v, s)));
    }
    black_box(found) != 0
}

#[cfg(test)]
mod tests {
    use super::{ct_eq, ct_in, ct_is_zero};

    #[test]
    fn equality_and_zero() {
        assert!(ct_eq(b"abc", b"abc"));
        assert!(!ct_eq(b"abc", b"abd"));
        assert!(!ct_eq(b"abc", b"ab"));
        assert!(ct_eq(b"", b""));
        assert!(ct_is_zero(&[0u8; 32]));
        assert!(!ct_is_zero(&[0, 0, 1]));
        assert!(ct_is_zero(&[]));
        assert!(ct_in(&[1u8, 2], &[[0, 0], [1, 2]]));
        assert!(!ct_in(&[1u8, 3], &[[0, 0], [1, 2]]));
        assert!(!ct_in(&[1u8, 3], &[]));
    }
}
