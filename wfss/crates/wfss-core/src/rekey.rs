// The rekey of section 22 of the specification, byte by byte as
// steps K1 to K12 of section 9.3: Noise NNhfs+psk0 with the key `wfss1
// rekey` of the session as psk and the prologue `57 46 53 53 01`, `rekey`,
// the number of the rekey (u32, from 1). The message of R is e (32), e1
// (1200) and its payload (32), 1264 bytes; that of T is f (32), ekem1 (1104)
// and its payload (32), 1168 bytes. Each payload is the new media index of
// its sender (u32, never 0) and 12 zero bytes. From the final chaining key c3
// come the five keys of a rekey (section 10): `wfss1 ctl r2t`, `wfss1 ctl
// t2r`, `wfss1 med r2t`, `wfss1 med t2r` and `wfss1 rekey`; the fingerprint,
// K_code and the psk chain do not change. Every ephemeral secret (X25519 and
// ML-KEM private keys, the DH output, the shared secret, the symmetric
// state) is a Secret or erased before return, also on failure. No static key
// takes part: no call to the library of WFAS v3.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The rekey of the control channel.

use alloc::boxed::Box;

use wfas3_sys::consts::{MLKEM_CT, MLKEM_PK, MLKEM_SK};
use wfas3_sys::tp;
use zeroize::Zeroizing;

use crate::Error;
use crate::consts::{
    INFO_CTL_R2T, INFO_CTL_T2R, INFO_MED_R2T, INFO_MED_T2R, INFO_REKEY, NAME_NN, REKEY_R_LEN,
    REKEY_T_LEN,
};
use crate::crypto::{hkdf0, x25519};
use crate::noise::SymmetricState;
use crate::rng::Rng;
use crate::secret::Secret;

/// The prologue of rekey `number` (section 9.1), 14 bytes.
#[must_use]
pub fn prologue(number: u32) -> [u8; 14] {
    let mut p = [0u8; 14];
    let (head, n) = p.split_at_mut(10);
    head.copy_from_slice(b"WFSS\x01rekey");
    n.copy_from_slice(&number.to_be_bytes());
    p
}

/// Bytes of a payload in clear: the media index and 12 zero bytes.
const PAYLOAD: usize = 16;
/// A payload with its tag.
const PAYLOAD_CT: usize = 32;
/// e1: the encapsulation key with its tag.
const E1_CT: usize = MLKEM_PK + 16;
/// ekem1: the ciphertext of ML-KEM with its tag.
const EKEM1_CT: usize = MLKEM_CT + 16;

/// The five keys of a rekey (section 10).
pub struct RekeyKeys {
    ctl_r2t: Secret<32>,
    ctl_t2r: Secret<32>,
    med_r2t: Secret<32>,
    med_t2r: Secret<32>,
    rekey: Secret<32>,
}

fn key(ck: &[u8; 32], info: &[u8]) -> Result<Secret<32>, Error> {
    let mut k = Secret::<32>::zero();
    hkdf0(ck, info, k.expose_mut())?;
    Ok(k)
}

impl RekeyKeys {
    fn derive(ck: &[u8; 32]) -> Result<Self, Error> {
        Ok(Self {
            ctl_r2t: key(ck, INFO_CTL_R2T)?,
            ctl_t2r: key(ck, INFO_CTL_T2R)?,
            med_r2t: key(ck, INFO_MED_R2T)?,
            med_t2r: key(ck, INFO_MED_T2R)?,
            rekey: key(ck, INFO_REKEY)?,
        })
    }

    /// Records R -> T.
    #[must_use]
    pub fn ctl_r2t(&self) -> &[u8; 32] {
        self.ctl_r2t.expose()
    }

    /// Records T -> R.
    #[must_use]
    pub fn ctl_t2r(&self) -> &[u8; 32] {
        self.ctl_t2r.expose()
    }

    /// Unicast datagrams R -> T.
    #[must_use]
    pub fn med_r2t(&self) -> &[u8; 32] {
        self.med_r2t.expose()
    }

    /// Unicast datagrams T -> R.
    #[must_use]
    pub fn med_t2r(&self) -> &[u8; 32] {
        self.med_t2r.expose()
    }

    /// psk of the next rekey.
    #[must_use]
    pub fn rekey(&self) -> &[u8; 32] {
        self.rekey.expose()
    }
}

