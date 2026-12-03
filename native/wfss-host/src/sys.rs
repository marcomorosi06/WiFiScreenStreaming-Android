// The few facilities of the system that std does not give: the raw and
// boot clocks (section 2), the kernel random generator (section 3.4), the
// socket options of section 7.4, the protections against dumps (section
// 0.2) and the filesystem check of section 6.1.
//
// Linux and Android follow the specification. macOS and Windows are the
// declared deviations of the Desktop app (DEVIATIONS.md): their nearest
// equivalents, or nothing where there is none.
//
// Copyright (c) 2026 Marco Morosi
// SPDX-License-Identifier: EUPL-1.2

#![allow(unsafe_code)]

use std::io;

/// Milliseconds of the raw clock (`CLOCK_MONOTONIC_RAW`).
#[must_use]
pub fn raw_ms() -> u64 {
    imp::clock(imp::RAW) / 1_000_000
}

/// Milliseconds of the boot clock (`CLOCK_BOOTTIME`).
#[must_use]
pub fn boot_ms() -> u64 {
    imp::clock(imp::BOOT) / 1_000_000
}

/// Microseconds of the boot clock, for `wfas3_set_time`.
#[must_use]
pub fn boot_us() -> u64 {
    imp::clock(imp::BOOT) / 1_000
}

/// Microseconds of the raw clock: the capture instants of T.
#[must_use]
pub fn raw_us() -> u64 {
    imp::clock(imp::RAW) / 1_000
}

/// Fill `buf` from the kernel generator; a failure or a short read is an
/// error (section 3.4).
pub fn random(buf: &mut [u8]) -> io::Result<()> {
    imp::random(buf)
}

/// The protections of the process: no core dump, not dumpable (section
/// 0.2). Best effort: what the system refuses is left as it is.
pub fn harden_process() {
    imp::harden();
}

/// The filesystem of `path` is NFS, SMB/CIFS or FUSE (section 6.1).
#[must_use]
pub fn remote_filesystem(path: &std::path::Path) -> bool {
    imp::remote_fs(path)
}

/// Socket options of section 7.4 that std does not set.
pub mod sock {
    pub use super::imp::{
        defer_accept, linger_zero, notsent_lowat, rcvbuf, tos, window_clamp,
    };
}

/// `O_NOFOLLOW` for `OpenOptionsExt::custom_flags`.
#[cfg(unix)]
pub const O_NOFOLLOW: i32 = imp::O_NOFOLLOW;

#[cfg(any(target_os = "linux", target_os = "android"))]
mod imp {
    use core::ffi::{c_int, c_long, c_void};
    use std::io;
    use std::os::fd::AsRawFd;

    pub const RAW: c_int = 4;
    pub const BOOT: c_int = 7;

    #[cfg(any(target_arch = "arm", target_arch = "aarch64"))]
    pub const O_NOFOLLOW: i32 = 0o100_000;
    #[cfg(not(any(target_arch = "arm", target_arch = "aarch64")))]
    pub const O_NOFOLLOW: i32 = 0o400_000;

    #[cfg(target_arch = "aarch64")]
    const SYS_GETRANDOM: c_long = 278;
    #[cfg(target_arch = "arm")]
    const SYS_GETRANDOM: c_long = 384;
    #[cfg(target_arch = "x86_64")]
    const SYS_GETRANDOM: c_long = 318;
    #[cfg(target_arch = "x86")]
    const SYS_GETRANDOM: c_long = 355;
    #[cfg(target_arch = "riscv64")]
    const SYS_GETRANDOM: c_long = 278;

    #[repr(C)]
    struct Timespec {
        sec: c_long,
        nsec: c_long,
    }

    #[repr(C)]
    struct Linger {
        onoff: c_int,
        linger: c_int,
    }

    #[repr(C)]
    struct Rlimit {
        cur: core::ffi::c_ulong,
        max: core::ffi::c_ulong,
    }

    unsafe extern "C" {
        fn clock_gettime(id: c_int, ts: *mut Timespec) -> c_int;
        fn syscall(num: c_long, ...) -> c_long;
        fn setsockopt(fd: c_int, level: c_int, name: c_int, val: *const c_void, len: u32) -> c_int;
        fn prctl(option: c_int, ...) -> c_int;
        fn setrlimit(resource: c_int, rlim: *const Rlimit) -> c_int;
        fn statfs(path: *const core::ffi::c_char, buf: *mut c_void) -> c_int;
    }

    pub fn clock(id: c_int) -> u64 {
        let mut ts = Timespec { sec: 0, nsec: 0 };
        // SAFETY: ts is a valid timespec for the call.
        let r = unsafe { clock_gettime(id, &raw mut ts) };
        if r != 0 {
            return 0;
        }
        let s = u64::try_from(ts.sec).unwrap_or(0);
        let n = u64::try_from(ts.nsec).unwrap_or(0);
        s.saturating_mul(1_000_000_000).saturating_add(n)
    }

