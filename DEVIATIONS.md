# Declared deviations from the specification

The protocol of this application is WFSS and WFSS-control on WFAS v3, as
specified in `wfss/spec/WFSS_PROTOCOL.md` (see `WFSS_PROTOCOL.md`). The
bundle in `wfss/` is used unmodified. This file lists, without softening,
what the Android application does differently from the specification, and
why.

What the specification asks of Android is followed: the archive in the
directory of `getNoBackupFilesDir()` with no backup of any kind (6.1),
K_arch wrapped by the Android Keystore in `archive.key` (6.2), video and
Opus with MediaCodec in the media process of the system (36, 37), and no
commands accepted as T: control is never offered by this device (30).

## 1. Memory of the keys

Section 0.2 asks for the keys in locked memory (`mlock`) excluded from
core dumps (`MADV_DONTDUMP`). The host erases every secret it holds as soon
as it is not needed (zeroize, volatile writes), and the process makes no
dumps (`PR_SET_DUMPABLE` 0, `RLIMIT_CORE` 0), but the memory is not locked
and not marked.

## 2. Instants of arrival

Section 2 and 7.4 take the arrival of a message on T from the kernel
(`SO_TIMESTAMPNS`). The host takes the instant of the raw clock at which
the read returned: later by the time the socket thread took to be
scheduled, never earlier. The capture instant of a picture is the instant
of the encoder output minus the age of the frame given by the surface.

## 3. IPv4 only

Section 7.3 has one socket for IPv4 and one for IPv6. The application gives
the host only the IPv4 addresses of Wi-Fi, Ethernet, the hotspot and USB
tethering, and the socket of WFAS v3 on UDP 14114 is IPv4 only.

## 4. 32-bit devices

The protocol library is built for 64-bit ARM and 64-bit x86 only
(`wfssAbis` in `app/build.gradle.kts`): the application does not install on
a device that runs only 32-bit code. WFAS v3 has not been tried on 32-bit
ABIs yet.

## 5. How WFAS v3 is compiled for Android

`wfas3-sys/VENDOR.md` says that no option of the C compiler comes from the
environment. On Android one does: Bionic, the C library of Android, has no
`explicit_bzero`, which `Lib_Memzero0.c` of HACL* calls on every `__linux__`
system unless `LINUX_NO_EXPLICIT_BZERO` is defined. The Gradle task that
builds the library passes that definition, through a small wrapper around
the clang of the NDK (`build/wfss-host/wfss-cc/`); with it HACL* erases
memory with its own loop of volatile writes, its documented fallback. No
file of the bundle is changed. The bundle should handle Bionic itself
(`__ANDROID__`) in a later publication.

