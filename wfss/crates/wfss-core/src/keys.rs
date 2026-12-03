// Keys of a pair (section 4 of the specification) and keys of a
// session (section 10). K_fix, the entry keys and the static private key never
// leave the library of WFAS v3: the pair keys come from wfas3_ext_derive,
// the mac1 keys from wfas3_ext_mac1_in and wfas3_ext_mac1_out. The session
// keys come from the final chaining key with HKDF0. Every key is a Secret.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Pair keys, mac1 keys and session keys.

use wfas3_sys::{Device, ExtInfo};

use crate::Error;
use crate::consts::{
    INFO_CODE, INFO_CTL_R2T, INFO_CTL_T2R, INFO_LAST, INFO_MED_R2T, INFO_MED_T2R, INFO_PSK_NEXT,
    INFO_REKEY, LABEL_HCTR, LABEL_HINT, LABEL_MAC_R, LABEL_PSK, LABEL_TAG_HELLO, LABEL_TAG_INIT,
};
use crate::crypto::hkdf0;
use crate::ct::ct_is_zero;
use crate::secret::Secret;

/// The static public keys of a chain: `s_i` of the side that opens (R) and
/// `s_r` of the side that answers (T).
#[derive(Clone, Copy)]
pub struct Statics {
    /// Static public key of R.
    pub s_i: [u8; 32],
    /// Static public key of T.
    pub s_r: [u8; 32],
}

impl Statics {
    /// `s_i || s_r`, the context of psk0 and part of every MAC.
    #[must_use]
    pub fn concat(&self) -> [u8; 64] {
        let mut out = [0u8; 64];
        let (a, b) = out.split_at_mut(32);
        a.copy_from_slice(&self.s_i);
        b.copy_from_slice(&self.s_r);
        out
    }
}

/// What the library says of a pair: its static keys, guest, suspect.
pub struct PairInfo {
    /// Own static public key.
    pub own: [u8; 32],
    /// Static public key of the peer.
    pub peer: [u8; 32],
    /// The pair is a guest.
    pub guest: bool,
    /// The pair is suspect: no handshake step may use its keys.
    pub suspect: bool,
}

impl PairInfo {
    /// `wfas3_ext_pair_info`.
    pub fn read(dev: &Device, pair: u32) -> Result<Self, Error> {
        let mut info = ExtInfo {
            s_pub: [0; 32],
            peer_pub: [0; 32],
            guest: 0,
            suspect: 0,
            perms: 0,
        };
        dev.ext_pair_info(pair, &mut info)?;
        Ok(Self {
            own: info.s_pub,
            peer: info.peer_pub,
            guest: info.guest != 0,
            suspect: info.suspect != 0,
        })
    }

    /// The statics of the chain that this device opens (this device is R).
    #[must_use]
    pub fn opens(&self) -> Statics {
        Statics {
            s_i: self.own,
            s_r: self.peer,
        }
    }

    /// The statics of the chain that the peer opens (this device is T).
    #[must_use]
    pub fn answers(&self) -> Statics {
        Statics {
            s_i: self.peer,
            s_r: self.own,
        }
    }
}

/// The five keys of a pair from `K_fix` (section 4.1), the same in both
/// directions.
pub struct PairKeys {
    pub(crate) tag_hello: Secret<32>,
    pub(crate) tag_init: Secret<32>,
    pub(crate) hint: Secret<32>,
    pub(crate) hctr: Secret<32>,
    pub(crate) mac_r: Secret<32>,
}

fn derive(dev: &Device, pair: u32, label: &[u8], ctx: &[u8]) -> Result<Secret<32>, Error> {
    let mut k = Secret::<32>::zero();
    dev.ext_derive(pair, label, ctx, k.expose_mut())?;
    if ct_is_zero(k.expose()) {
        return Err(Error::Zero);
    }
    Ok(k)
}

