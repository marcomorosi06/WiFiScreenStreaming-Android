// Safe wrappers of the primitives of WFAS v3 (wfas_tp.h): fixed-size
// arrays and checked lengths in, the C call, nothing else. Secrets are
// written into buffers of the caller, which owns and erases them.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Primitives of WFAS v3: SHA-256, HMAC-SHA256, HKDF-SHA256, X25519,
//! ChaCha20-Poly1305 and ML-KEM-768.

use zeroize::Zeroize;

use crate::Error;
use crate::consts::{MLKEM_CT, MLKEM_PK, MLKEM_SK};
use crate::ffi;

/// Largest output of HKDF-Expand with SHA-256 (RFC 5869: 255 blocks).
pub const HKDF_MAX: usize = 255 * 32;

fn len32(n: usize) -> Result<u32, Error> {
    u32::try_from(n).map_err(|_| Error::Length)
}

/// SHA-256 of `data`.
pub fn sha256(data: &[u8], out: &mut [u8; 32]) -> Result<(), Error> {
    let n = len32(data.len())?;
    // SAFETY: out is 32 writable bytes; data is n readable bytes.
    unsafe { ffi::wfas_tp_sha256(out.as_mut_ptr(), data.as_ptr(), n) };
    Ok(())
}

/// HMAC-SHA256 of `msg` with `key`.
pub fn hmac_sha256(key: &[u8], msg: &[u8], out: &mut [u8; 32]) -> Result<(), Error> {
    let kn = len32(key.len())?;
    let mn = len32(msg.len())?;
    // SAFETY: out is 32 writable bytes; key and msg are readable for their lengths.
    unsafe { ffi::wfas_tp_hmac_sha256(out.as_mut_ptr(), key.as_ptr(), kn, msg.as_ptr(), mn) };
    Ok(())
}

/// HKDF-Extract with SHA-256 (RFC 5869).
pub fn hkdf_extract(salt: &[u8], ikm: &[u8], prk: &mut [u8; 32]) -> Result<(), Error> {
    let sn = len32(salt.len())?;
    let inn = len32(ikm.len())?;
    // SAFETY: prk is 32 writable bytes; salt and ikm are readable for their lengths.
    unsafe { ffi::wfas_tp_hkdf_extract(prk.as_mut_ptr(), salt.as_ptr(), sn, ikm.as_ptr(), inn) };
    Ok(())
}

/// HKDF-Expand with SHA-256 (RFC 5869): fills `okm`, 1 to 8160 bytes.
pub fn hkdf_expand(prk: &[u8; 32], info: &[u8], okm: &mut [u8]) -> Result<(), Error> {
    if okm.is_empty() || okm.len() > HKDF_MAX {
        return Err(Error::Length);
    }
    let on = len32(okm.len())?;
    let inn = len32(info.len())?;
    // SAFETY: okm is on writable bytes (1..=8160, the precondition of HACL*);
    // prk is 32 readable bytes; info is readable for its length.
    unsafe { ffi::wfas_tp_hkdf_expand(okm.as_mut_ptr(), on, prk.as_ptr(), info.as_ptr(), inn) };
    Ok(())
}

/// The X25519 public key of `private`.
pub fn x25519_public(private: &[u8; 32], public: &mut [u8; 32]) {
    // SAFETY: both are 32 bytes.
    unsafe { ffi::wfas_tp_x25519_public(public.as_mut_ptr(), private.as_ptr()) };
}

/// X25519. An all-zero output is `Error::Auth`, and `out` is then zero.
pub fn x25519(private: &[u8; 32], public: &[u8; 32], out: &mut [u8; 32]) -> Result<(), Error> {
    // SAFETY: the three buffers are 32 bytes.
    let r = unsafe { ffi::wfas_tp_x25519(out.as_mut_ptr(), private.as_ptr(), public.as_ptr()) };
    if r == 1 {
        Ok(())
    } else {
        out.zeroize();
        Err(Error::Auth)
    }
}

