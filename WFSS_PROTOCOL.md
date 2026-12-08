# The protocol: WFSS and WFSS-control on WFAS v3

WiFi Screen Streaming speaks **WFSS** (the picture and the sound of a
screen) and **WFSS-control** (keyboard and mouse towards it), on **WFAS v3**
(pairing, the keys of each pair, the probes that find a paired device).
The Desktop and the Android application speak the same protocol and
interoperate.

## Where it is specified

Everything is in the bundle in [`wfss/`](wfss/), the publication of
7 December 2026, kept exactly as published:

| What | Where |
| ---- | ----- |
| The specification of WFSS and WFSS-control | `wfss/spec/WFSS_PROTOCOL.md` |
| WFAS v3 (draft 8) and its specification | `wfss/crates/wfas3-sys/wfas-v3/` (`WFAS_V3_PROTOCOL.md`) |
| The reference implementation (sans-IO state machines) | `wfss/crates/wfss-core`, `wfss/crates/wfss-wire`, `wfss/crates/wfas3-sys` |
| The test vectors | `wfss/vectors/WFSS_VECTORS.txt` |
| Licences | `wfss/LICENSE`, `wfss/THIRD_PARTY_NOTICES.md` |

`wfss.sha256` holds the SHA-256 of every file of the bundle. The build
refuses to go on if a file differs, is missing or was added
(`checkWfssBundle`): the bundle is never edited here. A new publication
replaces `wfss/` and `wfss.sha256` together.

As section 0.3 of the specification says, WFSS is **experimental**: its
formal models, a second implementation reproducing the vectors, and the
isolated decoder and encoder of the desktop are not finished. No release
build should rely on it until they are.

## How the applications run it

The bundle is sans-IO: its machines take events and return actions. The
Rust library [`native/wfss-host`](native/wfss-host/) is the runtime that
both applications share (the same sources in both repositories):

- **One host thread** calls every machine of the bundle and the library of
  WFAS v3 (section 5.1: "all calls into it are made by one thread"): the
  ingress of T, the outbound of R, the sessions, the media, the control,
  the writer of the archive.
- **Socket threads** only move bytes: TCP 14114 (the control channel, one
  listener per local address of T, one connection per session), UDP 14115
  (the media of every session of T, told apart by index), UDP 14114 (the
  probes and the pairing of WFAS v3).
- **A disk thread** writes the archive (section 6) as the writer of the
  bundle decides, with the temporary file, `fsync` and rename of section
  6.1; the archive is sealed with K_arch, which the application gives the
  host at start and never keeps.
- **A JNI surface** of seven functions (`WfssNative` in
  `core/WfssHost.kt`): start, stop, a command, a video frame, an audio
  packet, the next event, the raw clock. Commands and events are small
  binary messages whose format is `native/wfss-host/src/api.rs`, mirrored
  field for field by `core/WfssHost.kt`.

The application side gives the host the local network interfaces, what
this device can do (the native size of the screen, the frame rate, whether
there is sound, whether control is offered), the frames of its encoder,
the Opus packets of its sound, and the answers of the person; it shows
what the host says: the pairs, the pairing window, the questions, the
viewers, the frames to decode, the grant of control. Nothing of the
protocol is decided on the application side.

## Ports

| Flow | Transport | Port |
| ---- | --------- | ---- |
| Control channel (handshake, records, commands of control) | TCP | 14114 |
| Media (video, audio, returns) | UDP | 14115 |
| Probes and pairing of WFAS v3 | UDP | 14114 |

The ports are those of the specification (section 7.2), provisional until
they are asked from IANA. There is no mDNS and no announcement: a paired
device is found by probes that only the two devices of the pair can make,
and only a pairing window with a PIN sends a beacon, for its two minutes.

## Pairing, in the interface

- **With a code** (WFAS v3 13.2): the device that shows the window shows 52
  characters (and the text of a QR code, `WFAS3:...`); the other one types
  them. Only a device that holds the code can find the window.
- **With a PIN**: the device that shows the window shows eight digits and
  sends a beacon; the other one picks it among the devices near by (names
  declared, not verified), types the digits, and both compare six digits.
- **As a guest**: a pair kept in memory only, for one session, approved on
  T with the address and the declared name.

Each side gives the pair its own name and shows the code of the pair
(section 6.5), the same on both devices. On T every pair has a screen
permission (never, ask every time, always) and a control permission
(never, ask every time, without confirmation, section 28.1), with the
longest a grant lasts and the use while in use (section 6.5). This app, as
T, grants no control (section 34): its pairs keep the control permission
at never. As R it works with a computer that lets it in without
confirmation exactly as with any other: nothing changes on the wire, the
answer simply comes at once.

## What changed from the previous protocol

The applications no longer speak WFSS v1 with WSS pairing (X25519, J-PAKE,
port 5000, mDNS) nor WFAS v2 (unencrypted sound): the sound is the AUDIO of
WFSS, encrypted and authenticated with the picture, and WFAS v3 only pairs
and finds devices. The files of the previous protocol (the identity key and
the lists of paired devices) are erased at the first start: every device
pairs again.

## Deviations

What these applications do differently from the specification, and why,
is listed in [DEVIATIONS.md](DEVIATIONS.md).
