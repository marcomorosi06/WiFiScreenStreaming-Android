# WiFi Screen Streaming Android - Architecture

The map of the application: modules, the interfaces between them, how the
data moves, and where every piece of data lives and for how long. A change
that moves a responsibility, adds an interface or touches what is stored
changes this file in the same commit.

The protocol is WFSS and WFSS-control on WFAS v3, from the bundle in
`wfss/` (used unmodified): see `WFSS_PROTOCOL.md`, and `DEVIATIONS.md` for
what this application does differently from the specification.

## 1. Principles, in order of priority

1. **Privacy.** Screen, sound and input are transient: they pass through
   memory while a session runs, the buffers that held them are overwritten
   when they are let go, and they are never written anywhere. No log, no
   analytics, no Internet connection, no backup. The only things stored
   are the settings and the archive of WFSS (the pairs), encrypted with a
   key wrapped by the Android Keystore (section 6).
2. **Security.** Nobody gets in by default; every question names who asks
   and what a yes allows; the protocol decides in the native host, never
   in the interface; everything from the network is bounded before use.
3. **Quality.** Low latency, adaptive picture, clean recovery.

## 2. Modules

Packages under `com.cuscus.wifiscreenstreaming`, and the native library.
Dependencies go one way: `ui -> app -> media, input -> core -> native`.

| Module | Responsibility |
| ------ | -------------- |
| `wfss/` | the published bundle: specification, `wfss-core`, `wfss-wire`, `wfas3-sys` (WFAS v3). Never edited: checked against `wfss.sha256` by `checkWfssBundle`. |
| `native/wfss-host` | the runtime of the bundle (Rust): one host thread that calls every machine, socket threads, the disk thread of the archive, the JNI surface. **The same sources as the desktop**, changed there and copied here. Built by `buildWfssHost` with cargo and the NDK into `libwfss_host.so`. |
| `core` | `WfssHost.kt` (the only door to the native host: commands and events, mirrored from `api.rs`), `WfssMedia.kt` (the seams of picture and sound), `WfssInput.kt` (input messages, HID usages), `WfssLan.kt` (what "local network" means), `WfssLog.kt` (the technical log), `WfssMosaic.kt` (`MosaicView`: a row of screens of One each, the own cell, the part shown; DEVIATIONS 6), `WfssPlayout.kt` (sound in time on every device watching: `SyncClock`, `Playout`, `PlayoutPlayer`, `SyncedSound`; DEVIATIONS 7). **Shared byte for byte with the desktop** (`src/main/kotlin/core` there), only the package line differs. |
| `media` | `AndroidMedia.kt`: codecs, `SurfaceDecoder`, `AudioTrackSink`, Opus with MediaCodec, playback capture, `AnnexB`. `CastSource.kt`: `ProjectionSource`, the screen encoder at the exact size the host chose. |
| `input` | touches, mouse and keys turned into input messages: `Trackpad` (the gestures of the touch surface: pointer kept here and sent as MOUSE_ABS, taps of one to three fingers, tap and drag, hold to drag, smooth scrolling with inertia, pinch, gestures of three and four fingers), `PadSettings`, `PadHaptics` (the feel), `StageZoom` (the zoom of the picture on this device, measured from the part shown: the whole picture or the own cell of One each), `InputSender` (the queue: motion merged, at most one every 8 ms), `PhysicalInput`, `KeySink`, `RemoteControl` (attach and detach with the grant, a captured mouse, the row of keys). |
| (root) | the application layer: `Protocol` (the host of the process, its state for the screens, the network interfaces), `ArchiveKey` (K_arch wrapped by the Keystore, section 6.2), `CastService` + `Cast` (this device as T), `CastNotice` (its notifications, as Live Updates on Android 16), `Viewer` (this device as R), `MainActivity` (shell), `AndroidLinks` (which interfaces count as the local network), `WifiAwake`, `TechLog`, `CellMemory` (One each: per paired PC, the largest row seen and the rows shown whole; the width asked for, up to 4096 within the decoder). |
| `ui` | Compose screens. Reads `HomeState`, acts through `HomeActions` / `StageActions`, keeps nothing. `HomeScreen`, `Hero`, `Status`, `ReceivePane` (the paired devices, the two ways of pairing), `SendPane` (sharing: viewers, pairing window, paused requests), `Pairing` (the questions of the host and the dialogs of pairing), `ControlWarning`, `Settings` (with the paired devices and their permissions), `StageScreen` (the picture, control; in One each the own cell, the waiting animation, the chip and the overview of the row), `QrCode` (the QR code of a pairing window, and the scanner: CameraX and ZXing, frames in memory only), `Blocks`, `Motion`, `Haptics`, `Shapes`, `Licenses`. |