/// K1 to K4: the state both sides start from.
fn start(number: u32, psk: &[u8; 32]) -> Result<SymmetricState, Error> {
    let mut ss = SymmetricState::initialize(NAME_NN)?;
    ss.mix_hash(&[&prologue(number)])?;
    ss.set_ck_to_h();
    ss.mix_key_and_hash(psk)?;
    Ok(ss)
}

/// An ephemeral X25519 key pair from 32 random bytes.
fn ephemeral<R: Rng + ?Sized>(rng: &mut R) -> Result<(Secret<32>, [u8; 32]), Error> {
    let mut sk = Secret::<32>::zero();
    rng.fill(sk.expose_mut())?;
    let mut pk = [0u8; 32];
    tp::x25519_public(sk.expose(), &mut pk);
    Ok((sk, pk))
}

fn payload(index: u32) -> Result<[u8; PAYLOAD], Error> {
    if index == 0 {
        return Err(Error::State);
    }
    let mut p = [0u8; PAYLOAD];
    let (head, _) = p.split_first_chunk_mut::<4>().ok_or(Error::State)?;
    *head = index.to_be_bytes();
    Ok(p)
}

/// The media index of a payload in clear: never 0, then 12 zero bytes.
fn index_of(p: &[u8; PAYLOAD]) -> Result<u32, Error> {
    let (head, rest) = p.split_first_chunk::<4>().ok_or(Error::State)?;
    let index = u32::from_be_bytes(*head);
    if index == 0 || rest.iter().any(|&b| b != 0) {
        return Err(Error::Format(wfss_wire::WireError::Range));
    }
    Ok(index)
}

/// Three parts of a message.
type Parts<'a> = (&'a [u8], &'a [u8], &'a [u8]);

/// The parts of a message: `N` bytes split at `first` and `first + second`.
fn split3<const N: usize>(msg: &[u8; N], first: usize, second: usize) -> Result<Parts<'_>, Error> {
    let (head, rest) = msg.split_at_checked(first).ok_or(Error::State)?;
    let (middle, tail) = rest.split_at_checked(second).ok_or(Error::State)?;
    Ok((head, middle, tail))
}

/// What R keeps between its message and that of T.
pub struct RekeyInitiator {
    ss: SymmetricState,
    e_sk: Secret<32>,
    dk: Secret<MLKEM_SK>,
}

impl RekeyInitiator {
    /// R: K1 to K7 for rekey `number` with the psk of the session and its
    /// new media index. Returns the 1264 bytes of its message.
    pub fn start<R: Rng + ?Sized>(
        number: u32,
        psk: &[u8; 32],
        index: u32,
        rng: &mut R,
    ) -> Result<(Box<[u8; REKEY_R_LEN]>, Self), Error> {
        let pt = payload(index)?;
        let mut ss = start(number, psk)?;
        // K5: e.
        let (e_sk, e_pub) = ephemeral(rng)?;
        ss.mix_hash(&[&e_pub])?;
        ss.mix_key(&e_pub)?;
        // K6: e1, the encapsulation key, encrypted (n = 0).
        let mut seed = Secret::<64>::zero();
        rng.fill(seed.expose_mut())?;
        let mut ek = Zeroizing::new([0u8; MLKEM_PK]);
        let mut dk = Secret::<MLKEM_SK>::zero();
        tp::mlkem768_keygen(seed.expose(), &mut ek, dk.expose_mut());
        drop(seed);
        let mut msg = Box::new([0u8; REKEY_R_LEN]);
        {
            let (e, rest) = msg.split_at_mut(32);
            let (e1, pl) = rest.split_at_mut(E1_CT);
            e.copy_from_slice(&e_pub);
            ss.encrypt_and_hash(ek.as_slice(), e1)?;
            // K7: the payload (n = 1).
            ss.encrypt_and_hash(&pt, pl)?;
        }
        Ok((msg, Self { ss, e_sk, dk }))
    }