    pub fn random(buf: &mut [u8]) -> io::Result<()> {
        let mut at = 0usize;
        while at < buf.len() {
            let rest = &mut buf[at..];
            // SAFETY: getrandom(2) writes at most rest.len() bytes into rest;
            // flags 0 waits until the generator is initialised.
            let n = unsafe {
                syscall(SYS_GETRANDOM, rest.as_mut_ptr().cast::<c_void>(), rest.len(), 0u32)
            };
            if n < 0 {
                let e = io::Error::last_os_error();
                if e.kind() == io::ErrorKind::Interrupted {
                    continue;
                }
                return Err(e);
            }
            let n = usize::try_from(n).map_err(|_| io::Error::other("getrandom"))?;
            if n == 0 {
                return Err(io::Error::other("getrandom returned nothing"));
            }
            at += n;
        }
        Ok(())
    }

    pub fn harden() {
        let zero = Rlimit { cur: 0, max: 0 };
        // SAFETY: RLIMIT_CORE (4) with a valid rlimit; PR_SET_DUMPABLE (4)
        // with 0. Both only restrict this process.
        unsafe {
            let _ = setrlimit(4, &raw const zero);
            let z: core::ffi::c_ulong = 0;
            let _ = prctl(4, z, z, z, z);
        }
    }