## 3. Interfaces

| Interface | Declared in | Implemented by | Used by |
| --------- | ----------- | -------------- | ------- |
| `WfssVideoSource` | core/WfssMedia | `ProjectionSource` | `CastService` |
| `WfssFrameSink` | core/WfssMedia | `CastService.sink` | `ProjectionSource` |
| `WfssAudioCapture` | core/WfssMedia | `PlaybackAudioSource` | `CastService.AudioPump` |
| `WfssOpusEncoder` | core/WfssMedia | `CodecOpusEncoder` | `CastService.AudioPump` |
| `WfssVideoSink` | core/WfssMedia | `SurfaceDecoder` | `Viewer` |
| `WfssOpusDecoder` | core/WfssMedia | `CodecOpusDecoder` | `Viewer` |
| `WfssSpeaker` | core/WfssMedia | `AudioTrackSink` | `Viewer` |
| `WfssLinks` | core/WfssLan | `AndroidLinks` (Lan.PHYSICAL without mobile data and VPNs) | `Protocol.refreshLinks` |
| `ProtocolTx` | Protocol | `CastService` | `Protocol` (encoder, keyframes, bitrate, audio epochs) |
| `ProtocolRx` | Protocol | `Viewer` | `Protocol` (watch states, frames, audio, control) |
| `Viewer.Ui` | Viewer | `MainActivity` | `Viewer` |

## 4. Threads and lifecycle

- **The host** starts once per process (`Protocol.start`), from the
  activity or the sharing service, on the archive in
  `getNoBackupFilesDir()` with K_arch from `ArchiveKey`; the array of the
  key is erased as soon as the host has it. Its own threads
  (`wfss-host`, `wfss-listen`, `wfss-udp`, `wfss-conn-*`, `wfss-disk`) are
  described in `native/wfss-host`. Its events are read by `wfss-events`
  and handed out by `Protocol`: pictures and sound straight to the side
  that uses them, everything else into the state the screens copy on the
  main thread.
- Sharing runs in `CastService`, a foreground service with a notification
  that cannot be dismissed, started only from a tap through Android's own
  consent dialog, never restarted by the system (`START_NOT_STICKY`), and
  stopped when the task is swiped away. While it runs it holds a multicast
  lock, so that the probes of WFAS v3 (broadcast datagrams) arrive.
- One projection and one virtual display per consent; the virtual display
  draws into an encoder only while the host wants pictures (an `Encoder`
  event with `on`), at the size of the configuration in force.
- The playback recorder exists only while an audio epoch is open
  (`AudioEncoder` with `on`).
- `Viewer` watches one pair at a time; the decoder's output is released
  by its own thread, so a picture shows as soon as it is decoded.
- `MainActivity` sets `gone` in `onDestroy`: threads that finish later do
  not touch it, and only its own listeners are removed.

## 5. Data flows

Sharing (T): `VirtualDisplay -> encoder surface -> ProjectionSource ->
WfssFrameSink -> WfssHost.video (configuration, keyframe flag, capture
instant) -> native host: fragments, seals, paces -> UDP 14115`. Sound:
`AudioRecord (playback capture) -> PcmFramer -> CodecOpusEncoder (CBR) ->
WfssHost.audio -> native host (padded to the size of AUDIO, sealed)`.

Watching (R): `native host: probes of WFAS v3, handshake, session, media,
checks before the decoder -> VideoFrame / AudioFrame events -> Viewer ->
SurfaceDecoder -> stage surface; CodecOpusDecoder -> AudioTrack`. Input,
only while CONTROL_STATE is 1: `touch / keys -> InputSender -> Viewer.input
-> WfssHost.input (HID usages, MOUSE_ABS 0..65535, scroll in 1/120)`.

