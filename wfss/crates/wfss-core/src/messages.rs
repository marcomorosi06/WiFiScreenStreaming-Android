// The MACs, tags, hints and masked counters of the handshake messages
// (section 8 of the specification), and the checks of T and of R on
// them. Every check compares in constant time. The messages themselves are
// the types of wfss-wire.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Entry MACs and tags of Hello, Init, Resp and Refuse.

use wfss_wire::hs::{
    Hello, Init, InitPayload, MARKER, PROLOGUE_LEN, Refuse, Resp, RespPayload, T_HELLO, T_INIT,
    T_RESP,
};
use zeroize::Zeroizing;

use crate::Error;
use crate::consts::COUNTER_LIMIT;
use crate::crypto::{hmac, mac16, sha256};
use crate::ct::ct_eq;
use crate::keys::{Mac1Key, PairKeys, Statics};

/// The hint of counter `n`: `MAC16(K_hint, s_i || s_r || u64(n))`.
pub fn hint(keys: &PairKeys, st: &Statics, n: u64) -> Result<[u8; 16], Error> {
    mac16(keys.hint.expose(), &[&st.s_i, &st.s_r, &n.to_be_bytes()])
}

/// The mask of the counter: the first 8 bytes of
/// `HMAC-SHA256(K_hctr, s_i || s_r || hint || random)`.
fn mask(keys: &PairKeys, st: &Statics, hint: &[u8; 16], random: [u8; 8]) -> Result<[u8; 8], Error> {
    let mut full = Zeroizing::new([0u8; 32]);
    hmac(
        keys.hctr.expose(),
        &[&st.s_i, &st.s_r, hint, &random],
        &mut full,
    )?;
    let (head, _) = full.split_first_chunk::<8>().ok_or(Error::State)?;
    Ok(*head)
}

fn xor8(a: [u8; 8], b: [u8; 8]) -> [u8; 8] {
    let mut out = [0u8; 8];
    for ((o, x), y) in out.iter_mut().zip(a).zip(b) {
        *o = x ^ y;
    }
    out
}

/// The first 36 bytes of a Hello, which its tag covers.
fn hello_head(h: &Hello) -> [u8; 36] {
    let mut out = [0u8; 36];
    let (hdr, rest) = out.split_at_mut(4);
    hdr.copy_from_slice(&[MARKER, T_HELLO, 0, 0]);
    let (hint, rest) = rest.split_at_mut(16);
    hint.copy_from_slice(&h.hint);
    let (ctr, rnd) = rest.split_at_mut(8);
    ctr.copy_from_slice(&h.masked_counter);
    rnd.copy_from_slice(&h.random);
    out
}

/// R: the Hello of counter `n` (section 8.3), with 8 random bytes.
pub fn build_hello(
    keys: &PairKeys,
    mac1: &Mac1Key,
    st: &Statics,
    n: u64,
    random: &[u8; 8],
) -> Result<Hello, Error> {
    if n == 0 || n >= COUNTER_LIMIT {
        return Err(Error::Exhausted);
    }
    let hint = hint(keys, st, n)?;
    let masked_counter = xor8(n.to_be_bytes(), mask(keys, st, &hint, *random)?);
    let mut h = Hello {
        hint,
        masked_counter,
        random: *random,
        tag: [0; 16],
        mac1: [0; 16],
    };
    let head = hello_head(&h);
    h.tag = mac16(keys.tag_hello.expose(), &[&head, &st.s_i, &st.s_r])?;
    h.mac1 = mac16(mac1.0.expose(), &[&head, &h.tag])?;
    Ok(h)
}

/// T: mac1 of a Hello verifies under `key`.
pub fn hello_mac1_ok(key: &Mac1Key, h: &Hello) -> Result<bool, Error> {
    let want = mac16(key.0.expose(), &[&hello_head(h), &h.tag])?;
    Ok(ct_eq(&want, &h.mac1))
}

/// T: the tag of a Hello verifies for a pair with these statics.
pub fn hello_tag_ok(keys: &PairKeys, st: &Statics, h: &Hello) -> Result<bool, Error> {
    let want = mac16(keys.tag_hello.expose(), &[&hello_head(h), &st.s_i, &st.s_r])?;
    Ok(ct_eq(&want, &h.tag))
}

/// T, slow search: the counter of a Hello whose tag verified, read from the
/// masked counter. `None` for 0 or for a value not below 2^63 (section 13.3:
/// a failure of the Hello).
pub fn hello_counter(keys: &PairKeys, st: &Statics, h: &Hello) -> Result<Option<u64>, Error> {
    let n = u64::from_be_bytes(xor8(h.masked_counter, mask(keys, st, &h.hint, h.random)?));
    Ok((n != 0 && n < COUNTER_LIMIT).then_some(n))
}

/// `h_noise` = SHA-256(Init[36..1348]).
fn h_noise(i: &Init) -> Result<[u8; 32], Error> {
    sha256(&[&i.e, &i.e1, &i.payload])
}

