# Changelog

All notable changes to WiFi Screen Streaming (Android).

## 1.0.0 - 2026-12-07

The first public release. Version numbers are plain numbers from now on
(MAJOR.MINOR.PATCH, versionName); the tag is v<version>.

### Control without confirmation, and the limit of a grant

- The WFSS bundle is the publication of 7 December 2026: section 28.1,
  control without confirmation (a computer can let a paired device control
  it without a question, off by default, chosen there), and the longest a
  grant lasts chosen per pair (section 32.1). The pair record of the archive
  is 792 bytes; archives written by earlier development builds are not read
  (the app says so and erases nothing): erase them in Settings > Privacy and
  pair again. As T this app still grants no control.
- Settings > Receiving: "Ask for control by itself", when the picture opens
  and again when a grant expires; never after a no, Stop and revoke or a
  permission lowered. With a computer that lets this device in without
  confirmation, you control it at once.
- The texts about control say that a grant lasts 30 minutes or the limit
  chosen on the controlled computer, and that it may need no question there.

### Licences and releases, built and checked

- `app/src/main/assets/licenses/` gains Kotlin's licence and its NOTICE
  (which the Apache License asks to keep), kotlinx.coroutines' and ZXing's
  licences, the app's NOTICE (`wifi-screen-streaming/`), a `README.txt`
  that says which text covers what, with versions, and `files.txt`. The
  app's licence moved to `wifi-screen-streaming/LICENSE.txt`. Settings >
  About > Open-source licences opens them all, the README first.
- Every copied text is pinned by commit and SHA-256 in
  `scripts/licence-copies.lock`; the build checks the copies, `files.txt`
  and the README on every build (`verifyLicenceCopies`);
  `scripts/check-licence-copies.py --online` reads every text upstream
  again.
- `licence-inventory.lock` and `checkLicenceInventory` (before every
  release build): every library of the APK with its exact version and the
  texts that cover it; a release APK with anything else is refused.
- `.github/workflows/release.yml`: for every v* tag, checks the tag
  against versionName and CHANGELOG, the WFSS bundle, every licence text
  online, the Gradle wrapper, the verification and inventory files; builds
  the unsigned release APK with the pinned Rust, NDK and command line tools;
  packs the source of the tag; drafts the release with SHA256SUMS. The
  release key never leaves your computer (BUILDING.md, "Releasing").
  Every action is pinned by commit.
- `licence-inventory.lock` is committed, read line by line (AutoValue
  annotations and kotlinx.serialization are Apache-2.0).
- Reproducible releases, as FFmpeg GUI's: the *Reproducible APK* workflow
  builds the APK in IzzyOnDroid's environment and has IzzyOnDroid's own
  builder (rbtlog) rebuild it from `.github/izzyondroid/`; only if the two
  are byte-identical is there a draft release. *Verify published release*
  repeats the check on the published, signed APK. The protocol library is
  built the same in any folder: `--remap-path-prefix` (Rust) and
  `-ffile-prefix-map` (C) write the folders of the sources and of cargo as
  `/src` and `/cargo`; Rust comes from `scripts/install-rust.sh`, pinned.
- Gradle's dependency verification lives in
  `scripts/gradle-verification-metadata.xml` (written by
  `scripts/write-gradle-verification.sh`) and is copied into `gradle/` only
  for the release build, with `--dependency-verification=strict`: Android
  Studio no longer meets it, and nothing is trusted by name.
- `./gradlew build` passes lint again: O_CLOEXEC (OsConstants has it from
  API 27) is the system's constant from API 27 and its value, 02000000,
  the same on every ABI, before; the cutout mode is set from Android 9;
  promoted notifications are asked for from Android 16 QPR2 (API 36.1,
  `SDK_INT_FULL`); `dispatchKeyEvent` notes lint's false positive on
  androidx' @RestrictTo override. Warnings: the playout queue reads its
  ends without nullable calls (core, as on the desktop), the keyboard is
  shown without the deprecated SHOW_IMPLICIT.
