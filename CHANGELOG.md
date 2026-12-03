# Changelog

All notable changes to WiFi Screen Streaming (Android).

## Unreleased - 2026-12-02

### Protocol: WFSS and WFSS-control on WFAS v3

- The protocol is now WFSS and WFSS-control on WFAS v3, from the bundle
  published on 2 December 2026 (`wfss/`, used unmodified, every file checked
  against `wfss.sha256` by `checkWfssBundle`). It replaces WFSS v1 with WSS
  pairing and WFAS v2. The previous protocol was removed on request; this
  version does not speak to older versions of the two applications.
- New native library `libwfss_host.so` from `native/wfss-host` (Rust,
  EUPL-1.2, shared with the desktop), built by Gradle with cargo and the NDK
  for arm64-v8a and x86_64 (`buildWfssHost`). Needs Rust 1.97 with the
  Android targets.
- Ports: TCP 14114, UDP 14114 and 14115. No mDNS, no list of devices on
  the network, no address to type: a paired device is found by the probes
  of WFAS v3. While sharing, a multicast lock lets the probes in.
- The sound is the AUDIO of WFSS: Opus at a constant bitrate with
  MediaCodec, encrypted and authenticated with the picture. WFAS v2 is gone.
- Pairing with a code or a PIN, from either side; guests for one session.
- While its sound is sent, the device silences its own speakers, as WiFi
  Audio Streaming does (setting "Silence this device", on by default); the
  volume comes back when the sound stops, and at the next start after a
  crash.
- Per pair: a name given here, the code of the pair, a screen permission
  (never, ask, always). This device grants no control to anybody.
- Watching: control is asked with the mouse button of the bar, or from the
  details of the stage; the person on
  the other device types the three digits shown here; the band "you are
  controlling the screen of <name>" stays while control is granted.
- The archive of the pairs lives in `getNoBackupFilesDir()`, sealed with
  K_arch, which the Android Keystore wraps in `archive.key` (alias
  `wfss-archive-wrap`). The identity key and the lists of paired devices of
  the previous protocol are erased at the first start: pair again.
- Sharing stopped and started again in the same run: the sound encoder is
  stopped with the sharing and asked for again, under a new epoch, at the
  next start (before, the sound and the silencing of the speakers came
  only at the first sharing of a run). The UDP port 14115 is let go at
  once, so that a sharing started right after a stop gets pictures and
  sound. Checked by the end to end test (`tests/netns.rs`).
- Sound: the encoder hands out every packet it has finished after each
  frame (before, one per frame, so a packet late once stayed late, up to
  80 ms). The speakers keep at most the chosen sound delay ready (20, 40,
  80, 150 or 250 ms, 80 by default; before, up to 150 ms): a packet that
  would go past it is left out, so the delay does not grow.
- Watching a device that asks its person first: the flows of the session
  (picture, sound, control) are taken from the wait, as the host gives
  them only there. Before, they were lost, and control was never offered
  ("does not offer control in this session") although the other device
  offered it.
- Control (this device watching another): the stage is a touchpad by
  default. One finger moves the pointer with acceleration; a tap of one,
  two or three fingers is a left, right or middle click; double tap, tap
  and drag, hold to drag, drag lock; two fingers scroll smoothly on both
  axes (1/120 of a notch, natural or classic, with inertia and the axis
  kept), hold two fingers for the right button; two fingers apart zoom the
  picture here (or Ctrl+wheel there); gestures of three and four fingers
  for Windows, GNOME and KDE, or the drag of three fingers (off by
  default). Lifting or adding a finger never moves the pointer (before, the
  pointer jumped where the fingers left after a scroll). The direct mode
  (the finger is the pointer) stays in the bar.
- The pointer is kept on this device and sent as MOUSE_ABS: the zoomed
  picture follows it. Motion is merged and leaves at most every 8 ms.
- A mouse on this device is captured while controlling as a touchpad
  (relative motion, five buttons, both wheels in high resolution).
- Row of keys above the soft keyboard: Ctrl, Alt, Shift, Super armed for
  the next key, Esc, Tab, arrows, Home, End, Page Up and Down, Delete,
  F1 to F12, copy, paste, cut, undo, select all, Alt+Tab.
- Section 35, video behind or stopped: while controlling, when the picture
  shown is more than 500 ms behind or no frame came for 500 ms, everything
  held is let go once, commands are dropped, and the frame says "video
  late: commands paused". It was not done before.
- While only watching, two fingers zoom the picture and one moves it.
- Feel: short composed vibrations (click, two ticks for the right button,
  grip and release for a drag, faint detents while scrolling that fade
  with speed), marked as touch feedback. New permission VIBRATE (not a
  runtime permission, reads nothing).
- Settings > Trackpad, folded: start mode, pointer speed, acceleration,
  tap to click, tap and drag, drag lock, natural scrolling, scrolling
  speed, inertia, the pinch, three and four fingers.

### Interface

- Receive: the paired devices, With a code, With a PIN. Send: the viewers
  (remove), Show a code, Show a PIN, paused requests. Settings: paired
  devices (rename, permission, remove), the files of WFSS. The settings of
  the previous protocol (who may watch without pairing, port, profile,
  H.265, uncompressed sound, sound for WFAS clients, control without the
  picture) are gone.
- Questions follow section 40 of the specification (Yes after 1 s, No
  first, no answer in 30 s is a no); the notification of a question offers
  only Refuse.
- Receive: How to watch has a folded line "Sound delay" (20, 40, 80,
  150, 250 ms), from the next session.
- Stage: the details are a sheet from the bottom (who, only watching or
  controlling, delay, loss, picture, control, sound with a switch,
  Disconnect). Control says why it cannot be asked when the other device
  does not offer it. The bar is one pill moved by its handle, with the
  state of the session on it; open, it has the button of control (ask,
  then the three digits while the request waits, red while controlling),
  keyboard, pointer and Esc while controlling, the sound and the details.
- Stage, control: what came of a request is said (no, no answer within
  30 s, refused at once, screen locked, busy); the code shows how long is
  left of its 30 s; after a no the details say for how long the other
  device most likely refuses new requests (60 s, 10 minutes after three,
  section 31.4), and the button becomes "Ask anyway". Before, the code
  vanished without a word, and a new request was refused at once.
- Stage, while controlling: the band "you are controlling the screen of
  <name>" is a thin dark strip above the picture (always visible, section
  40.3, never over the video). The bar is smaller, fades after a few
  seconds without a touch, goes to the nearest side when let go, and holds
  only control, keyboard, pointer mode, the whole picture (when zoomed)
  and the details; the sound and Esc moved to the details and the row of
  keys.

### Licences and dependencies

- Added: the WFSS protocol library (MIT), WFAS v3 and its primitives
  (HACL*, KaRaMeL, libcrux, fiat-crypto: MIT, Apache-2.0, BSD-1-Clause),
  zeroize (MIT), Unicode data (Unicode-3.0), the Rust standard library
  (Apache-2.0); their texts in `app/src/main/assets/licenses/WFSS-MIT.txt`
  and `WFSS-THIRD-PARTY.txt`, and in the licences screen.
- Removed: Bouncy Castle (and `BouncyCastle.txt`).
- New permission: `CHANGE_WIFI_MULTICAST_STATE` (only while sharing).

### Declared deviations

- See `DEVIATIONS.md`: no locked memory, no kernel timestamps, IPv4 only,
  64-bit ABIs only, and `LINUX_NO_EXPLICIT_BZERO` passed to the compiler of
  WFAS v3 (Bionic has no `explicit_bzero`).
