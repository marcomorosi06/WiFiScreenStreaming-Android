# WFSS v1 as implemented

This is the wire format the two applications speak, written from the code.
Where the code had to decide something the specification left open, or
moved away from a starting value after testing, it is listed under
"Decisions taken in the code" at the end.

All numbers are big-endian.

WFAS v2 is not described here because nothing in it changed: header, control
messages, beacon, timings and version are the ones of `WFAS_PROTOCOL.md`.
The only thing two WiFi Screen Streaming applications add is an agreement,
made on their own control channel, that the WFAS payload carries Opus.

## 1. Roles and flows

The transmitter captures, encodes, listens on TCP and announces itself with
mDNS (`_wfss._tcp`, TXT `wfss=1` and `name=<device name>`). The receiver
connects, decodes and may send input. Every application implements both.

| Flow    | Transport     | Port                                 |
| ------- | ------------- | ------------------------------------ |
| Control | TCP           | 5000 by default                      |
| Media   | UDP           | chosen by the transmitter, in MEDIA  |
| Audio   | UDP, WFAS v2  | the WFAS port, announced in AUDIO    |

Both applications only accept and only open connections whose other end is
an address of the local network: 10/8, 172.16/12, 192.168/16, 169.254/16,
127/8, fe80::/10, fc00::/7, ::1. The control port is opened on the local
addresses of the device only, never on the wildcard: on a public address it
does not even answer. Addresses are parsed as literals; a name is never
resolved.

## 2. Control channel

### 2.1 Opening

1. The transmitter writes 8 bytes: magic `0x57535334`, version `u16` = 1,
   reserved `u16` = 0. The receiver answers with its own 8 bytes. The lower
   version applies. A receiver that reads `0x57535333` reports that the
   transmitter speaks the old stream format.
2. The receiver sends the first handshake message, framed as `u32 length`
   then the message. Its first byte selects the opening:
   - `0x20`: the existing pairing handshake (X25519, J-PAKE with the PIN on
     first contact, Ed25519 signatures, short authentication string). The
     session is **verified**. A session between devices that already paired
     is byte for byte the existing one. On first contact, right after the
     J-PAKE rounds, three messages fix the six digit number together (see
     "Decisions"): client `0x13 | commitment (32)`, server `0x14 | nonce
     (32)`, client `0x15 | nonce (32)`; the commitment is
     `SHA-256("wss1 pair commit" | client nonce)`. Every handshake message
     has an exact length: a byte after the last field ends the handshake.
   - `0x23`: watch only, three messages, each of an exact length:
     - receiver: `0x23 | version u8 | 0 u8 | commitment (32)`
     - transmitter: `0x24 | version u8 | status u8 | X25519 public key (32) |
       name length u16 | name`; status 1 means it does not accept unpaired
       devices right now, and then the key is zero and the name empty
     - receiver: `0x25 | version u8 | X25519 public key (32) | nonce (16) |
       name length u16 | name`

     The commitment is `SHA-256("wfss1 watch commit" | the whole 0x25
     message)`; the transmitter refuses a third message that does not match
     it. Keys are derived like the handshake's, from the shared secret and
     the transcript of the three messages. The session is **unverified**:
     encrypted, but nobody proved an identity. Both sides show the same six
     digit code derived from the keys; because each side is bound to its key
     before it sees the other's, someone in the middle cannot pick keys that
     make the two codes match (one chance in a million per attempt).
3. From here every message travels in the existing secure channel:
   `u32 length` then ChaCha20-Poly1305 ciphertext, one key per direction.

### 2.2 Messages

A message is `type u8` followed by fields `id u8 | length u16 | value`.
Unknown types and unknown fields are ignored.

| Type            | Name     | Direction | Fields |
| --------------- | -------- | --------- | ------ |
| `0x01`-`0x09`, `0x7F` | input | R to T | unchanged |
| `0x20` | CAPS     | both   | `01` roles u8 (1 transmit, 2 receive) - `02` codecs u8 (bit 0 H.264, bit 1 H.265) - `03` max width u16, max height u16, max fps u16 (0 = no limit) - `04` features u16 - `05` max datagram u16 - `06` name |
| `0x21` | START    | R to T | `01` streams u8 (1 video, 2 audio, 4 input) |
| `0x22` | MEDIA    | T to R | `01` UDP port u16 - `02` session id u16 - `03` verified u8 - `04` datagram size u16 |
| `0x23` | CONFIG   | T to R | `01` configuration number u8 - `02` codec u8 - `03` width u16 - `04` height u16 - `05` rotation u8 - `06` nominal fps u16 - `07` parameter sets, Annex-B |
| `0x24` | STATE    | T to R | `01` video bitrate u32 - `02` fps u16 - `03` scale percent u8 - `04` width u16 - `05` height u16 - `06` flags u8 (1 starved, 2 paused) - `07` estimate u32 - `08` audio encoding u8 - `09` audio bitrate u32 - `0A` loss per thousand u16 - `0B` round trip in units of 100 us, u16 |
| `0x25` | PREFS    | both   | `01` profile u8 (1 reading, 2 frame rate, 3 smooth) - `02` scale - `03` fps - `04` bitrate, each 13 bytes: mode u8 (0 auto, 1 fixed), fixed u32, min u32, max u32 - `05` audio: mode u8 (0 auto, 1 PCM, 2 Opus), bitrate u32 |
| `0x26` | AUDIO    | T to R | `01` WFAS port u16 - `02` sample rate u32 - `03` channels u8 - `04` payload encoding u8 (0 PCM, 1 Opus) - `05` bitrate u32 - `06` last seq of the previous encoding u16 - `07` payload channels u8 |
| `0x27` | AUDIO_OK | R to T | `01` encoding u8 - `02` accepted u8 |
| `0x28` | CLOCK    | T to R | `01` video capture time u32 (us) - `02` WFAS sample position u32 |
| `0x2F` | BYE      | both   | `01` reason u8 (0 normal, 1 rekey, 2 busy, 3 refused, 4 error) - `02` text |

