// Fuzz target: the archive writer against a shadow model, with the library
// of WFAS v3, the machines of the chains, the person, the disk and the clock
// written by the input (wfss_core::fuzz_writer::writer).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![no_main]
#![forbid(unsafe_code)]

libfuzzer_sys::fuzz_target!(|data: &[u8]| wfss_core::fuzz_writer::writer(data));
