// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The protocol core of WFSS, sans-IO: no sockets, threads, files or clocks
//! of its own. It takes bytes, instants and random bytes from its caller and
//! returns messages, writes to make and verdicts.
//!
//! This crate implements, from the specification
//! (`WFSS_PROTOCOL.md`):
//!
//! - the Noise symmetric state of section 9.3 ([`noise`]);
//! - the keys of sections 4 and 10 ([`keys`]);
//! - the MACs, tags, hints and masked counters of section 8 ([`messages`]);
//! - the handshake of R and of T, byte by byte ([`handshake`]);
//! - the rules of the psk chains of section 11 and the alarm windows of
//!   section 16 ([`chain`]);
//! - the Hello counters of section 13 ([`counter`]) and the hint index of
//!   T ([`hints`]);
//! - the parts of the ingress of T: addresses and sources ([`addr`]),
//!   openings and slots ([`openings`]), the caps with their fair queues
//!   ([`caps`]), one chain at the ingress of T ([`gate`]), and the
//!   connection machine of T that puts them together ([`ingress`]);
//! - the session of the control channel ([`session`]) and the media
//!   machines ([`media_r`], [`media_t`]);
//! - of WFSS-control, the code of a request, the cost and the filter of a
//!   text ([`control`]) and the control side of R ([`control_r`]).
//!
//! `#![forbid(unsafe_code)]`: the boundary crate `wfas3-sys` is the only
//! crate of the project without that attribute, and every primitive and
//! every operation with a static key runs through it. Secrets live in [`secret::Secret`],
//! which erases itself when dropped and has neither `Clone` nor `Debug`;
//! MACs, tags, hints, psks and fingerprints are compared with
//! [`ct::ct_eq`].

#![no_std]
#![forbid(unsafe_code)]

extern crate alloc;

pub mod addr;
pub mod archive;
pub mod caps;
pub mod chain;
pub mod consts;
pub mod control;
pub mod control_r;
pub mod control_t;
pub mod counter;
mod crypto;
pub mod ct;
pub mod datagram;
pub mod echo;
pub mod encoder;
#[cfg(any(test, feature = "fuzz-api"))]
pub mod fuzz;
#[cfg(any(test, feature = "fuzz-api"))]
pub mod fuzz_grant;
#[cfg(any(test, feature = "fuzz-api"))]
pub mod fuzz_media_r;
#[cfg(any(test, feature = "fuzz-api"))]
pub mod fuzz_media_t;
#[cfg(any(test, feature = "fuzz-api"))]
pub mod fuzz_pair;
#[cfg(any(test, feature = "fuzz-api"))]
pub mod fuzz_session;
#[cfg(any(test, feature = "fuzz-api"))]
pub mod fuzz_writer;
pub mod gate;
pub mod geometry;
pub mod group_t;
pub mod handshake;
pub mod hints;
pub mod ingress;
pub mod keys;
pub mod media_r;
pub mod media_t;
pub mod messages;
pub mod noise;
pub mod openings;
pub mod outbound;
#[cfg(kani)]
mod proofs;
pub mod record;
pub mod rekey;
pub mod reserve;
pub mod rng;
pub mod secret;
pub mod session;
pub mod writer;

use wfss_wire::WireError;

/// Why an operation of the core failed. The protocol never tells the reason
/// to the peer: a failure closes, silently where the specification says so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The random source failed (section 3.4): fatal for the operation.
    Random,
    /// A call into the library of WFAS v3 or its primitives failed.
    Library(wfas3_sys::Error),
    /// A MAC, a tag or an AEAD tag did not verify.
    Auth,
    /// A Diffie-Hellman output, a derived psk or a fingerprint was all zero
    /// (sections 1 and 3.1).
    Zero,
    /// A message or a record did not parse.
    Format(WireError),
    /// An encapsulation key failed the input check of FIPS 203.
    KemKey,
    /// The operation is not allowed in this state (a programming error of
    /// the caller, which fails closed).
    State,
    /// A counter or a nonce would leave its range; on R also a Resp with a
    /// maximum of T above 2^62. For a chain of R both make it
    /// unusable until the pair is replaced.
    Exhausted,
    /// A queue of the session is full: the frame was not queued.
    Full,
}

impl From<wfas3_sys::Error> for Error {
    fn from(e: wfas3_sys::Error) -> Self {
        match e {
            wfas3_sys::Error::Auth => Self::Auth,
            other => Self::Library(other),
        }
    }
}

impl From<WireError> for Error {
    fn from(e: WireError) -> Self {
        Self::Format(e)
    }
}