Feature bits: `0001` retransmission, `0002` parity (never set in v1),
`0004` media encryption, `0008` Opus in WFAS, `0010` input, `0020` audio,
`0040` video.

Order after the opening: CAPS both ways, START, PREFS from the receiver if
it has a request, MEDIA, PUNCH datagrams from the receiver until the
transmitter has seen one, then AUDIO, PREFS (the values in force), frames,
STATE and CLOCK once a second.

Input is only delivered when the session is verified, the transmitter
allows it and START asked for it. `0x09` (the receiver wants the picture or
not) is honoured on any session: with the picture not wanted the transmitter
stops capturing.

## 3. Media channel

Datagrams are at most 1200 bytes by default, negotiable from 576 to 1400.

### 3.1 Common header, 12 bytes, in clear

| Offset | Bytes | Field |
| ------ | ----- | ----- |
| 0  | 1 | magic `0x53` |
| 1  | 1 | version in the high nibble (1), type in the low one |
| 2  | 2 | session id |
| 4  | 4 | packet number, per direction, shared by all types |
| 8  | 4 | send time, microseconds, wraps |

Types: 1 VIDEO, 2 PARITY (reserved), 3 REPORT, 4 NACK, 5 RECOVER, 6 PROBE,
7 PUNCH.

### 3.2 Sealing

Everything after the header is sealed with ChaCha20-Poly1305. The nonce is a
4 byte prefix followed by the packet number as 8 bytes. The 12 byte header
is the associated data. The tag adds 16 bytes; a PUNCH is header plus tag.

Keys: `HKDF-SHA256(exporter, salt = session id as 2 bytes, info)` with info
`wfss1 media t2r key`, `wfss1 media t2r nonce`, `wfss1 media r2t key`,
`wfss1 media r2t nonce`. The exporter is
`HKDF(shared secret, transcript, "wfss1 exporter")`, derived next to the keys
of the control channel in both openings.

The receiver of a direction keeps a 1024 packet anti-replay window. The
transmitter ends the session with BYE reason 1 before its packet number
reaches `0xFFF00000`; the receiver then connects again.

Datagrams are only accepted from the address of the TCP peer.

### 3.3 VIDEO body

| Offset | Bytes | Field |
| ------ | ----- | ----- |
| 0  | 1 | configuration number |
| 1  | 1 | flags: `01` keyframe, `02` descriptor and parameter sets, `04` discardable, `08` retransmission, `10` intra-refresh (never set) |
| 2  | 4 | frame number |
| 6  | 2 | fragment index |
| 8  | 2 | fragment count |
| 10 | 4 | capture time, microseconds, same clock as the send time |
| 14 | n | a consecutive slice of the frame |

Every fragment but the last carries exactly `datagram - 42` bytes (1158 at
1200). A keyframe starts with the 6 byte descriptor (codec u8, rotation u8,
width u16, height u16), then the parameter sets, then the frame, all in
Annex-B.

### 3.4 REPORT body, 26 bytes, every 50 ms

highest packet number u32, received u16, lost u16, bytes u32, interval ms
u16, queue delay in 100 us u16, echo of the send time of the last packet
u32, hold between that arrival and this report in 100 us u16, last complete
frame u32.

### 3.5 NACK body

configuration u8, entries u8, then per entry: frame u32, first fragment u16,
count u16 (`0xFFFF` = to the end of what was sent).
A NACK holds at most `(D - 30) / 8` entries (146 with D = 1200), so it
never exceeds the agreed datagram size; more holes go in the NACKs that
follow, in the same order.

### 3.6 RECOVER body, 6 bytes

configuration u8, reason u8 (1 lost, 2 decoder, 3 start), last good frame
u32.

## 4. Audio

A WFAS v2 unicast server on the transmitter, a WFAS v2 client on the
receiver. The payload is PCM unless both declared Opus in CAPS, the
receiver answered AUDIO_OK, the stream is 48 kHz and the WFAS client served
is the receiver of the session. Every HELLO puts the payload back to PCM.

