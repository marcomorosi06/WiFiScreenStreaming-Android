// Fuzz target: the media machine of T against honest media machines of R
// over a network written by the input (wfss_core::fuzz_media_t::media_t).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![no_main]
#![forbid(unsafe_code)]

libfuzzer_sys::fuzz_target!(|data: &[u8]| wfss_core::fuzz_media_t::media_t(data));
