// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Boundary crate of WFSS: the WFAS v3 C library, draft 8, compiled as it is
//! (build.rs checks every vendored file against `WFAS_V3_DRAFT8.sha256`), and
//! its primitives.
//!
//! This is the only crate of the project with `unsafe`. It has no logic:
//! each safe function converts types and lengths and calls one C function.
//! Before any other use, [`selftest`] must return `Ok`: it runs the power-on
//! self-test of WFAS v3 and checks that the Rust mirrors of the C structures
//! and constants match the header the library was built with.

#![no_std]
#![deny(unsafe_op_in_unsafe_fn)]

extern crate alloc;

use core::sync::atomic::{AtomicBool, Ordering};

pub mod consts;
mod device;
mod ffi;
mod layout;
pub mod tp;

pub use device::{
    Addr, Beacon, Config, DEVICE_ALIGN, Device, ExtInfo, Info, Out, PairReq, Pin, Policy,
    WindowReq, classify, code_format, code_parse, name_clean,
};

/// The raw C structures, for the fields of the request structures.
pub mod raw {
    pub use crate::ffi::wfas3_pair_req;
}

/// An error of a call, from the status of the C function or from this crate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// `WFAS3_E_ARG`.
    Arg,
    /// `WFAS3_E_DROP`.
    Drop,
    /// `WFAS3_E_AUTH`, or an all-zero X25519 output, or a wrong AEAD tag.
    Auth,
    /// `WFAS3_E_ENTROPY`.
    Entropy,
    /// `WFAS3_E_SELFTEST`, or the self-test not run, or the layout differs.
    Selftest,
    /// `WFAS3_E_STATE`.
    State,
    /// `WFAS3_E_FULL`.
    Full,
    /// `WFAS3_E_PERM`.
    Perm,
    /// A status the header does not define.
    Unknown(u32),
    /// A length out of range for the C function.
    Length,
}

fn check(st: u32) -> Result<(), Error> {
    match st {
        consts::OK => Ok(()),
        consts::E_ARG => Err(Error::Arg),
        consts::E_DROP => Err(Error::Drop),
        consts::E_AUTH => Err(Error::Auth),
        consts::E_ENTROPY => Err(Error::Entropy),
        consts::E_SELFTEST => Err(Error::Selftest),
        consts::E_STATE => Err(Error::State),
        consts::E_FULL => Err(Error::Full),
        consts::E_PERM => Err(Error::Perm),
        other => Err(Error::Unknown(other)),
    }
}

static SELFTEST_OK: AtomicBool = AtomicBool::new(false);

fn selftest_passed() -> bool {
    SELFTEST_OK.load(Ordering::Acquire)
}

/// The layout check alone: the Rust mirrors against the C tables.
#[must_use]
pub fn layout_matches() -> bool {
    // SAFETY: plain constants of the C file, read once.
    let (layout_len, consts_len, device_size, device_align) = unsafe {
        (
            ffi::wfss_sys_layout_len,
            ffi::wfss_sys_consts_len,
            ffi::wfss_sys_device_size,
            ffi::wfss_sys_device_align,
        )
    };
    let layout_ptr = core::ptr::addr_of!(ffi::wfss_sys_layout).cast::<usize>();
    let consts_ptr = core::ptr::addr_of!(ffi::wfss_sys_consts).cast::<u64>();
    // SAFETY: the table is a constant array of the C file with layout_len
    // entries; it is read, never written.
    let layout = unsafe { core::slice::from_raw_parts(layout_ptr, layout_len) };
    // SAFETY: as above, with consts_len entries.
    let consts = unsafe { core::slice::from_raw_parts(consts_ptr, consts_len) };
    let t = layout::CTables {
        layout,
        consts,
        device_size,
        device_align,
    };
    layout::matches(&t)
}

/// The power-on self-test: the layout check, then `wfas3_selftest` (every
/// primitive against known answers). The library must not be used if it
/// fails; `Device::new` refuses until it has passed.
pub fn selftest() -> Result<(), Error> {
    if !layout_matches() {
        return Err(Error::Selftest);
    }
    // SAFETY: no argument.
    check(unsafe { ffi::wfas3_selftest() })?;
    SELFTEST_OK.store(true, Ordering::Release);
    Ok(())
}
