// Fuzz target: WFSS-control between two honest pairs of sessions and the
// control side of T, with the person, the desktop and the delays written by
// the input (wfss_core::fuzz_grant::grant).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![no_main]
#![forbid(unsafe_code)]

libfuzzer_sys::fuzz_target!(|data: &[u8]| wfss_core::fuzz_grant::grant(data));