/// ChaCha20-Poly1305 encryption (RFC 8439): `ct` must be as long as `pt`.
pub fn aead_seal(
    key: &[u8; 32],
    nonce: &[u8; 12],
    ad: &[u8],
    pt: &[u8],
    ct: &mut [u8],
    tag: &mut [u8; 16],
) -> Result<(), Error> {
    if ct.len() != pt.len() {
        return Err(Error::Length);
    }
    let n = len32(pt.len())?;
    let an = len32(ad.len())?;
    // SAFETY: ct and pt are n bytes and do not overlap (one is borrowed
    // mutably); tag 16, key 32, nonce 12; ad is readable for an bytes.
    unsafe {
        ffi::wfas_tp_aead_seal(
            ct.as_mut_ptr(),
            tag.as_mut_ptr(),
            pt.as_ptr(),
            n,
            ad.as_ptr(),
            an,
            key.as_ptr(),
            nonce.as_ptr(),
        );
    }
    Ok(())
}

/// ChaCha20-Poly1305 decryption: `pt` must be as long as `ct`. A wrong tag
/// is `Error::Auth`, and `pt` is then zero.
pub fn aead_open(
    key: &[u8; 32],
    nonce: &[u8; 12],
    ad: &[u8],
    ct: &[u8],
    tag: &[u8; 16],
    pt: &mut [u8],
) -> Result<(), Error> {
    if ct.len() != pt.len() {
        return Err(Error::Length);
    }
    let n = len32(ct.len())?;
    let an = len32(ad.len())?;
    // SAFETY: pt and ct are n bytes and do not overlap; tag 16, key 32,
    // nonce 12; ad is readable for an bytes.
    let r = unsafe {
        ffi::wfas_tp_aead_open(
            pt.as_mut_ptr(),
            ct.as_ptr(),
            n,
            ad.as_ptr(),
            an,
            key.as_ptr(),
            nonce.as_ptr(),
            tag.as_ptr(),
        )
    };
    if r == 1 {
        Ok(())
    } else {
        pt.zeroize();
        Err(Error::Auth)
    }
}

/// ML-KEM-768 key generation (FIPS 203) from 64 random bytes (d || z).
pub fn mlkem768_keygen(rnd: &[u8; 64], pk: &mut [u8; MLKEM_PK], sk: &mut [u8; MLKEM_SK]) {
    // SAFETY: the buffers have the sizes of wfas_tp.h.
    unsafe { ffi::wfas_tp_mlkem768_keygen(pk.as_mut_ptr(), sk.as_mut_ptr(), rnd.as_ptr()) };
}

/// The input check of FIPS 203 on an encapsulation key.
#[must_use]
pub fn mlkem768_check_pk(pk: &[u8; MLKEM_PK]) -> bool {
    // SAFETY: pk has the size of wfas_tp.h.
    unsafe { ffi::wfas_tp_mlkem768_check_pk(pk.as_ptr()) == 1 }
}

/// ML-KEM-768 encapsulation with 32 random bytes (m). The key must have
/// passed `mlkem768_check_pk`.
pub fn mlkem768_encaps(
    pk: &[u8; MLKEM_PK],
    rnd: &[u8; 32],
    ct: &mut [u8; MLKEM_CT],
    ss: &mut [u8; 32],
) {
    // SAFETY: the buffers have the sizes of wfas_tp.h.
    unsafe {
        ffi::wfas_tp_mlkem768_encaps(ct.as_mut_ptr(), ss.as_mut_ptr(), pk.as_ptr(), rnd.as_ptr());
    };
}

/// ML-KEM-768 decapsulation, with the implicit rejection of FIPS 203.
pub fn mlkem768_decaps(ct: &[u8; MLKEM_CT], sk: &[u8; MLKEM_SK], ss: &mut [u8; 32]) {
    // SAFETY: the buffers have the sizes of wfas_tp.h.
    unsafe { ffi::wfas_tp_mlkem768_decaps(ss.as_mut_ptr(), ct.as_ptr(), sk.as_ptr()) };
}