Switching: the transmitter sends only WFAS silence frames, sends AUDIO with
the new encoding and the last seq of the old one, waits for AUDIO_OK, then
resumes. The receiver drops audio packets up to that seq. One Opus packet
of 20 ms per WFAS packet; the sample position advances by 960.

## 5. Decisions taken in the code

Protocol:

- **Watch only opening**: messages `0x23`/`0x24`/`0x25` as above. The
  specification only said "an ephemeral key exchange". A plain exchange of
  two keys let someone in the middle try keys until the two six digit codes
  matched (about a million tries, a second of computing); the commitment
  takes that away.
- **Pairing number**: the same weakness existed in the pairing handshake for
  someone in the middle who knew the PIN (for example from seeing it on a
  shared screen): the side that speaks last could vary its last message
  until the numbers matched. The three messages `0x13`/`0x14`/`0x15` after
  the J-PAKE rounds close it. They only exist on first contact; a session
  between paired devices is unchanged. While a pairing PIN is on the screen
  of a transmitter, no unpaired device is allowed to watch it.
- **Deadlines**: an opening must be over within 30 s of machine time (the
  time a person spends comparing numbers does not count), and a session
  must be open within 30 s of the first CAPS: a peer cannot hold a place by
  sending one byte every few seconds.
- **PREFS, STATE, AUDIO field layouts** are the ones in the table.
- **STATE round trip** travels in units of 100 microseconds: in milliseconds
  it rounded to zero on a wired network and the receiver stopped asking for
  retransmissions.
- **Recovery is always a keyframe**. Flag `10` is understood by receivers
  and never set by these transmitters.
- **Default profile**: Smooth, as the specification proposed.

Loss recovery and congestion control (all local behaviour, nothing on the
wire):

- The delay threshold is three times 1.4826 x the median absolute deviation
  of the queue delay over 10 s, 20 ms at least. A plain standard deviation
  was inflated by the congestion it was meant to detect.
- A probe that fails doubles the wait before the next one, up to 16 s.
- When no report arrives the target is halved once, not at every tick, and
  the picture pauses at 2 s.
- Losses counted across a silence are not treated as congestion.
- A keyframe may wait up to three round trips plus 50 ms for its missing
  pieces, capped at 1.5 s, instead of the budget of an ordinary frame.
- After a keyframe request the next one waits 500 ms, backing off to 2 s
  when requests keep coming and the last keyframe did not get through (the
  last good frame of the RECOVER is older than it). A RECOVER after a
  keyframe that arrived is a new loss and is answered at the 500 ms pace.
- Frames that wait in the transmitter's own queue for more than 50 ms over
  three ticks in a row, outside a keyframe, lower the estimate to 85% of
  what the transmitter managed to send: that delay is invisible to the
  receiver's reports.
- In the profiles that freeze on a loss (reading, smooth) an ordinary
  frame waits for its missing pieces at least two round trips plus 15 ms
  (at most 200 ms), so one NACK can be answered before a keyframe is asked.
- The pieces after the last arrival of the newest frame count as lost once
  it stayed quiet for a frame interval (10 to 40 ms), even when no newer
  frame came: on a still screen the next frame may be far away. The newest
  frame waits that much longer before it is given up.
- A transmitter never drops queued frames while a keyframe is on the wire;
  afterwards they may wait twice the time the keyframe took (at most 1.2 s)
  before the queue is given up.
- During the start-up doubling only the bitrate follows the estimate;
  resolution, frame rate and audio encoding wait for it to settle.

Limits a receiver enforces on what a transmitter may announce: 8192
fragments per frame, 256 frames and 64 MB of incomplete frames, 64 MB of
frames waiting for the decoder, pictures of at most 8192 x 8192 and 36
million pixels, sound between 8 and 192 kHz with 1 to 8 channels.

Limits a transmitter enforces on what a receiver may ask: retransmissions
have a budget of their own (half the estimate, at least 500 kbps, bursts of
64 datagrams), the same fragment is not sent again within half a round
trip, at most 8 REPORTs are read per 100 ms, at most 1024 NACK entries wait,
PREFS are applied at most every 500 ms, keyframes at most every 0.5 to 2 s.
The media port is fixed by the first datagram that authenticates.

Who gets in (application policy, not protocol):

- A device that never paired can watch only as the transmitter's setting
  says: after a yes from the person there, every time (the default), never,
  or always.
- The WFAS server answers `WFAS_BUSY`, a standard WFAS message, to every
  client that is not the receiver of a running session that asked for the
  sound, unless the person opened it to WiFi Audio Streaming clients. WFAS
  v2 without a key has no authentication and no encryption: the sound is
  not encrypted on the network, and this is the one stream of a session
  that is not.
- The sound is captured only while a WFAS client is being served: with no
  listener nothing is read from the device.
- A paired device that connects while an unpaired one is watching takes its
  place. Answers to a question on screen (pairing, watching) count only for
  the question they were given to, and no answer within the time is a no.
