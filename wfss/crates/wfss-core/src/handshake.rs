// The handshake of section 9.3 of the specification, byte by byte:
// S1-S4 on both sides, I1-I7 written by R and read by T, P1-P7 written by T
// and read by R, then the session keys of section 10 from the final
// chaining key. Static-key DHs go through the library (section 5.2): on T,
// es and ss in one call; on R, ss and se in one call each. The ephemeral DHs
// and ML-KEM are computed here with the primitives of wfas3-sys. Every
// ephemeral secret (X25519 private keys, the ML-KEM decapsulation key, the DH
// outputs, the shared secret, the symmetric state) is a Secret or erased
// before return, also on failure.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The Noise handshake of R and of T.

use wfas3_sys::Device;
use wfas3_sys::consts::{MLKEM_CT, MLKEM_PK, MLKEM_SK};
use wfas3_sys::tp;
use wfss_wire::hs::{
    E1_CT_LEN, EKEM1_CT_LEN, INIT_LEN, Init, InitPayload, MARKER, PAYLOAD_CT_LEN, PAYLOAD_LEN,
    PROLOGUE_LEN, Resp, RespPayload, T_INIT, T_RESP, resp_t_max,
};
use zeroize::Zeroizing;

use crate::Error;
use crate::consts::{NAME_KK, T_MAX_LIMIT};
use crate::crypto::{check_dh, x25519};
use crate::ct::ct_eq;
use crate::keys::{Mac1Key, PairKeys, SessionKeys, Statics};
use crate::messages::{resp_mac, seal_init};
use crate::noise::SymmetricState;
use crate::rng::Rng;
use crate::secret::Secret;

/// S1 to S4: the state both sides start from.
fn start(prologue: &[u8; PROLOGUE_LEN], st: &Statics) -> Result<SymmetricState, Error> {
    let mut ss = SymmetricState::initialize(NAME_KK)?;
    ss.mix_hash(&[prologue])?;
    ss.mix_hash(&[&st.s_i])?;
    ss.mix_hash(&[&st.s_r])?;
    ss.set_ck_to_h();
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

/// What R keeps between its Init and the answer of T.
pub struct Initiator {
    ss: SymmetricState,
    e_sk: Secret<32>,
    dk: Secret<MLKEM_SK>,
    prologue: [u8; PROLOGUE_LEN],
    init: [u8; INIT_LEN],
    statics: Statics,
}

/// The inputs of R for one Init.
pub struct InitInput<'a> {
    /// The pair slot in the library.
    pub pair: u32,
    /// The statics of the chain (R is `s_i`).
    pub statics: Statics,
    /// The 69 bytes of the prologue of this connection (section 8.5).
    pub prologue: &'a [u8; PROLOGUE_LEN],
    /// The psk of rule 1.
    pub psk: &'a [u8; 32],
    /// The payload in clear (section 8.6).
    pub payload: &'a InitPayload,
    /// The pair keys.
    pub keys: &'a PairKeys,
    /// The mac1 key towards T.
    pub mac1: &'a Mac1Key,
}

/// What R gets from a Resp that passed every check of the core.
pub struct Completed {
    /// The payload in clear, parsed (section 8.7).
    pub payload: RespPayload,
    /// The session keys (section 10).
    pub keys: SessionKeys,
}