Pairing: as T, `Protocol.openPairing` opens the window of WFAS v3 (a code
or a PIN); as R, `pairWithCode` or `pairWithPin` (with a beacon picked
among those heard), then the six digits to compare. The questions of the
host (a paired device asks to watch, a guest, a pairing) are shown by
`QuestionDialog` over every screen, and as a notification with Refuse
while sharing.

## 6. Privacy: every piece of data

| Data | Where | Lifetime |
| ---- | ----- | -------- |
| settings | SharedPreferences `wss` (also `controlByItself`: ask for control by itself) | until changed or erased |
| One each: per paired PC (`cells.<id of the pair>`), the largest row of screens seen and the rows shown whole; a few numbers, no names | SharedPreferences `wss` | until the pair is removed, or everything is erased |
| frames of the camera, while the scanner of a pairing code is open | memory, one frame at a time, wiped after each look | until the next frame; the camera is off when the scanner closes |
| the events of this run (Settings > Diagnostics) | memory | until the app closes |
| the screens of the other devices of a row (One each) | the decoder's surface: received with the own one, never drawn unless the person shows the whole picture | one frame |
| the media volume before the sound was sent (`mutedMediaVolume`) | SharedPreferences `wss` | only while the sound of this device is sent; given back and deleted when it stops, or at the next start after a crash |
| the archive of WFSS (pairs: keys, chains, permissions, names given here) | `no_backup/archive`, sealed with K_arch (section 6.3) | until a pair is removed or everything is erased |
| K_arch | `no_backup/archive.key`, wrapped by an AES-256-GCM key of the Android Keystore (alias `wfss-archive-wrap`, StrongBox where the device has it) | until erased (the Keystore key is deleted too) |
| the lock of the archive | `no_backup/archive.lock` (empty) | kept |
| guest pairs | memory of the host | one session |
| devices that show a PIN | memory | while the dialog of the PIN is open |
| screen, sound, input | memory, reused buffers | one frame / packet; overwritten when let go |
| codes, PINs, the six digits, session keys | memory | the pairing / session, erased |

Never stored: addresses of devices, logs, screenshots, recordings.
The files of the previous protocol (`files/wss/identity.key`,
`devices.tsv`, `transmitters.tsv`, the Keystore key `wss-identity-wrap`)
and its settings are erased at the first start of this version.
`allowBackup="false"` and both rule files exclude every domain from cloud
backup and device transfer.

On screen: the other device's picture, the code and the PIN of a pairing
window, the six digits and every question are kept out of screenshots, the
recent apps and this device's own screen sharing (`FLAG_SECURE`,
`setRecentsScreenshotEnabled(false)`); touches are ignored while another
app's window covers this one.

## 7. Security boundaries

- The protocol is decided in the native host only: who may watch, the
  pairs, the keys, every check of a frame before the decoder. The
  interface shows what the host says and passes on the answers of the
  person, each to the question it was shown for, never within a second of
  its appearance.
- The host gets only the IPv4 addresses of Wi-Fi, Ethernet, USB tethering
  and the hotspot (`AndroidLinks`): never mobile data, VPNs or loopback.
- Nobody can control this device: control is never offered as T, and a
  question of control is answered no.
- Technical log (`WfssLog` in core, `TechLog` here): off unless turned on
  in the settings; then only to logcat (`adb logcat -s WFSS`), never to a
  file. Counts, timings, codec names and states; never picture, sound,
  keys, codes or PINs.

## 8. Maintaining

- `core` and `native/wfss-host` are changed on the desktop only, tested
  there (`cargo test`, the network namespace test), and copied here.
- `wfss/` is replaced only by a new publication of the bundle, together
  with `wfss.sha256` and the two `WFSS-*.txt` licence copies.
- A new stored file is a privacy change: `Protocol.storedFiles`, the
  privacy section of the settings and section 6 here.
- Dependencies: only Google's Maven (its own groups) and Maven Central; no
  toolchain download (no foojay, `auto-download=false`); the Rust crates
  only as `native/wfss-host/Cargo.lock` pins them. After any version
  change, regenerate `gradle/verification-metadata.xml` and read the diff
  (README). A new library also goes into `THIRD_PARTY_NOTICES.md` and the
  licences screen (`ui/Licenses.kt`).
