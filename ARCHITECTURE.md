# WiFi Screen Streaming Android - Architecture

The map of the application: modules, the interfaces between them, how the
data moves, and where every piece of data lives and for how long. A change
that moves a responsibility, adds an interface or touches what is stored
changes this file in the same commit.

The protocol is described in `WFSS_PROTOCOL.md`. WFAS v2 (the sound) is
used exactly as it is and is never modified.

## 1. Principles, in order of priority

1. **Privacy.** Screen, sound and input are transient: they pass through
   memory while a session runs, the buffers that held them are overwritten
   when they are let go, and they are never written anywhere. No log, no
   analytics, no Internet connection, no backup. The only things stored
   are the settings, the key of this device (sealed by the Android
   Keystore) and the lists of paired devices (section 6).
2. **Security.** Nobody gets in by default; every question names who asks
   and what a yes allows; a check that fails stops the connection and never
   downgrades it; everything from the network is bounded before use.
3. **Quality.** Low latency, adaptive picture, clean recovery.

## 2. Modules

Packages under `com.cuscus.wifiscreenstreaming`. Dependencies go one way:
`ui -> app -> media, input -> core`.

| Package | Responsibility |
| ------- | -------------- |
| `core` | WFSS v1, WSS crypto and pairing, WFAS v2. **Shared byte for byte with the desktop** (`src/main/kotlin/core` there), only the package line differs. Never edited here: changed on the desktop, checked there, copied here. |
| `media` | `AndroidMedia.kt`: codecs, decoder, speakers, Opus, playback capture. `CastSource.kt`: the screen encoder of the sharing. |
| `input` | touches, mouse and keys turned into input messages (`InputSender`, `PhysicalInput`, `KeySink`, `RemoteControl`). |
| (root) | the application layer: `MainActivity` (shell), `CastService` + `Cast` (sharing), `CastNotice` (its notifications, as Live Updates on Android 16), `Viewer` (watching), `Discovery` (mDNS), `Trust` (the stored files), `KeystoreVault` (the identity sealed by the Android Keystore), `AndroidLinks` (which interfaces count as the local network), `WifiAwake` (the Wi-Fi radio out of power save for the length of a session), `TechLog` (the technical log to logcat, off by default). |
| `ui` | Compose screens. Reads `HomeState`, acts through `HomeActions` / `StageActions`, keeps nothing. `HomeScreen` (the shell of the home: hero, Receive/Send switch, the two halves, the settings page over it), `Hero` (the state shape, the switch, the haptics of states that change by themselves), `Status` (every state: shape, icon, colour, motion), `ReceivePane`, `SendPane` (sharing, with its two questions), `ControlWarning` (said every time remote control is turned on), `Pairing` (the shared question dialog, PIN, code), `Refusal`, `Settings`, `Blocks` (cards, buttons, tiles, choices, code tiles), `Motion` (the Material 3 Expressive springs, and calm motion), `Haptics`, `Shapes`, `StageScreen`, `Licenses`. |

## 3. Interfaces

| Interface (core) | Implemented here by | Used by |
| ---------------- | ------------------- | ------- |
| `WfssVideoSource` | `ProjectionSource` | `WfssTransmitter` in `CastService` |
| `WfssAudioOutput` | `WfasOutput` (core) over `WfasServer` | `WfssTransmitter` |
| `WfasAudioSource` | `PlaybackAudioSource` | `WfasServer` |
| `WfasPayloadEncoder` | `CodecOpusEncoder` | `WfasServer` |
| `WfssVideoSink` | `SurfaceDecoder` | `WfssReceiver` in `Viewer` |
| `WfssAudioInput` | `WfasInput` (core) over `WfasClient` | `WfssReceiver` |
| `WfasAudioSink` | `AudioTrackSink` | `WfasClient` |
| `WfasPayloadDecoder` | `CodecOpusDecoder` | `WfasClient` |
| `Viewer.Ui` | `MainActivity` | `Viewer` |
| `WfssLinks` | `AndroidLinks` (Lan.PHYSICAL without mobile data and VPNs) | `LanListener`, `WfasServer`, `Lan.localAddresses` in `CastService` |
| `WssKeyVault` | `KeystoreVault` (AES-256-GCM key in the Keystore, StrongBox first) | `WssIdentity.loadOrCreate` in `Trust` |

## 4. Threads and lifecycle

- Sharing runs in `CastService`, a foreground service with a notification
  that cannot be dismissed, started only from a tap through Android's own
  consent dialog, never restarted by the system (`START_NOT_STICKY`), and
  stopped when the task is swiped away.
- One projection and one virtual display per consent; the virtual display
  draws into an encoder only while a session runs.