impl Initiator {
    /// R: I1 to I7, then `h_noise`, the tag and mac1. Returns the Init to send
    /// and the state to read the answer with.
    pub fn start<R: Rng + ?Sized>(
        dev: &Device,
        input: &InitInput<'_>,
        rng: &mut R,
    ) -> Result<(Init, Self), Error> {
        let mut ss = start(input.prologue, &input.statics)?;
        let mut request = [0u8; 16];
        rng.fill(&mut request)?;
        // I1: the clear bytes, header and request.
        ss.mix_hash(&[&[MARKER, T_INIT, 0, 0], &request])?;
        // I2: psk.
        ss.mix_key_and_hash(input.psk)?;
        // I3: e.
        let (eph_secret, eph_public) = ephemeral(rng)?;
        ss.mix_hash(&[&eph_public])?;
        ss.mix_key(&eph_public)?;
        // I4: e1, the ML-KEM encapsulation key, encrypted.
        let mut seed = Secret::<64>::zero();
        rng.fill(seed.expose_mut())?;
        let mut ek = Zeroizing::new([0u8; MLKEM_PK]);
        let mut dk = Secret::<MLKEM_SK>::zero();
        tp::mlkem768_keygen(seed.expose(), &mut ek, dk.expose_mut());
        drop(seed);
        let mut e1 = [0u8; E1_CT_LEN];
        ss.encrypt_and_hash(ek.as_slice(), &mut e1)?;
        // I5: es = X25519(e of R, s_r).
        let mut es = Secret::<32>::zero();
        x25519(eph_secret.expose(), &input.statics.s_r, es.expose_mut())?;
        ss.mix_key(es.expose())?;
        drop(es);
        // I6: ss = X25519(s of R, s_r), in the library.
        let mut sdh = Secret::<32>::zero();
        dev.ext_dh(input.pair, &input.statics.s_r, sdh.expose_mut(), None)?;
        check_dh(sdh.expose_mut())?;
        ss.mix_key(sdh.expose())?;
        drop(sdh);
        // I7: the payload.
        let pt = input.payload.to_bytes();
        let mut payload = [0u8; PAYLOAD_CT_LEN];
        ss.encrypt_and_hash(pt.as_slice(), &mut payload)?;
        let mut init = Init {
            request,
            tag: [0; 16],
            e: eph_public,
            e1,
            payload,
            mac1: [0; 16],
        };
        seal_init(
            input.keys,
            input.mac1,
            &input.statics,
            input.prologue,
            &mut init,
        )?;
        let me = Self {
            ss,
            e_sk: eph_secret,
            dk,
            prologue: *input.prologue,
            init: init.to_bytes(),
            statics: input.statics,
        };
        Ok((init, me))
    }

    /// The 1364 bytes of the Init sent, which the MACs of T cover.
    #[must_use]
    pub fn init_bytes(&self) -> &[u8; INIT_LEN] {
        &self.init
    }

    /// The prologue of this connection.
    #[must_use]
    pub fn prologue(&self) -> &[u8; PROLOGUE_LEN] {
        &self.prologue
    }

    /// R reads a Resp: the MAC of T first (one HMAC for a forged Resp), then
    /// P1 to P7, the payload parsed, and the session keys. Consumes the
    /// state: one Resp per Init. An authentic payload with a maximum of T
    /// above 2^62 is [`Error::Exhausted`]. The checks of the payload
    /// against the Init (flows asked, codec, D and A, section 17.2) are in
    /// [`crate::messages::resp_fits`].
    pub fn finish(
        self,
        dev: &Device,
        pair: u32,
        keys: &PairKeys,
        resp: &Resp,
    ) -> Result<Completed, Error> {
        let mut me = self;
        let want = resp_mac(keys, &me.statics, &me.prologue, &me.init, resp)?;
        if !ct_eq(&want, &resp.mac) {
            return Err(Error::Auth);
        }
        // P1: the header.
        me.ss.mix_hash(&[&[MARKER, T_RESP, 0, 0]])?;
        // P2: e of T.
        me.ss.mix_hash(&[&resp.e])?;
        me.ss.mix_key(&resp.e)?;
        // P3: ee.
        let mut ee = Secret::<32>::zero();
        x25519(me.e_sk.expose(), &resp.e, ee.expose_mut())?;
        me.ss.mix_key(ee.expose())?;
        drop(ee);
        // P4: ekem1, then decapsulation (implicit rejection of FIPS 203).
        let mut ct = [0u8; MLKEM_CT];
        me.ss.decrypt_and_hash(&resp.ekem1, &mut ct)?;
        let mut kss = Secret::<32>::zero();
        tp::mlkem768_decaps(&ct, me.dk.expose(), kss.expose_mut());
        // P5.
        me.ss.mix_key(kss.expose())?;
        drop(kss);
        // P6: se = X25519(s of R, e of T), in the library.
        let mut se = Secret::<32>::zero();
        dev.ext_dh(pair, &resp.e, se.expose_mut(), None)?;
        check_dh(se.expose_mut())?;
        me.ss.mix_key(se.expose())?;
        drop(se);
        // P7: the payload; a maximum of T above 2^62 is section 13.1.
        let mut pt = Zeroizing::new([0u8; PAYLOAD_LEN]);
        me.ss.decrypt_and_hash(&resp.payload, pt.as_mut_slice())?;
        if resp_t_max(&pt) > T_MAX_LIMIT {
            return Err(Error::Exhausted);
        }
        let payload = RespPayload::parse(&pt)?;
        let keys = SessionKeys::derive(me.ss.chaining_key())?;
        Ok(Completed { payload, keys })
    }
}

