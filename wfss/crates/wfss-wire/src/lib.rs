// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The formats of WFSS, byte by byte, as the specification
//! (`WFSS_PROTOCOL.md`) writes them: handshake messages and payloads
//! (section 8), the chain record (11.1), the WFSS pair record (6.5), the
//! settings (6.7), the image (6.4), the archive files (6.2, 6.3), and the
//! records of the control channel in clear (sections 18 and 19), the
//! datagrams of the media channel and GROUP in clear (sections 23 to 27),
//! the checks of a video frame before the decoder (24.5), and the commands
//! of WFSS-control with their key codes and the Unicode tables of TEXT
//! (section 33).
//!
//! Pure Rust, `no_std`, no allocation, `#![forbid(unsafe_code)]`. A parsed
//! value is always valid: the parsers check the exact length, the header,
//! every reserved byte and every range of the tables. What needs keys or
//! the other message of a handshake is checked by the protocol core.
//!
//! Formats that hold secrets (chain and pair records, the two payloads in
//! clear) are read in place and serialized into `Zeroizing` arrays, so that
//! no copy of a secret outlives its value unerased.

#![no_std]
#![forbid(unsafe_code)]

mod codec;

pub mod chain;
pub mod cmd;
pub mod ctl;
pub mod hid;
pub mod hs;
pub mod media;
pub mod store;
pub mod text;
pub mod unicode;
pub mod video;

#[cfg(any(test, feature = "fuzz-api"))]
pub mod fuzz;

#[cfg(any(test, feature = "fuzz-api"))]
pub mod video_build;

#[cfg(kani)]
mod proofs;

/// Why a message or a record is refused. The protocol never tells the
/// reason to the peer (a refused message closes silently), so this only
/// serves the caller and the tests.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireError {
    /// Not the exact length of the format.
    Length,
    /// A header, magic or version that is not the expected one.
    Header,
    /// A reserved bit or byte not zero.
    Reserved,
    /// A field out of its range.
    Range,
    /// Records out of their required order.
    Order,
}
