// Fuzz target: the WFSS pair record, the settings and the key file (wfss_wire::fuzz::records).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![no_main]
#![forbid(unsafe_code)]

libfuzzer_sys::fuzz_target!(|data: &[u8]| wfss_wire::fuzz::records(data));