/// The tag of an Init: `MAC16(K_tag, prologue || request || s_i || s_r ||
/// h_noise)`.
fn init_tag(
    keys: &PairKeys,
    st: &Statics,
    prologue: &[u8; PROLOGUE_LEN],
    i: &Init,
) -> Result<[u8; 16], Error> {
    mac16(
        keys.tag_init.expose(),
        &[prologue, &i.request, &st.s_i, &st.s_r, &h_noise(i)?],
    )
}

/// mac1 of an Init: `MAC16(K_mac1, prologue || Init[0..1348])`.
fn init_mac1(key: &Mac1Key, prologue: &[u8; PROLOGUE_LEN], i: &Init) -> Result<[u8; 16], Error> {
    mac16(
        key.0.expose(),
        &[
            prologue,
            &[MARKER, T_INIT, 0, 0],
            &i.request,
            &i.tag,
            &i.e,
            &i.e1,
            &i.payload,
        ],
    )
}

/// R: fill the tag and mac1 of an Init whose Noise part is written.
pub(crate) fn seal_init(
    keys: &PairKeys,
    mac1: &Mac1Key,
    st: &Statics,
    prologue: &[u8; PROLOGUE_LEN],
    i: &mut Init,
) -> Result<(), Error> {
    i.tag = init_tag(keys, st, prologue, i)?;
    i.mac1 = init_mac1(mac1, prologue, i)?;
    Ok(())
}

/// T, step 3: mac1 with the key that verified the Hello, then `h_noise` and
/// the tag of the pair. Both are computed and compared in constant time;
/// the answer is one boolean.
pub fn init_entry_ok(
    mac1: &Mac1Key,
    keys: &PairKeys,
    st: &Statics,
    prologue: &[u8; PROLOGUE_LEN],
    i: &Init,
) -> Result<bool, Error> {
    if !ct_eq(&init_mac1(mac1, prologue, i)?, &i.mac1) {
        return Ok(false);
    }
    Ok(ct_eq(&init_tag(keys, st, prologue, i)?, &i.tag))
}

/// The MAC of T on a Resp: `MAC16(K_mac, prologue || Init || s_i || s_r ||
/// Resp[0..1220])`.
pub(crate) fn resp_mac(
    keys: &PairKeys,
    st: &Statics,
    prologue: &[u8; PROLOGUE_LEN],
    init: &[u8],
    r: &Resp,
) -> Result<[u8; 16], Error> {
    mac16(
        keys.mac_r.expose(),
        &[
            prologue,
            init,
            &st.s_i,
            &st.s_r,
            &[MARKER, T_RESP, 0, 0],
            &r.e,
            &r.ekem1,
            &r.payload,
        ],
    )
}

/// The MAC of T on a Refuse: `MAC16(K_mac, prologue || Init || s_i || s_r ||
/// Refuse[0..16])`.
fn refuse_mac(
    keys: &PairKeys,
    st: &Statics,
    prologue: &[u8; PROLOGUE_LEN],
    init: &[u8],
) -> Result<[u8; 16], Error> {
    mac16(
        keys.mac_r.expose(),
        &[prologue, init, &st.s_i, &st.s_r, &Refuse::head()],
    )
}

/// T: the Refuse of an Init (section 8.8).
pub fn build_refuse(
    keys: &PairKeys,
    st: &Statics,
    prologue: &[u8; PROLOGUE_LEN],
    init: &[u8],
) -> Result<Refuse, Error> {
    Ok(Refuse {
        mac: refuse_mac(keys, st, prologue, init)?,
    })
}

/// R: the MAC of a Refuse verifies.
pub fn refuse_ok(
    keys: &PairKeys,
    st: &Statics,
    prologue: &[u8; PROLOGUE_LEN],
    init: &[u8],
    r: &Refuse,
) -> Result<bool, Error> {
    Ok(ct_eq(&refuse_mac(keys, st, prologue, init)?, &r.mac))
}

/// R, section 17.2 step 5: the session of a Resp with outcome 0 or 4 grants
/// only what the Init asked. The flows only among those asked, control not
/// with a maximum fps from 1 to 9; the codec one that R decodes (H.264, or
/// H.265 if R said so); D and A not above the largest datagram of R; the
/// multicast path only if R said it can join a group. The other outcomes
/// carry no session (the parser checked their zero bytes, and the maximum
/// of T, section 13.1, is checked before the parser).
#[must_use]
pub fn resp_fits(asked: &InitPayload, got: &RespPayload) -> bool {
    let Some(s) = got.session.as_ref() else {
        return true;
    };
    let (f, a) = (s.flows, asked.flows);
    let flows = (!f.video || a.video) && (!f.audio || a.audio) && (!f.control || a.control);
    let fps = !f.control || asked.max_fps == 0 || asked.max_fps >= 10;
    let codec = !f.video || s.codec == 1 || (s.codec == 2 && asked.h265);
    let video = !f.video || s.video_datagram <= asked.max_datagram;
    let audio = s.audio.is_none_or(|x| x.datagram <= asked.max_datagram);
    let group = !s.multicast || asked.multicast;
    flows && fps && codec && video && audio && group
}
