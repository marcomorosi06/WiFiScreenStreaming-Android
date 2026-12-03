// Copyright (c) 2026 Marco Morosi
// SPDX-License-Identifier: EUPL-1.2

//! wfss-host: the runtime of WFSS and WFSS-control for WiFi Screen
//! Streaming. The protocol is the bundle in `../../wfss` (specification,
//! wfss-core, wfss-wire, wfas3-sys with WFAS v3), used unmodified; this
//! crate gives it sockets, clocks, the archive on disk and threads, and a
//! JNI surface for the two applications.

pub mod api;
pub mod host;
pub mod jni;
pub mod net;
pub mod policy;
pub mod r;
pub mod store;
pub mod sys;
pub mod t;

/// The functions of the JNI surface, for tests in Rust.
pub use jni::{Handle, audio, command, poll, start, stop, video};