- SECURITY.md, BUILDING.md.
- versionName is 1.0.0.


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

### Watching a PC in One each

- A PC (Linux, KDE Plasma) in One each gives every device that watches a
  screen of its own and sends them all in one picture, side by side
  (no change of the protocol, DEVIATIONS 6). This device recognises the row
  by its shape (`core/MosaicView`, shared with the desktop) and shows only
  its own screen: the stage glides into it, and the rest stays black.
- Until the shape of the picture has stayed the same for 1.2 s the own
  screen may still be on its way: "Getting your screen ready", a Material 3
  Expressive shape that breathes between a cookie and a soft burst and
  turns, a ring that spreads, three dots (all slowed by calm motion).
- A chip says which screen is shown ("Your screen, 2 of 3") for 6 s; the
  chip, and a button of the bar, open the overview: the stage zooms out to
  the whole row, every screen framed and numbered, the own one marked "This
  device"; a tap glides into that one, Show all keeps the whole picture
  (remembered for that row of that PC), Back or the back gesture closes it.
- The zoom of the stage works inside the own screen (StageZoom measures
  from the part shown); every position on the picture is still a position
  on the whole picture of CONFIG.
- Sharp from the first session: a session asks for a picture up to 4096
  wide (within the widest the H.264 decoder of this device takes; before,
  the longest side of this screen). The PC takes the smallest wish of all
  its viewers, so a row of two screens arrived at half its size and was
  blown up. A single screen wider than this one can now come larger (a 4K
  PC sends 4K).
- Kept per paired PC (`cells.<id>` in the preferences, a few numbers, no
  names): the largest row seen and the rows for which the whole picture
  was chosen. Forgotten with the pair and by Erase everything. Settings >
  Privacy now lists the preferences file too.

### Pairing with a QR code, sound when sharing, a quieter home

- Show a code shows the QR code of the window too (rounded modules on a
  light card, growing in with a spring). Receive > With a code > Scan opens
  the camera over the whole screen: a window that breathes where the code
  goes, a floating pill with the torch and Close; when a code is read the
  window turns into a check on a cookie shape, the phone confirms with a
  tap of the feel, and pairing starts with the text read (checked by the
  host like a typed code). The camera permission is asked the first time
  (with a clear screen and a way to ask again if it was refused); frames
  are looked at in memory, one at a time, and never kept; the camera is
  off as soon as the scanner closes. The code can always be typed.
- Pairing with a code (typed or scanned): no six digits to compare any
  more. In WFAS v3 only a PIN has digits to compare; with a code the code
  itself is the proof, and the side of the window is not given the digits
  at all, so the device that typed or scanned showed digits that could not
  be found on the other screen. Now it says to answer yes on the other
  device, and the question there says why there is nothing to compare.
- While connecting (looking for the device, or waiting for its yes) a card
  at the top of Receive says what is happening and has Stop: no need to
  wait for the attempt to give up.
- Sharing with sound: the speakers of this device go silent when a sharing
  with sound starts and come back when it stops (or at the next start
  after a crash), as WiFi Audio Streaming does; before, they were silenced
  only once the sound was being sent, so when it did not start they were
  never silenced. A new epoch of sound no longer gives the volume back.
  Under the numbers, a line says where the sound is, in plain words: ready,
  being sent, or why not (no permission, Android 10 needed, the capture
  refused by Android, the sound not compressed).
- The splash follows Wallpaper colours: with them off, the next starts
  show the colours of the app (Android 13 and later; the system keeps the
  theme chosen). Android 12 cannot change it and keeps the wallpaper's.
  The background of that splash, and of the splash before Android 12, is
  the background of the app's own theme (colorScheme.background: #FBF8FF
  light, #0E1013 dark), no longer blue.
