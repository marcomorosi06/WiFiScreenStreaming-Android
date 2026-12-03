// Fuzz target: the machines of R and of T against each other on a
// simulated network and two simulated disks, with faults chosen by the
// stream (wfss_core::fuzz_pair::pair, properties H-1 to H-6 in its source).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![no_main]
#![forbid(unsafe_code)]

libfuzzer_sys::fuzz_target!(|data: &[u8]| wfss_core::fuzz_pair::pair(data));
