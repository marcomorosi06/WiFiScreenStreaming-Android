// Fuzz target: every handshake message and both payloads (wfss_wire::fuzz::handshake).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![no_main]
#![forbid(unsafe_code)]

libfuzzer_sys::fuzz_target!(|data: &[u8]| wfss_wire::fuzz::handshake(data));
