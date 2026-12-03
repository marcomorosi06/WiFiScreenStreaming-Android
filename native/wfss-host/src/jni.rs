// Copyright (c) 2026 Marco Morosi
// SPDX-License-Identifier: EUPL-1.2

// The JNI surface: a handful of functions with byte arrays in and out, so
// that no JNI library is needed. Only four functions of the JNI table are
// used (GetArrayLength, NewByteArray, GetByteArrayRegion,
// SetByteArrayRegion), by their fixed index in the table of JNI 1.6.
//
// The same library serves the Desktop app (class `WfssNative` in the
// default package) and the Android app (class
// `com.cuscus.wifiscreenstreaming.core.WfssNative`): both sets of symbols
// are exported.

#![allow(unsafe_code)]

use std::ffi::c_void;
use std::path::PathBuf;
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::host::{Host, Shared, StartArgs, StartError};
use crate::net::In;

type JEnv = *mut *const *const c_void;
type JObj = *mut c_void;

const GET_ARRAY_LENGTH: usize = 171;
const NEW_BYTE_ARRAY: usize = 176;
const GET_BYTE_ARRAY_REGION: usize = 200;
const SET_BYTE_ARRAY_REGION: usize = 208;

type FnLen = unsafe extern "system" fn(JEnv, JObj) -> i32;
type FnNew = unsafe extern "system" fn(JEnv, i32) -> JObj;
type FnGet = unsafe extern "system" fn(JEnv, JObj, i32, i32, *mut i8);
type FnSet = unsafe extern "system" fn(JEnv, JObj, i32, i32, *const i8);

unsafe fn table(env: JEnv, i: usize) -> *const c_void {
    // SAFETY: env points to the JNI function table pointer; index i is
    // inside the table of every JNI version from 1.6.
    unsafe { *(*env).add(i) }
}

/// The bytes of a Java byte[] (empty for null).
unsafe fn bytes_of(env: JEnv, arr: JObj) -> Vec<u8> {
    if arr.is_null() {
        return Vec::new();
    }
    // SAFETY: the entries of the table have these signatures in jni.h.
    unsafe {
        let len: FnLen = std::mem::transmute(table(env, GET_ARRAY_LENGTH));
        let get: FnGet = std::mem::transmute(table(env, GET_BYTE_ARRAY_REGION));
        let n = len(env, arr).max(0);
        let mut v = vec![0u8; usize::try_from(n).unwrap_or(0)];
        get(env, arr, 0, n, v.as_mut_ptr().cast::<i8>());
        v
    }
}

/// A new Java byte[] with these bytes.
unsafe fn new_array(env: JEnv, b: &[u8]) -> JObj {
    let Ok(n) = i32::try_from(b.len()) else {
        return std::ptr::null_mut();
    };
    // SAFETY: the entries of the table have these signatures in jni.h.
    unsafe {
        let new: FnNew = std::mem::transmute(table(env, NEW_BYTE_ARRAY));
        let set: FnSet = std::mem::transmute(table(env, SET_BYTE_ARRAY_REGION));
        let a = new(env, n);
        if !a.is_null() {
            set(env, a, 0, n, b.as_ptr().cast::<i8>());
        }
        a
    }
}

/// A running host: its input channel and its events.
pub struct Handle {
    tx: Sender<In>,
    sh: Arc<Shared>,
}

