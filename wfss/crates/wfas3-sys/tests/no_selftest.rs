// A device cannot be made before the self-test has passed. This file is its
// own test process, so no other test runs the self-test first.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(missing_docs)]

#[test]
fn device_refused_before_selftest() {
    assert!(matches!(
        wfas3_sys::Device::new(),
        Err(wfas3_sys::Error::Selftest)
    ));
    assert_eq!(wfas3_sys::selftest(), Ok(()));
    assert!(wfas3_sys::Device::new().is_ok());
}