    /// R reads the message of T: K8 to K12. Returns the new media index of T
    /// and the five keys. Consumes the state: one answer per rekey.
    pub fn finish(self, msg: &[u8; REKEY_T_LEN]) -> Result<(u32, RekeyKeys), Error> {
        let mut me = self;
        let (f, ekem1, pl) = split3(msg, 32, EKEM1_CT)?;
        let f: &[u8; 32] = f.try_into().map_err(|_| Error::State)?;
        // K8: f.
        me.ss.mix_hash(&[f])?;
        me.ss.mix_key(f)?;
        // K9: ee = X25519(e, f).
        let mut ee = Secret::<32>::zero();
        x25519(me.e_sk.expose(), f, ee.expose_mut())?;
        me.ss.mix_key(ee.expose())?;
        drop(ee);
        // K10: ekem1, then decapsulation (implicit rejection of FIPS 203).
        let mut ct = [0u8; MLKEM_CT];
        me.ss.decrypt_and_hash(ekem1, &mut ct)?;
        let mut kss = Secret::<32>::zero();
        tp::mlkem768_decaps(&ct, me.dk.expose(), kss.expose_mut());
        // K11.
        me.ss.mix_key(kss.expose())?;
        drop(kss);
        // K12: the payload of T.
        let mut pt = Zeroizing::new([0u8; PAYLOAD]);
        if pl.len() != PAYLOAD_CT {
            return Err(Error::State);
        }
        me.ss.decrypt_and_hash(pl, pt.as_mut_slice())?;
        let index = index_of(&pt)?;
        let keys = RekeyKeys::derive(me.ss.chaining_key())?;
        Ok((index, keys))
    }
}

/// T: reads the message of R (K1 to K7, with the input check of the
/// encapsulation key) and writes its own (K8 to K12) with its new media
/// index. Returns the new media index of R, the 1168 bytes of the message of
/// T and the five keys.
pub fn respond<R: Rng + ?Sized>(
    number: u32,
    psk: &[u8; 32],
    msg: &[u8; REKEY_R_LEN],
    index: u32,
    rng: &mut R,
) -> Result<(u32, Box<[u8; REKEY_T_LEN]>, RekeyKeys), Error> {
    let own = payload(index)?;
    let (e, e1, pl) = split3(msg, 32, E1_CT)?;
    let e: &[u8; 32] = e.try_into().map_err(|_| Error::State)?;
    let mut ss = start(number, psk)?;
    // K5: e.
    ss.mix_hash(&[e])?;
    ss.mix_key(e)?;
    // K6: e1, then the input check of FIPS 203.
    let mut ek = Zeroizing::new([0u8; MLKEM_PK]);
    ss.decrypt_and_hash(e1, ek.as_mut_slice())?;
    if !tp::mlkem768_check_pk(&ek) {
        return Err(Error::KemKey);
    }
    // K7: the payload of R.
    let mut pt = Zeroizing::new([0u8; PAYLOAD]);
    if pl.len() != PAYLOAD_CT {
        return Err(Error::State);
    }
    ss.decrypt_and_hash(pl, pt.as_mut_slice())?;
    let peer = index_of(&pt)?;
    // K8: f.
    let (f_sk, f_pub) = ephemeral(rng)?;
    ss.mix_hash(&[&f_pub])?;
    ss.mix_key(&f_pub)?;
    // K9: ee = X25519(f, e).
    let mut ee = Secret::<32>::zero();
    x25519(f_sk.expose(), e, ee.expose_mut())?;
    ss.mix_key(ee.expose())?;
    drop(ee);
    drop(f_sk);
    // K10: encapsulation and ekem1 (n = 0).
    let mut rnd = Secret::<32>::zero();
    rng.fill(rnd.expose_mut())?;
    let mut ct = [0u8; MLKEM_CT];
    let mut kss = Secret::<32>::zero();
    tp::mlkem768_encaps(&ek, rnd.expose(), &mut ct, kss.expose_mut());
    drop(rnd);
    let mut out = Box::new([0u8; REKEY_T_LEN]);
    {
        let (f, rest) = out.split_at_mut(32);
        let (ekem1, opl) = rest.split_at_mut(EKEM1_CT);
        f.copy_from_slice(&f_pub);
        ss.encrypt_and_hash(&ct, ekem1)?;
        // K11.
        ss.mix_key(kss.expose())?;
        drop(kss);
        // K12: the payload of T (n = 0).
        ss.encrypt_and_hash(&own, opl)?;
    }
    let keys = RekeyKeys::derive(ss.chaining_key())?;
    Ok((peer, out, keys))
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "test code")]
mod tests {
    use super::prologue;

    #[test]
    fn the_prologue_has_14_bytes() {
        assert_eq!(
            prologue(1),
            [
                0x57, 0x46, 0x53, 0x53, 0x01, b'r', b'e', b'k', b'e', b'y', 0, 0, 0, 1
            ]
        );
        assert_eq!(prologue(0x0102_0304)[10..], [1, 2, 3, 4]);
    }
}
