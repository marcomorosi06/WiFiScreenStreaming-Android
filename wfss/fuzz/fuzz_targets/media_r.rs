// Fuzz target: the media machine of R against a T written by the input
// (wfss_core::fuzz_media_r::media_r).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![no_main]
#![forbid(unsafe_code)]

libfuzzer_sys::fuzz_target!(|data: &[u8]| wfss_core::fuzz_media_r::media_r(data));