/// Which psk of the chain record matched (step 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PskUsed {
    /// cur.
    Cur,
    /// cand.
    Cand,
}

/// What T has after reading an Init whose psk matched and whose payload
/// parsed (steps 5 to 7, before the announcement of R and the decision).
pub struct Responder {
    ss: SymmetricState,
    ek: Zeroizing<[u8; MLKEM_PK]>,
    e_r: [u8; 32],
    s_i: [u8; 32],
    /// Which psk matched.
    pub psk: PskUsed,
    /// The payload of the Init, parsed.
    pub payload: InitPayload,
}

/// What T gets from an Init: a psk matched, or neither did (a Refuse,
/// step 5).
#[allow(
    clippy::large_enum_variant,
    reason = "returned once per handshake, never stored"
)]
pub enum InitRead {
    /// A psk matched; steps 6 and 7 passed.
    Matched(Responder),
    /// Neither cur nor cand matched.
    NoPsk,
}

/// The state after I4 and the encapsulation key it decrypted.
type AfterE1 = (SymmetricState, Zeroizing<[u8; MLKEM_PK]>);

/// I2 to I4 with one psk: the encapsulation key, or `None` if the AEAD tag
/// of e1 fails.
fn try_psk(base: &SymmetricState, psk: &[u8; 32], init: &Init) -> Result<Option<AfterE1>, Error> {
    let mut ss = base.duplicate();
    ss.mix_key_and_hash(psk)?;
    ss.mix_hash(&[&init.e])?;
    ss.mix_key(&init.e)?;
    let mut ek = Zeroizing::new([0u8; MLKEM_PK]);
    match ss.decrypt_and_hash(&init.e1, ek.as_mut_slice()) {
        Ok(()) => Ok(Some((ss, ek))),
        Err(Error::Auth) => Ok(None),
        Err(e) => Err(e),
    }
}

