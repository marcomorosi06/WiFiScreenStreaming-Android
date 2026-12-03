// Thin helpers over the primitives of wfas3-sys (section 3 of the
// specification): HMAC-SHA256 and SHA-256 over several parts, MAC16, the HKDF
// of Noise (salt = ck, empty info), HKDF0 (no salt), X25519 with the all-zero
// check, ChaCha20-Poly1305 with the nonce of section 3.2. Every intermediate
// secret is erased before return.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

use wfas3_sys::tp;
use zeroize::{Zeroize, Zeroizing};

use crate::Error;
use crate::ct::ct_is_zero;
use crate::secret::Secret;

/// The longest concatenation any MAC or hash of WFSS covers: the MAC of T
/// on a Resp, 69 + 1364 + 64 + 1220 = 2717 bytes.
const PARTS_MAX: usize = 4096;

/// The concatenation of the parts of a MAC or a hash. Only the bytes
/// written are erased when it is dropped: erasing the 4096 bytes every time
/// cost more than the HMAC of a Hello, on the path of the entry of T.
struct Scratch {
    buf: [u8; PARTS_MAX],
    used: usize,
}

impl Scratch {
    /// Concatenate `parts`.
    fn of(parts: &[&[u8]]) -> Result<Self, Error> {
        let mut s = Self {
            buf: [0u8; PARTS_MAX],
            used: 0,
        };
        for p in parts {
            let end = s.used.checked_add(p.len()).ok_or(Error::State)?;
            s.buf
                .get_mut(s.used..end)
                .ok_or(Error::State)?
                .copy_from_slice(p);
            s.used = end;
        }
        Ok(s)
    }

    fn bytes(&self) -> &[u8] {
        self.buf.get(..self.used).unwrap_or(&[])
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Some(b) = self.buf.get_mut(..self.used) {
            b.zeroize();
        }
    }
}

/// HMAC-SHA256 of the concatenation of `parts`.
pub(crate) fn hmac(key: &[u8], parts: &[&[u8]], out: &mut [u8; 32]) -> Result<(), Error> {
    let buf = Scratch::of(parts)?;
    tp::hmac_sha256(key, buf.bytes(), out)?;
    Ok(())
}

/// The first 16 bytes of the HMAC (`MAC16`, section 3.1).
pub(crate) fn mac16(key: &[u8], parts: &[&[u8]]) -> Result<[u8; 16], Error> {
    let mut full = Zeroizing::new([0u8; 32]);
    hmac(key, parts, &mut full)?;
    let (head, _) = full.split_first_chunk::<16>().ok_or(Error::State)?;
    Ok(*head)
}

/// SHA-256 of the concatenation of `parts`.
pub(crate) fn sha256(parts: &[&[u8]]) -> Result<[u8; 32], Error> {
    let buf = Scratch::of(parts)?;
    let mut out = [0u8; 32];
    tp::sha256(buf.bytes(), &mut out)?;
    Ok(out)
}

/// The HKDF of Noise: RFC 5869 with salt = `ck` and empty info, `out.len()`
/// bytes (64 or 96).
pub(crate) fn hkdf_noise(ck: &[u8; 32], ikm: &[u8], out: &mut [u8]) -> Result<(), Error> {
    let mut prk = Secret::<32>::zero();
    tp::hkdf_extract(ck, ikm, prk.expose_mut())?;
    tp::hkdf_expand(prk.expose(), b"", out)?;
    Ok(())
}

/// `HKDF0(ikm, info, L)` of section 3.2: no salt (32 zero bytes).
pub(crate) fn hkdf0(ikm: &[u8; 32], info: &[u8], out: &mut [u8]) -> Result<(), Error> {
    let mut prk = Secret::<32>::zero();
    tp::hkdf_extract(&[0u8; 32], ikm, prk.expose_mut())?;
    tp::hkdf_expand(prk.expose(), info, out)?;
    Ok(())
}

/// X25519 with an ephemeral private key; an all-zero output is an error
/// and leaves `out` zero.
pub(crate) fn x25519(
    private: &[u8; 32],
    public: &[u8; 32],
    out: &mut [u8; 32],
) -> Result<(), Error> {
    tp::x25519(private, public, out)?;
    check_dh(out)
}

/// The all-zero check of every Diffie-Hellman output (section 3.1).
pub(crate) fn check_dh(out: &mut [u8; 32]) -> Result<(), Error> {
    if ct_is_zero(out) {
        out.zeroize();
        return Err(Error::Zero);
    }
    Ok(())
}

/// The nonce of section 3.2: four zero bytes, then n big-endian.
fn nonce(n: u64) -> [u8; 12] {
    let mut out = [0u8; 12];
    let (_, tail) = out.split_at_mut(4);
    tail.copy_from_slice(&n.to_be_bytes());
    out
}

/// `Seal(k, n, ad, pt)`: `out` is the ciphertext followed by the 16-byte
/// tag, so `pt.len() + 16` bytes.
pub(crate) fn seal(
    key: &[u8; 32],
    n: u64,
    ad: &[u8],
    pt: &[u8],
    out: &mut [u8],
) -> Result<(), Error> {
    let len = pt.len();
    if out.len() != len.checked_add(16).ok_or(Error::State)? {
        return Err(Error::State);
    }
    let (ct, tag) = out.split_at_mut(len);
    let tag: &mut [u8; 16] = tag.try_into().map_err(|_| Error::State)?;
    tp::aead_seal(key, &nonce(n), ad, pt, ct, tag)?;
    Ok(())
}

/// `Open(k, n, ad, ct)`: `ct` is the ciphertext with its tag; `out` gets
/// the plaintext, or is left zero on failure.
pub(crate) fn open(
    key: &[u8; 32],
    n: u64,
    ad: &[u8],
    ct: &[u8],
    out: &mut [u8],
) -> Result<(), Error> {
    let len = ct.len().checked_sub(16).ok_or(Error::Auth)?;
    if out.len() != len {
        return Err(Error::State);
    }
    let (body, tag) = ct.split_at(len);
    let tag: &[u8; 16] = tag.try_into().map_err(|_| Error::State)?;
    match tp::aead_open(key, &nonce(n), ad, body, tag, out) {
        Ok(()) => Ok(()),
        Err(e) => {
            out.zeroize();
            Err(e.into())
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test code")]
mod tests {
    use super::nonce;

    #[test]
    fn nonce_is_big_endian() {
        assert_eq!(nonce(1), [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
        assert_eq!(nonce(0x0102), [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2]);
    }
}
