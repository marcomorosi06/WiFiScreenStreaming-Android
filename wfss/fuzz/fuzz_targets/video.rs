// Fuzz target: the checks of a video frame before the decoder, sections 24.5
// and 24.6 (wfss_wire::fuzz::video).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![no_main]
#![forbid(unsafe_code)]

libfuzzer_sys::fuzz_target!(|data: &[u8]| wfss_wire::fuzz::video(data));
