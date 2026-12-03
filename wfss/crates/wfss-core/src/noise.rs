// The Noise symmetric state of section 9.3 of the specification:
// h (32 bytes), ck (32), k (32, or none) and n. InitializeSymmetric, MixHash,
// MixKey, MixKeyAndHash, EncryptAndHash and DecryptAndHash as Noise defines
// them, with the deviations of section 9.1: ck = h after the prologue and the
// static keys (4), big-endian nonces (6). Every call with a key in WFSS has
// one: EncryptAndHash or DecryptAndHash without a key is a programming error
// and fails closed. The whole state is erased when dropped.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The Noise symmetric state.

use zeroize::{Zeroize, Zeroizing};

use crate::Error;
use crate::crypto::{hkdf_noise, open, seal, sha256};
use crate::secret::Secret;

/// The symmetric state. It has neither `Clone` nor `Debug`; the one copy the
/// protocol needs (T saves the state before trying cur, section 9.3) is
/// [`SymmetricState::duplicate`].
pub struct SymmetricState {
    h: [u8; 32],
    ck: Secret<32>,
    k: Option<Secret<32>>,
    n: u64,
}

impl Drop for SymmetricState {
    fn drop(&mut self) {
        self.h.zeroize();
        self.n.zeroize();
    }
}

impl SymmetricState {
    /// `InitializeSymmetric(name)`: h = SHA-256(name) for a name longer than
    /// 32 bytes, otherwise the name padded with zeros; ck = h; no key.
    pub fn initialize(name: &[u8]) -> Result<Self, Error> {
        let mut h = [0u8; 32];
        if name.len() <= 32 {
            h.get_mut(..name.len())
                .ok_or(Error::State)?
                .copy_from_slice(name);
        } else {
            h = sha256(&[name])?;
        }
        Ok(Self {
            h,
            ck: Secret::new(h),
            k: None,
            n: 0,
        })
    }

    /// `MixHash(d)`: h = SHA-256(h || d), `d` given in parts.
    pub fn mix_hash(&mut self, parts: &[&[u8]]) -> Result<(), Error> {
        let mut all: [&[u8]; 8] = [&[]; 8];
        let (first, rest) = all.split_first_mut().ok_or(Error::State)?;
        *first = &self.h;
        if parts.len() > rest.len() {
            return Err(Error::State);
        }
        for (slot, p) in rest.iter_mut().zip(parts) {
            *slot = p;
        }
        let h = sha256(&all)?;
        self.h = h;
        Ok(())
    }

    /// Deviation 4 (OD-1): ck = h, after the prologue and the pre-messages.
    pub fn set_ck_to_h(&mut self) {
        *self.ck.expose_mut() = self.h;
    }

    /// `MixKey(ikm)`: (ck, k) = HKDF(ck, ikm, 64 bytes); n = 0.
    pub fn mix_key(&mut self, ikm: &[u8]) -> Result<(), Error> {
        let mut out = Zeroizing::new([0u8; 64]);
        hkdf_noise(self.ck.expose(), ikm, out.as_mut_slice())?;
        let (ck, k) = out.split_first_chunk::<32>().ok_or(Error::State)?;
        let k: &[u8; 32] = k.try_into().map_err(|_| Error::State)?;
        *self.ck.expose_mut() = *ck;
        self.k = Some(Secret::new(*k));
        self.n = 0;
        Ok(())
    }

    /// `MixKeyAndHash(ikm)`: (ck, t, k) = HKDF(ck, ikm, 96 bytes); MixHash(t);
    /// n = 0.
    pub fn mix_key_and_hash(&mut self, ikm: &[u8]) -> Result<(), Error> {
        let mut out = Zeroizing::new([0u8; 96]);
        hkdf_noise(self.ck.expose(), ikm, out.as_mut_slice())?;
        let (ck, rest) = out.split_first_chunk::<32>().ok_or(Error::State)?;
        let (t, k) = rest.split_first_chunk::<32>().ok_or(Error::State)?;
        let k: &[u8; 32] = k.try_into().map_err(|_| Error::State)?;
        *self.ck.expose_mut() = *ck;
        let t = Zeroizing::new(*t);
        self.mix_hash(&[t.as_slice()])?;
        self.k = Some(Secret::new(*k));
        self.n = 0;
        Ok(())
    }

    fn next_n(&mut self) -> Result<u64, Error> {
        let n = self.n;
        // 2^64 - 1 is reserved by Noise; WFSS never gets past 1.
        if n >= u64::MAX - 1 {
            return Err(Error::Exhausted);
        }
        self.n = n.checked_add(1).ok_or(Error::Exhausted)?;
        Ok(n)
    }

    /// `EncryptAndHash(pt)`: `out` (pt + 16 bytes) = Seal(k, n, h, pt);
    /// n + 1; MixHash(out).
    pub fn encrypt_and_hash(&mut self, pt: &[u8], out: &mut [u8]) -> Result<(), Error> {
        let key = self.k.as_ref().ok_or(Error::State)?.duplicate();
        let n = self.next_n()?;
        seal(key.expose(), n, &self.h, pt, out)?;
        self.mix_hash(&[out])
    }

    /// `DecryptAndHash(ct)`: `out` = Open(k, n, h, ct), or the handshake
    /// fails; n + 1; MixHash(ct).
    pub fn decrypt_and_hash(&mut self, ct: &[u8], out: &mut [u8]) -> Result<(), Error> {
        let key = self.k.as_ref().ok_or(Error::State)?.duplicate();
        let n = self.next_n()?;
        open(key.expose(), n, &self.h, ct, out)?;
        self.mix_hash(&[ct])
    }

    /// The chaining key, from which the final keys are derived (section 10).
    #[must_use]
    pub fn chaining_key(&self) -> &[u8; 32] {
        self.ck.expose()
    }

    /// The transcript hash.
    #[must_use]
    pub fn hash(&self) -> &[u8; 32] {
        &self.h
    }

    /// An explicit copy of the whole state.
    #[must_use]
    pub fn duplicate(&self) -> Self {
        Self {
            h: self.h,
            ck: self.ck.duplicate(),
            k: self.k.as_ref().map(Secret::duplicate),
            n: self.n,
        }
    }
}