- The home says only what a person needs. The lines of the host (the
  keystore, the protocol) no longer show under the headline of Receive;
  the addresses of this device left the Send side; problems with starting
  a sharing are said in plain words. Everything technical is in Settings >
  Diagnostics > Events: newest last, selectable to copy, in memory only.

### The WFSS bundle builds on Windows

- `wfss/crates/wfas3-sys/build.rs` (bundle): the check of `wfas-v3/`
  against its manifest compared paths joined with `\` on Windows with
  the `/` of the manifest, so it always failed there. The paths are now
  written with `/` before the comparison (Windows only); nothing else of
  the bundle changes. `wfss.sha256` has the new hash of that file.
- `.gitattributes`: Git never changes the line endings of `wfss/` and
  `wfss.sha256`, which a clone on Windows did (core.autocrlf), failing
  checkWfssBundle.

### Watching: the code of the pair while the other device is asked

- While the person on the other device is asked, the card on the
  home shows the code of the pair, large: the question there shows the
  same code, so they can tell which device is asking.
- Technical log: when this device closes a session because a picture or sound
  datagram failed the checks of sections 24.5 and 25, a line says so (new
  notice 11 of the native host, `MEDIA_REFUSED`, local API only: nothing
  changes on the network). A "protocol error" without it comes from a
  record of the control channel.

### Sound in time on every device watching

- The sound received is always played in sync with the other devices
  watching the same sharing, so that two phones and a PC in one room do not
  echo each other. It follows the synchronised playback of WFAS v3 (section
  10.6) and the playout of WiFi Audio Streaming, inside the application:
  nothing new travels on the network (DEVIATIONS 7). New shared module
  `core/WfssPlayout.kt` (`SyncClock`, `Playout`, `PlayoutPlayer`,
  `SyncedSound`): late sound is dropped, early sound waits, small drifts
  are corrected by one sample in 2000, jumps glide over 2 ms. The sound
  delay of the settings is now the smallest delay of the sync.

### Sound sent: no crackles, less delay

- The capture instant of every AUDIO packet is now the instant its first
  sample was captured (section 25.1: the same clock as the video), worked
  out from the samples read (`SampleClock` in `core/WfssPlayout.kt`). Before
  it was the moment the packet left the encoder, which comes in bursts: the
  receivers in sync dropped or delayed the sound by 20-40 ms at a time,
  heard as crackles, and the sound drifted from the picture.
- Sound that waited more than 80 ms in the capture (the sending thread held
  up) is skipped down to 25 ms (`CaptureCatchUp`), instead of keeping that
  delay for the whole sharing. The positions keep a gap there.
- The Opus encoder of the device carries the sample position of every
  frame as its presentation time, so packets that come out late or two at
  once keep their place; a frame it does not take is a gap, never a shift.
- Receiving: the speakers are kept fed by at least the smallest buffer of the
  device (as WiFi Audio Streaming does), so devices with a large one no longer
  run dry between two blocks.

### A plainer home

- The state under the shape shows its icon and says it in plain words
  ("Ready", "Being watched"), no more pulsing dot and spaced capitals.
- Send reads "Sharing" while this screen is shared, instead of a beating dot.
- Section titles in normal case; the line above the name of the app is gone
  (the switch below already says Receive or Send).
- "Choose a device to watch" instead of "Ready when you are".

### Build

- `input/PadHaptics.kt`: the primitives of the vibrator are named at each
  check, so lint no longer stops the build (WrongConstant on
  `areAllPrimitivesSupported`).

### Licences and dependencies

- Added: AndroidX CameraX 1.5.0 (camera2, lifecycle, view) and Lifecycle
  Runtime Compose (Apache-2.0), ZXing core 3.5.3 (Apache-2.0); in the
  licences screen and THIRD_PARTY_NOTICES. New permission: `CAMERA`, asked
  only when the scanner opens; the camera is not required to install.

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
  WFAS v3 (Bionic has no `explicit_bzero`); One each, a convention of the
  two applications outside the specification.
