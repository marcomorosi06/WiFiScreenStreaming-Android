// Fuzz target: the session machine of the control channel against a peer
// written by the input (wfss_core::fuzz_session::session).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![no_main]
#![forbid(unsafe_code)]

libfuzzer_sys::fuzz_target!(|data: &[u8]| wfss_core::fuzz_session::session(data));