- The playback recorder exists only while a receiver is served (the WFAS
  server starts and stops it).
- `Viewer` owns one run per start (`Run` token), so a stopped run never
  takes a later start for its own.
- The decoder's output is released by its own thread, so a picture shows
  as soon as it is decoded.
- `MainActivity` sets `gone` in `onDestroy`: threads that finish later do
  not touch it, and only its own listener is removed from `Cast`.

## 5. Data flows

Sharing: `VirtualDisplay -> encoder surface -> ProjectionSource ->
WfssFrameSink -> WfssTransmitter (seal, pace) -> UDP to the session's
address`. Sound: `AudioRecord (playback capture) -> WfasServer -> UDP`.

Watching: `UDP -> WfssReceiver (open, reassemble) -> SurfaceDecoder ->
stage surface`. Sound: `WfasClient -> (Opus) -> AudioTrack`. Input:
`touch / keys -> InputSender -> WfssReceiver.send` (dropped unless the
transmitter granted control on a verified session).

Connecting: `Viewer` starts with an intent (paired, pair with a PIN,
watch unverified). A paired transmitter that answers with another key,
does not know this device, or asks to pair, is a `WssRefusal`: the
connection stops and `RefusalDialog` says why, with pairing again or
watching unverified as explicit choices. Outside a verified session only
PCM sound is asked for, and the stage says the sound is not encrypted.

## 6. Privacy: every piece of data

| Data | Where | Lifetime |
| ---- | ----- | -------- |
| settings | SharedPreferences `wss` | until changed or erased |
| key of this device | `files/wss/identity.key`, sealed ("WSSK" format) by an AES-256-GCM key of the Android Keystore that never leaves it | until erased (the Keystore key is deleted too) |
| paired receivers / transmitters | `files/wss/devices.tsv`, `transmitters.tsv` (key and name) | until removed or erased |
| transmitters found or typed | memory | the activity |
| screen, sound, input | memory, reused buffers, frames kept for resending (a fraction of a second) | one frame / packet; overwritten when let go |
| status line, statistics | memory | the session |
| PIN, verification code, keys | memory | the pairing / session, wiped |

Never stored: addresses of devices, logs, screenshots, recordings. Older
versions saved the addresses of PCs (`saved`, `servers.tsv`): both are
deleted on start, keys carried over without the address.
`allowBackup="false"` and both rule files exclude every domain from cloud
backup and device transfer.

On screen: the other device's picture and the pairing PIN are kept out of
screenshots, the recent apps and this device's own screen sharing
(`FLAG_SECURE`, `setRecentsScreenshotEnabled(false)`); touches are ignored
while another app's window covers this one.

## 7. Security boundaries

- Listening only on the IPv4 addresses of Wi-Fi, Ethernet, USB tethering
  and the hotspot, one socket per address (`LanListener` with
  `AndroidLinks`): never mobile data, VPNs, loopback, IPv6 or the wildcard.
  The WFAS v2 server keeps its socket as the protocol has it and drops
  every datagram that is not from the same subnet of an allowed interface
  (nothing changes on the wire). Connecting only to numeric local
  addresses, with `Proxy.NO_PROXY`; names are never resolved.
- Technical log (`WfssLog` in core, `TechLog` here): off unless turned on
  in the settings; then only to logcat (`adb logcat -s WFSS`), never to a
  file. Counts, timings, codec names and states; never picture, sound,
  keys, PINs or codes.
- Openings (`WfssOpenings` in core): at most 16 at once, 2 per address,
  each under a deadline from the first byte; when all are taken, the oldest
  one that had 3 s and only waits for a machine gives its place.
- Who may watch: paired devices; others as the settings say (never / ask
  / always), never while a PIN is shown; a paired device pre-empts an
  unpaired viewer; one question at a time, a growing pause after each no.
- A "Let it watch" button on the notification requires the device to be
  unlocked (Android 12+); below that only the app can say yes.
- Nobody can control this device: the sharing never accepts input.
- Every name from the network is cleaned (`WssText.clean`) before it is
  shown.

## 8. Maintaining

- `core` is changed on the desktop only, checked with its self-checks,
  and copied here.
- A new stored file is a privacy change: `Trust.stored()`, the privacy
  section of the settings and section 6 here.
- Dependencies: only Google's Maven (its own groups) and Maven Central; no
  toolchain download (no foojay, `auto-download=false`). After any version
  change, regenerate `gradle/verification-metadata.xml` and read the diff
  (README). A new library also goes into `THIRD_PARTY_NOTICES.md` and the
  licences screen (`ui/Licenses.kt`).