impl PairKeys {
    /// Ask the library for the five keys. It refuses a suspect pair, and so
    /// does this call, after reading the flag (section 4.3).
    pub fn derive(dev: &Device, pair: u32) -> Result<Self, Error> {
        if PairInfo::read(dev, pair)?.suspect {
            return Err(Error::State);
        }
        Ok(Self {
            tag_hello: derive(dev, pair, LABEL_TAG_HELLO, b"")?,
            tag_init: derive(dev, pair, LABEL_TAG_INIT, b"")?,
            hint: derive(dev, pair, LABEL_HINT, b"")?,
            hctr: derive(dev, pair, LABEL_HCTR, b"")?,
            mac_r: derive(dev, pair, LABEL_MAC_R, b"")?,
        })
    }
}

/// psk0 of the chain with these statics (section 4.1): `wfss1 psk` with the
/// context `s_i || s_r`.
pub fn psk0(dev: &Device, pair: u32, statics: &Statics) -> Result<Secret<32>, Error> {
    derive(dev, pair, LABEL_PSK, &statics.concat())
}

/// A mac1 key (section 4.2).
pub struct Mac1Key(pub(crate) Secret<32>);

impl Mac1Key {
    /// The key for what this device sends to the peer of `pair`.
    pub fn out(dev: &Device, pair: u32) -> Result<Self, Error> {
        let mut k = Secret::<32>::zero();
        dev.ext_mac1_out(pair, k.expose_mut())?;
        Ok(Self(k))
    }

    /// The key of `index` for what this device receives, and the bit mask of
    /// the pairs that hold it (index 0: the current entry key, every pair).
    /// `None` past the last index.
    pub fn incoming(dev: &Device, index: u32) -> Result<Option<(Self, u64)>, Error> {
        let mut k = Secret::<32>::zero();
        let mut pairs = 0u64;
        match dev.ext_mac1_in(index, k.expose_mut(), &mut pairs) {
            Ok(()) => Ok(Some((Self(k), pairs))),
            Err(wfas3_sys::Error::Arg) if index > 0 => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
}

/// The keys of a completed handshake (section 10).
pub struct SessionKeys {
    ctl_r2t: Secret<32>,
    ctl_t2r: Secret<32>,
    med_r2t: Secret<32>,
    med_t2r: Secret<32>,
    rekey: Secret<32>,
    psk_next: Secret<32>,
    fingerprint: Secret<16>,
    code: Secret<32>,
}

fn key<const N: usize>(ck: &[u8; 32], info: &[u8]) -> Result<Secret<N>, Error> {
    let mut k = Secret::<N>::zero();
    hkdf0(ck, info, k.expose_mut())?;
    Ok(k)
}

impl SessionKeys {
    /// Derive the eight keys from the final chaining key. A psk next or a
    /// fingerprint that is all zero fails the handshake (section 1).
    pub fn derive(ck: &[u8; 32]) -> Result<Self, Error> {
        let keys = Self {
            ctl_r2t: key(ck, INFO_CTL_R2T)?,
            ctl_t2r: key(ck, INFO_CTL_T2R)?,
            med_r2t: key(ck, INFO_MED_R2T)?,
            med_t2r: key(ck, INFO_MED_T2R)?,
            rekey: key(ck, INFO_REKEY)?,
            psk_next: key(ck, INFO_PSK_NEXT)?,
            fingerprint: key(ck, INFO_LAST)?,
            code: key(ck, INFO_CODE)?,
        };
        if ct_is_zero(keys.psk_next.expose()) || ct_is_zero(keys.fingerprint.expose()) {
            return Err(Error::Zero);
        }
        Ok(keys)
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

    /// psk of the first rekey.
    #[must_use]
    pub fn rekey(&self) -> &[u8; 32] {
        self.rekey.expose()
    }

    /// cand of the chain after this session.
    #[must_use]
    pub fn psk_next(&self) -> &[u8; 32] {
        self.psk_next.expose()
    }

    /// Fingerprint of the session.
    #[must_use]
    pub fn fingerprint(&self) -> &[u8; 16] {
        self.fingerprint.expose()
    }

    /// `K_code`.
    #[must_use]
    pub fn code(&self) -> &[u8; 32] {
        self.code.expose()
    }
}