impl Handle {
    /// Start a host. The error is the reason it did not start: 1 self-test,
    /// 2 another instance, 3 network filesystem, 4 archive unreadable, 5
    /// disk, 6 library.
    pub fn spawn(dir: &[u8], k_arch: &[u8], name: &[u8], home: &[u8]) -> Result<Self, i32> {
        if k_arch.len() != 32 {
            return Err(4);
        }
        let mut k = [0u8; 32];
        k.copy_from_slice(k_arch);
        let mut n = [0u8; 32];
        let l = name.len().min(32);
        n[..l].copy_from_slice(&name[..l]);
        let dir = PathBuf::from(String::from_utf8_lossy(dir).into_owned());
        let home =
            (!home.is_empty()).then(|| PathBuf::from(String::from_utf8_lossy(home).into_owned()));
        let (tx, rx) = channel::<In>();
        let sh = Shared::new();
        let args = StartArgs {
            dir,
            k_arch: k,
            name: n,
            home,
        };
        zeroize::Zeroize::zeroize(&mut k);
        let (res_tx, res_rx) = channel::<i32>();
        let tx2 = tx.clone();
        let sh2 = Arc::clone(&sh);
        std::thread::Builder::new()
            .name("wfss-host".into())
            .spawn(move || {
                let host = match Host::new(args, tx2, Arc::clone(&sh2)) {
                    Ok(h) => {
                        let _ = res_tx.send(0);
                        h
                    }
                    Err(e) => {
                        let code = match e {
                            StartError::Selftest => 1,
                            StartError::Locked => 2,
                            StartError::Remote => 3,
                            StartError::Unreadable => 4,
                            StartError::Io => 5,
                            StartError::Library => 6,
                        };
                        let _ = res_tx.send(code);
                        sh2.dead.store(true, std::sync::atomic::Ordering::SeqCst);
                        return;
                    }
                };
                let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| host.run(&rx)));
                if r.is_err() {
                    sh2.push(
                        crate::api::Wr::new(crate::api::ev::FATAL)
                            .str16(b"internal error")
                            .0,
                    );
                }
                sh2.dead.store(true, std::sync::atomic::Ordering::SeqCst);
                sh2.wake();
            })
            .map_err(|_| 6)?;
        match res_rx.recv_timeout(Duration::from_secs(30)).unwrap_or(6) {
            0 => Ok(Self { tx, sh }),
            e => Err(e),
        }
    }

    /// Hand a command to the host.
    pub fn command(&self, c: Vec<u8>) -> bool {
        self.tx.send(In::Cmd(c)).is_ok()
    }

    /// A frame of the video encoder of T.
    pub fn video(&self, config: u8, keyframe: bool, droppable: bool, capture: u64, data: Vec<u8>) -> bool {
        self.tx
            .send(In::Video {
                config,
                keyframe,
                droppable,
                capture,
                data,
            })
            .is_ok()
    }

    /// An Opus frame of T.
    pub fn audio(&self, epoch: u8, position: u64, capture: u64, data: Vec<u8>) -> bool {
        self.tx
            .send(In::Audio {
                epoch,
                position,
                capture,
                data,
            })
            .is_ok()
    }

    /// The next event, waiting at most `ms`; `None` when there is none, and
    /// an empty vector when the host is gone.
    pub fn poll(&self, ms: u64) -> Option<Vec<u8>> {
        if let Some(e) = self.sh.pop(Duration::from_millis(ms)) {
            return Some(e);
        }
        if self.sh.dead.load(std::sync::atomic::Ordering::SeqCst) {
            return Some(Vec::new());
        }
        None
    }

    /// Stop the host.
    pub fn stop(&self) {
        let _ = self.tx.send(In::Stop);
        self.sh.wake();
    }
}

static HOST: Mutex<Option<Arc<Handle>>> = Mutex::new(None);

fn current() -> Option<Arc<Handle>> {
    HOST.lock().ok()?.as_ref().map(Arc::clone)
}

/// Start the host of the process: 0, or the reason (see `Handle::spawn`),
/// 7 if it already runs.
pub fn start(dir: &[u8], k_arch: &[u8], name: &[u8], home: &[u8]) -> i32 {
    let Ok(mut g) = HOST.lock() else {
        return 6;
    };
    if g.is_some() {
        return 7;
    }
    match Handle::spawn(dir, k_arch, name, home) {
        Ok(h) => {
            *g = Some(Arc::new(h));
            0
        }
        Err(e) => e,
    }
}

pub fn stop() {
    let h = HOST.lock().ok().and_then(|mut g| g.take());
    if let Some(h) = h {
        h.stop();
    }
}

pub fn command(c: Vec<u8>) -> bool {
    current().is_some_and(|h| h.command(c))
}

pub fn video(config: u8, keyframe: bool, droppable: bool, capture: u64, data: Vec<u8>) -> bool {
    current().is_some_and(|h| h.video(config, keyframe, droppable, capture, data))
}

pub fn audio(epoch: u8, position: u64, capture: u64, data: Vec<u8>) -> bool {
    current().is_some_and(|h| h.audio(epoch, position, capture, data))
}