    pub fn remote_fs(path: &std::path::Path) -> bool {
        use std::os::unix::ffi::OsStrExt;
        let Ok(c) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
            return true;
        };
        // struct statfs starts with f_type, a word, on every Linux ABI; 512
        // bytes hold the whole structure everywhere.
        let mut buf = [0u64; 64];
        // SAFETY: c is NUL-terminated; buf is larger than struct statfs.
        let r = unsafe { statfs(c.as_ptr(), buf.as_mut_ptr().cast::<c_void>()) };
        if r != 0 {
            return true;
        }
        let word = if core::mem::size_of::<c_long>() == 8 {
            buf[0]
        } else {
            buf[0] & 0xFFFF_FFFF
        };
        matches!(
            word,
            0x6969 | 0x517B | 0xFF53_4D42 | 0xFE53_4D42 | 0x6573_5546
        )
    }

    fn set(fd: c_int, level: c_int, name: c_int, val: c_int) -> io::Result<()> {
        // SAFETY: an int option of the socket fd.
        let r = unsafe {
            setsockopt(fd, level, name, (&raw const val).cast::<c_void>(), 4)
        };
        if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    pub fn linger_zero<S: AsRawFd>(s: &S) -> io::Result<()> {
        let l = Linger { onoff: 1, linger: 0 };
        // SAFETY: SOL_SOCKET (1), SO_LINGER (13) with a valid linger.
        let r = unsafe {
            setsockopt(s.as_raw_fd(), 1, 13, (&raw const l).cast::<c_void>(), 8)
        };
        if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    pub fn defer_accept<S: AsRawFd>(s: &S, secs: i32) -> io::Result<()> {
        set(s.as_raw_fd(), 6, 9, secs)
    }

    pub fn rcvbuf<S: AsRawFd>(s: &S, bytes: i32) -> io::Result<()> {
        set(s.as_raw_fd(), 1, 8, bytes)
    }

    pub fn window_clamp<S: AsRawFd>(s: &S, bytes: i32) -> io::Result<()> {
        set(s.as_raw_fd(), 6, 10, bytes)
    }

    pub fn notsent_lowat<S: AsRawFd>(s: &S, bytes: i32) -> io::Result<()> {
        set(s.as_raw_fd(), 6, 25, bytes)
    }

    /// `IP_TOS` or `IPV6_TCLASS`.
    pub fn tos<S: AsRawFd>(s: &S, v6: bool, value: i32) -> io::Result<()> {
        if v6 {
            set(s.as_raw_fd(), 41, 67, value)
        } else {
            set(s.as_raw_fd(), 0, 1, value)
        }
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use core::ffi::{c_int, c_long, c_void};
    use std::io;
    use std::os::fd::AsRawFd;

    pub const RAW: c_int = 4;
    // CLOCK_MONOTONIC of macOS goes on while the system sleeps: the boot
    // clock of section 2.
    pub const BOOT: c_int = 6;
    pub const O_NOFOLLOW: i32 = 0x0100;

    #[repr(C)]
    struct Timespec {
        sec: c_long,
        nsec: c_long,
    }

    #[repr(C)]
    struct Linger {
        onoff: c_int,
        linger: c_int,
    }

    #[repr(C)]
    struct Rlimit {
        cur: u64,
        max: u64,
    }

    unsafe extern "C" {
        fn clock_gettime(id: c_int, ts: *mut Timespec) -> c_int;
        fn getentropy(buf: *mut c_void, len: usize) -> c_int;
        fn setsockopt(fd: c_int, level: c_int, name: c_int, val: *const c_void, len: u32) -> c_int;
        fn setrlimit(resource: c_int, rlim: *const Rlimit) -> c_int;
    }

    pub fn clock(id: c_int) -> u64 {
        let mut ts = Timespec { sec: 0, nsec: 0 };
        // SAFETY: ts is a valid timespec.
        if unsafe { clock_gettime(id, &raw mut ts) } != 0 {
            return 0;
        }
        u64::try_from(ts.sec)
            .unwrap_or(0)
            .saturating_mul(1_000_000_000)
            .saturating_add(u64::try_from(ts.nsec).unwrap_or(0))
    }

    pub fn random(buf: &mut [u8]) -> io::Result<()> {
        for chunk in buf.chunks_mut(256) {
            // SAFETY: getentropy writes chunk.len() <= 256 bytes.
            if unsafe { getentropy(chunk.as_mut_ptr().cast::<c_void>(), chunk.len()) } != 0 {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }

    pub fn harden() {
        let zero = Rlimit { cur: 0, max: 0 };
        // SAFETY: RLIMIT_CORE (4) with a valid rlimit.
        unsafe {
            let _ = setrlimit(4, &raw const zero);
        }
    }

    pub fn remote_fs(_path: &std::path::Path) -> bool {
        false
    }

    fn set(fd: c_int, level: c_int, name: c_int, val: c_int) -> io::Result<()> {
        // SAFETY: an int option of the socket fd.
        let r = unsafe { setsockopt(fd, level, name, (&raw const val).cast::<c_void>(), 4) };
        if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    pub fn linger_zero<S: AsRawFd>(s: &S) -> io::Result<()> {
        let l = Linger { onoff: 1, linger: 0 };
        // SAFETY: SOL_SOCKET (0xffff), SO_LINGER (0x80).
        let r = unsafe {
            setsockopt(s.as_raw_fd(), 0xffff, 0x80, (&raw const l).cast::<c_void>(), 8)
        };
        if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
    }

    pub fn defer_accept<S: AsRawFd>(_s: &S, _secs: i32) -> io::Result<()> {
        Ok(())
    }

    pub fn rcvbuf<S: AsRawFd>(s: &S, bytes: i32) -> io::Result<()> {
        set(s.as_raw_fd(), 0xffff, 0x1002, bytes)
    }

    pub fn window_clamp<S: AsRawFd>(_s: &S, _bytes: i32) -> io::Result<()> {
        Ok(())
    }

    pub fn notsent_lowat<S: AsRawFd>(s: &S, bytes: i32) -> io::Result<()> {
        set(s.as_raw_fd(), 6, 0x201, bytes)
    }

    pub fn tos<S: AsRawFd>(s: &S, v6: bool, value: i32) -> io::Result<()> {
        if v6 {
            set(s.as_raw_fd(), 41, 36, value)
        } else {
            set(s.as_raw_fd(), 0, 3, value)
        }
    }
}

#[cfg(windows)]
mod imp {
    use std::io;
    use std::sync::OnceLock;
    use std::time::Instant;

    pub const RAW: i32 = 0;
    pub const BOOT: i32 = 1;

    #[link(name = "bcryptprimitives", kind = "raw-dylib")]
    unsafe extern "system" {
        fn ProcessPrng(data: *mut u8, len: usize) -> i32;
    }

    static START: OnceLock<Instant> = OnceLock::new();

    // Windows has no raw clock: both clocks are the monotonic one of std
    // (a declared deviation).
    pub fn clock(_id: i32) -> u64 {
        let s = START.get_or_init(Instant::now);
        u64::try_from(s.elapsed().as_nanos())
            .unwrap_or(u64::MAX)
            .saturating_add(1_000_000_000)
    }

    pub fn random(buf: &mut [u8]) -> io::Result<()> {
        // SAFETY: ProcessPrng fills buf.len() bytes and never fails.
        let _ = unsafe { ProcessPrng(buf.as_mut_ptr(), buf.len()) };
        Ok(())
    }

    pub fn harden() {}

    pub fn remote_fs(path: &std::path::Path) -> bool {
        // A UNC path is a share of the network.
        path.to_string_lossy().starts_with("\\\\")
    }

    pub fn linger_zero<S>(_s: &S) -> io::Result<()> {
        Ok(())
    }
    pub fn defer_accept<S>(_s: &S, _secs: i32) -> io::Result<()> {
        Ok(())
    }
    pub fn rcvbuf<S>(_s: &S, _bytes: i32) -> io::Result<()> {
        Ok(())
    }
    pub fn window_clamp<S>(_s: &S, _bytes: i32) -> io::Result<()> {
        Ok(())
    }
    pub fn notsent_lowat<S>(_s: &S, _bytes: i32) -> io::Result<()> {
        Ok(())
    }
    pub fn tos<S>(_s: &S, _v6: bool, _value: i32) -> io::Result<()> {
        Ok(())
    }
}
