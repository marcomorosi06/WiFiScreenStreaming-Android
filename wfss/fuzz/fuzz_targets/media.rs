// Fuzz target: the datagrams of the media channel in clear and GROUP
// (wfss_wire::fuzz::media).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![no_main]
#![forbid(unsafe_code)]

libfuzzer_sys::fuzz_target!(|data: &[u8]| wfss_wire::fuzz::media(data));