pub fn poll(ms: u64) -> Option<Vec<u8>> {
    current()?.poll(ms)
}

macro_rules! exports {
    ($start:ident, $stop:ident, $cmd:ident, $video:ident, $audio:ident, $poll:ident, $now:ident) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $start(
            env: JEnv,
            _cls: JObj,
            dir: JObj,
            k: JObj,
            name: JObj,
            home: JObj,
        ) -> i32 {
            let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                // SAFETY: env and the arrays come from the JVM for this call.
                let (d, mut key, n, h) = unsafe {
                    (bytes_of(env, dir), bytes_of(env, k), bytes_of(env, name), bytes_of(env, home))
                };
                let code = start(&d, &key, &n, &h);
                zeroize::Zeroize::zeroize(&mut key);
                code
            }));
            r.unwrap_or(6)
        }

        #[unsafe(no_mangle)]
        pub extern "system" fn $stop(_env: JEnv, _cls: JObj) {
            let _ = std::panic::catch_unwind(stop);
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $cmd(env: JEnv, _cls: JObj, c: JObj) -> u8 {
            // SAFETY: env and the array come from the JVM for this call.
            let b = unsafe { bytes_of(env, c) };
            std::panic::catch_unwind(move || u8::from(command(b))).unwrap_or(0)
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $video(
            env: JEnv,
            _cls: JObj,
            config: i32,
            flags: i32,
            capture: i64,
            data: JObj,
        ) -> u8 {
            // SAFETY: env and the array come from the JVM for this call.
            let b = unsafe { bytes_of(env, data) };
            let cfg = u8::try_from(config & 0xFF).unwrap_or(0);
            let cap = u64::try_from(capture).unwrap_or(0);
            std::panic::catch_unwind(move || {
                u8::from(video(cfg, flags & 1 != 0, flags & 4 != 0, cap, b))
            })
            .unwrap_or(0)
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $audio(
            env: JEnv,
            _cls: JObj,
            epoch: i32,
            position: i64,
            capture: i64,
            data: JObj,
        ) -> u8 {
            // SAFETY: env and the array come from the JVM for this call.
            let b = unsafe { bytes_of(env, data) };
            let e = u8::try_from(epoch & 0xFF).unwrap_or(0);
            let p = u64::try_from(position).unwrap_or(0);
            let cap = u64::try_from(capture).unwrap_or(0);
            std::panic::catch_unwind(move || u8::from(audio(e, p, cap, b))).unwrap_or(0)
        }

        #[unsafe(no_mangle)]
        pub unsafe extern "system" fn $poll(env: JEnv, _cls: JObj, ms: i64) -> JObj {
            let ms = u64::try_from(ms.clamp(0, 10_000)).unwrap_or(0);
            match std::panic::catch_unwind(move || poll(ms)) {
                // SAFETY: env comes from the JVM for this call.
                Ok(Some(e)) => unsafe { new_array(env, &e) },
                _ => std::ptr::null_mut(),
            }
        }

        #[unsafe(no_mangle)]
        pub extern "system" fn $now(_env: JEnv, _cls: JObj) -> i64 {
            i64::try_from(crate::sys::raw_us()).unwrap_or(0)
        }
    };
}

exports!(
    Java_WfssNative_nativeStart,
    Java_WfssNative_nativeStop,
    Java_WfssNative_nativeCommand,
    Java_WfssNative_nativeVideo,
    Java_WfssNative_nativeAudio,
    Java_WfssNative_nativePoll,
    Java_WfssNative_nativeNowUs
);

exports!(
    Java_com_cuscus_wifiscreenstreaming_core_WfssNative_nativeStart,
    Java_com_cuscus_wifiscreenstreaming_core_WfssNative_nativeStop,
    Java_com_cuscus_wifiscreenstreaming_core_WfssNative_nativeCommand,
    Java_com_cuscus_wifiscreenstreaming_core_WfssNative_nativeVideo,
    Java_com_cuscus_wifiscreenstreaming_core_WfssNative_nativeAudio,
    Java_com_cuscus_wifiscreenstreaming_core_WfssNative_nativePoll,
    Java_com_cuscus_wifiscreenstreaming_core_WfssNative_nativeNowUs
);
