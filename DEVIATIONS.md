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

## 6. One each: one picture for several screens (outside the specification)

Not a change of the protocol. Section 26 gives every viewer of a sharing
the same picture. The desktop in One each sends a screen for every device
in that one picture, side by side (its DEVIATIONS 9); this application
shows only its own part. The convention belongs to the two applications:
cells of one size, exactly 16:9, in one row, at most 4, the cell of a
device added at the end and never moved while it watches. The picture
carries nothing else, so the row is recognised by its shape
(`core/MosaicView`) and the own cell is the last one of the first picture
that stays the same for 1.2 s. When that guess is wrong (two devices let
in at the same moment, a free cell given in a full row), or a single
32:9 screen looks like a row of two, the person picks the cell, or the
whole picture, in the overview. Every device receives the screens of the
others too: the encryption of WFSS protects them on the network, not from
the other viewers. To keep the own screen sharp, a session asks for a
picture up to 4096 wide (the host of the PC takes the smallest wish of all
its viewers), not only for the width of this screen.

## 7. Sound in time on every device watching (outside the specification)

WFSS has no exchange that compares the clocks of the two ends (sections 20
and 21), so the synchronised playback of WFAS v3 (section 10.6) cannot be
used as written. The two applications do it on their own, on the receiving
side only, from what every AUDIO datagram already carries (the capture
instant on the clock of the sharing device):

- **The offset of the clocks** is the smallest (arrival - capture) seen:
  the smallest of the first 10 s, then moved towards the smallest of each
  second by at most 500 ppm, as WFAS v3 moves its estimate. It includes the
  fastest path of the network, which is almost the same for every device
  of one network: devices on very different paths (a VPN, a slow Wi-Fi
  repeater) can be a few milliseconds apart.
- **D** follows WFAS v3: lateness raises it (D + lateness + 5 ms, at most
  200 ms), 30 s without lateness lower it by 5 ms. Its floor and start are
  the sound delay of the settings (at least 30 ms). D is per device: a
  device that had to raise it plays later than the others by the
  difference until it comes down again. Devices with the same sound delay
  stay in time.
- **The time the output takes** to play what it holds is not known exactly
  on every device (Bluetooth speakers above all): what the output still
  holds is counted, what the hardware adds after it is not.
- Nothing changes on the network: a device that does not do this still
  plays the sound as it arrives.
