// Fuzz target: the connection machine of T driven by a stream of choices
// (wfss_core::fuzz::ingress, properties P-1 to P-8 in its source).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![no_main]
#![forbid(unsafe_code)]

libfuzzer_sys::fuzz_target!(|data: &[u8]| wfss_core::fuzz::ingress(data));
