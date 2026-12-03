// Fuzz target: the records of the control channel in clear, both directions
// (wfss_wire::fuzz::control).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![no_main]
#![forbid(unsafe_code)]

libfuzzer_sys::fuzz_target!(|data: &[u8]| wfss_wire::fuzz::control(data));