impl Responder {
    /// T, steps 5 to 7 on an Init that passed mac1 and the tag (step 3):
    /// I1, then I2 to I4 with cur and, if e1 fails, with cand (if not zero);
    /// the input check of the encapsulation key; es and ss in one call to
    /// the library; I7 and the payload parsed. A failure after the psk
    /// matched is an error: T closes silently.
    pub fn read(
        dev: &Device,
        pair: u32,
        statics: &Statics,
        prologue: &[u8; PROLOGUE_LEN],
        init: &Init,
        cur: &[u8; 32],
        cand: Option<&[u8; 32]>,
    ) -> Result<InitRead, Error> {
        let mut base = start(prologue, statics)?;
        base.mix_hash(&[&[MARKER, T_INIT, 0, 0], &init.request])?;
        let (mut ss, ek, psk) = match try_psk(&base, cur, init)? {
            Some((ss, ek)) => (ss, ek, PskUsed::Cur),
            None => match cand {
                Some(c) => match try_psk(&base, c, init)? {
                    Some((ss, ek)) => (ss, ek, PskUsed::Cand),
                    None => return Ok(InitRead::NoPsk),
                },
                None => return Ok(InitRead::NoPsk),
            },
        };
        drop(base);
        // Step 6: the input check of FIPS 203, then es and ss together.
        if !tp::mlkem768_check_pk(&ek) {
            return Err(Error::KemKey);
        }
        let mut es = Secret::<32>::zero();
        let mut sdh = Secret::<32>::zero();
        dev.ext_dh(
            pair,
            &init.e,
            es.expose_mut(),
            Some((&statics.s_i, sdh.expose_mut())),
        )?;
        check_dh(es.expose_mut())?;
        check_dh(sdh.expose_mut())?;
        ss.mix_key(es.expose())?;
        ss.mix_key(sdh.expose())?;
        drop(es);
        drop(sdh);
        // I7 and step 7: the payload.
        let mut pt = Zeroizing::new([0u8; PAYLOAD_LEN]);
        ss.decrypt_and_hash(&init.payload, pt.as_mut_slice())?;
        let payload = InitPayload::parse(&pt)?;
        Ok(InitRead::Matched(Self {
            ss,
            ek,
            e_r: init.e,
            s_i: statics.s_i,
            psk,
            payload,
        }))
    }

    /// T writes its Resp: P1 to P7, the session keys, then the MAC of T.
    /// Consumes the state.
    #[allow(
        clippy::too_many_arguments,
        reason = "the inputs of one step of the specification"
    )]
    pub fn respond<R: Rng + ?Sized>(
        self,
        keys: &PairKeys,
        statics: &Statics,
        prologue: &[u8; PROLOGUE_LEN],
        init: &[u8; INIT_LEN],
        payload: &RespPayload,
        rng: &mut R,
    ) -> Result<(Resp, SessionKeys), Error> {
        let mut me = self;
        // P1.
        me.ss.mix_hash(&[&[MARKER, T_RESP, 0, 0]])?;
        // P2: e of T.
        let (eph_secret, eph_public) = ephemeral(rng)?;
        me.ss.mix_hash(&[&eph_public])?;
        me.ss.mix_key(&eph_public)?;
        // P3: ee.
        let mut ee = Secret::<32>::zero();
        x25519(eph_secret.expose(), &me.e_r, ee.expose_mut())?;
        me.ss.mix_key(ee.expose())?;
        drop(ee);
        // P4: encapsulation and ekem1.
        let mut rnd = Secret::<32>::zero();
        rng.fill(rnd.expose_mut())?;
        let mut ct = [0u8; MLKEM_CT];
        let mut kss = Secret::<32>::zero();
        tp::mlkem768_encaps(&me.ek, rnd.expose(), &mut ct, kss.expose_mut());
        drop(rnd);
        let mut ekem1 = [0u8; EKEM1_CT_LEN];
        me.ss.encrypt_and_hash(&ct, &mut ekem1)?;
        // P5.
        me.ss.mix_key(kss.expose())?;
        drop(kss);
        // P6: se = X25519(e of T, s_i).
        let mut se = Secret::<32>::zero();
        x25519(eph_secret.expose(), &me.s_i, se.expose_mut())?;
        me.ss.mix_key(se.expose())?;
        drop(se);
        drop(eph_secret);
        // P7: the payload.
        let pt = payload.to_bytes();
        let mut ct_payload = [0u8; PAYLOAD_CT_LEN];
        me.ss.encrypt_and_hash(pt.as_slice(), &mut ct_payload)?;
        let session = SessionKeys::derive(me.ss.chaining_key())?;
        let mut resp = Resp {
            e: eph_public,
            ekem1,
            payload: ct_payload,
            mac: [0; 16],
        };
        resp.mac = resp_mac(keys, statics, prologue, init, &resp)?;
        Ok((resp, session))
    }
}
