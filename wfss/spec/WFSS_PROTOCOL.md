# WFSS and WFSS-control: protocol specification

Version 1, draft. Status: experimental, not for release (section 0.3).

SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

## 0. About this document

### 0.1 Scope

WFSS shares the screen of a device, T, with paired devices on the same
local network, R, together with its audio; WFSS-control lets an R command
the desktop of T, with a yes of the person on T for every grant unless
that person chose, on T, control without confirmation for that pair
(section 28.1). Both run
on WFAS v3 (its specification, draft 8), which gives the pairing, the keys
of a pair, the entry keys, the probes and the cryptographic primitives.
This document specifies, byte by byte, everything WFSS adds:

| Part | Sections |
| --- | --- |
| 1 | conventions, clocks, primitives, keys of a pair, use of the WFAS v3 library, stored state and archive, network, handshake messages, Noise, session keys, psk chains |
| 2 | ingress of T, Hello counters, order of the checks on T, caps of the entry, read-only handshakes and the alarm on T, R |
| 3 | control channel: records, frames, echo, origins of the clocks, rekey |
| 4 | media channel: unicast datagrams, VIDEO, AUDIO and the returns of R, several viewers, multicast |
| 5 | WFSS-control: grant, epoch, when control is granted, how long it lasts, commands, rules on T and on R |
| 6 | the isolated decoder and encoder of the desktop |
| 7 | supported desktops, what this specification does not promise, consent questions and texts, test vectors |

Appendix A freezes the text of the hfs draft that the Noise pattern uses,
Appendix B lists the sizes of part 1, Appendices C to F the constants of
parts 2 to 5. MUST, MUST NOT and their kin mean what they mean in RFC 2119;
every rule written in the present tense binds as a MUST.

### 0.2 Principles

- The principles of WFAS v3 hold: one suite, no option that weakens, one
  canonical format, fail closed, work proportional to what the other side
  has proved, never an answer larger than the request to whoever has not
  yet proved anything.
- **No fallback.** No compatibility mode with an older format: whoever is
  in the middle cannot push the two sides towards a weaker one.
- **Local network only** (section 7.1), addresses only as literals.
  **Wayland only** on the desktop: capture and commands only through the
  portals ScreenCast and RemoteDesktop.
- **Third-party C code out of the process of the keys.** No byte that came
  from the network reaches third-party C code in the process that holds
  keys, chains and sockets, with one exception: the cryptographic
  primitives that WFAS v3 includes unmodified, pinned by version and
  SHA-256. Decoders and encoders run in isolated processes (sections 36
  and 37).
- **No logs, no traces.** On disk only pairs and settings (section 6).
  Keys, the secrets of guests and the activity of the control are kept in
  locked memory (`mlock`), the process makes no dumps
  (`PR_SET_DUMPABLE` 0, `RLIMIT_CORE` 0, `MADV_DONTDUMP` on the memory with
  secrets), and every key is erased as soon as it is not needed. These
  measures protect from the capture of the memory from outside, not from
  code running inside the process (section 39).
- **No programs started**, with one exception: on the desktop the app
  starts copies of its own binary as the isolated decoder and encoder
  (sections 36 and 37), never another program, shell or interpreter.
- Every comparison of MACs, tags, commitments, fingerprints and keys is
  constant time (section 1).

### 0.3 Status and conditions of release

WFSS is experimental. Its security depends on work that is not finished,
and no release build uses it until all of these hold:

1. **Formal models, written, run and passed.** A symbolic model (ProVerif
   or Tamarin) of the handshake, with both orders of `e1` (section 9.1), and
   of the rekey, together with WFAS v3, with
   an active attacker on the network: secrecy of the session keys if
   either X25519 or ML-KEM holds, mutual authentication, hidden identity
   (an active attacker cannot tell a session of one pair from one of
   another, nor link two connections of the same pair), a Refuse or an
   error of a chain only from whoever has the secrets of the pair, the
   bindings of the Init (sections 8.5 and 8.6), the secrecy of the keys of
   a rekey, the chain, and the separation from WFAS v3 with the same
   static keys and K_fix. State models (TLA+) of the psk chain with
   crashes, losses, rollbacks and copied keys, of the writes of the
   archive, of the epoch of the grant, of the ingress of T, of the records,
   of the group, of the values of the encoder, of the audio epochs, of the
   consent of the media, of the timing of the rekey, of the guests and of
   the questions.
2. **Implementations that follow them.** The state machines of an
   implementation follow the models transition by transition, and traces
   made by the models run as its tests. A second implementation, written
   from this document alone, reproduces the test vectors of section 41
   byte for byte.
3. **The desktop.** The decoder and the encoder run isolated as sections
   36 and 37 require, with the tests of sections 36.11 and 37.5 passing on
   every thread of the child and on every kernel of the matrix; control is
   offered only on the desktops proved in the laboratory (section 38).

None of the three holds in full yet.

## 1. Conventions

- All integers are unsigned, fixed width, big-endian: `u8`, `u16`, `u32`,
  `u64`; `i16` is two's complement, big-endian. Offsets count from 0.
- `a || b` is concatenation. `x[i..j]` is bytes i (inclusive) to j
  (exclusive) of x. `u64(n)` is n in 8 bytes.
- R is the device that watches and may control; T the device that shares its
  screen. R always opens the connection.
- Every message has an exact length for its type. There are no length fields
  except where this document writes one.
- Every comparison of MACs, tags, commitments, fingerprints and keys is
  constant time: one function, which compares every byte and returns one
  boolean; the code branches only on that boolean.
- An all-zero output of X25519 aborts the operation that computed it.
- In the chain record (section 11.1) an all-zero field means "none". A
  derived psk (`wfss1 psk next`) or fingerprint (`wfss1 last`) that is all
  zero is therefore a failure of the handshake that derived it: the side
  that computes it closes the connection without writing (probability
  2^-128 for an honest pair).
- Labels are ASCII, written between back quotes, without quotes or a final
  NUL.
- "Close silently" means: close without any answer, at the instant that the
  rules of part 2 fix. "BYE n" is the BYE frame of the control channel with
  reason n (part 3).

## 2. Clocks

- **Raw clock.** The rates, allowances, echo and handshake times, on T
  (arrival instants, Challenge, closings, deadlines, pause of the chain and
  opening pauses, twin window, the caps every 2 s) and on R (waits between
  attempts, deadlines), are counted on `CLOCK_MONOTONIC_RAW`. Linux cannot
  sleep on that clock: a thread sleeps on `CLOCK_MONOTONIC`, reads
  `CLOCK_MONOTONIC_RAW` on waking, and sleeps again until the instant has
  come; it never acts before it.
- **Boot clock.** The durations meant for people are counted on
  `CLOCK_BOOTTIME`, which also counts suspended time: the 30 and 10 minutes
  of a grant, the 30 s of a suspension of the echo, the 30 s of a question,
  the 60 s and the 10 minutes after a no, the 120 s of a guest, the 10
  minutes of the group key, and the 60 s windows of the alarms of T.
- **WFAS v3.** The library gets `CLOCK_BOOTTIME` in microseconds
  (`wfas3_set_time`), as WFAS v3 section 1 requires.
- **Suspension.** On the desktop T takes a logind inhibitor of type delay
  and listens to `PrepareForSleep`: before the system sleeps, T ends every
  grant (CONTROL_STATE 5), closes the portal sessions and closes the WFSS
  sessions with BYE 0; R closes its own. On resume, handshake times on the
  raw clock are taken as expired.
- **Kernel instants.** The arrival of a message on T is the instant at which
  the kernel received its last byte, read with `SO_TIMESTAMPNS` and moved
  from `CLOCK_REALTIME` to `CLOCK_MONOTONIC_RAW` by subtracting its age; a
  negative age, or one measured while `CLOCK_REALTIME` jumped, counts as 0
  (part 2).

## 3. Primitives

One suite, no negotiation. WFSS uses the primitives of WFAS v3 (WFAS v3
sections 2 and 17): the same third-party files, pinned by version and SHA-256
in `third_party/MANIFEST.sha256` of WFAS v3, through its glue header
`wfas_tp.h`. No other implementation of these primitives is linked.

### 3.1 Functions

| Use | Definition | Call |
| --- | --- | --- |
| Hash | SHA-256 | `wfas_tp_sha256` |
| MAC | HMAC-SHA256; `MAC16(k, m)` and `MAC8(k, m)` are its first 16 and 8 bytes | `wfas_tp_hmac_sha256` |
| HKDF | HKDF-SHA256, RFC 5869 | `wfas_tp_hkdf_extract`, `wfas_tp_hkdf_expand` |
| DH | X25519, RFC 7748; an all-zero output aborts | `wfas_tp_x25519`, `wfas_tp_x25519_public` (ephemeral keys); the static key only through the library (section 5) |
| KEM | ML-KEM-768, FIPS 203: encapsulation key 1184, ciphertext 1088, shared secret 32 bytes | `wfas_tp_mlkem768_keygen`, `wfas_tp_mlkem768_check_pk`, `wfas_tp_mlkem768_encaps`, `wfas_tp_mlkem768_decaps` |
| AEAD | ChaCha20-Poly1305, RFC 8439 | `wfas_tp_aead_seal`, `wfas_tp_aead_open` |

At start the main process calls `wfas3_selftest()` and MUST NOT run WFSS or
WFAS v3 if it does not return `WFAS3_OK`.

### 3.2 Notation

- `Seal(k, n, ad, pt)` is the ChaCha20-Poly1305 ciphertext of pt followed by
  its 16-byte tag, with key k, nonce `00 00 00 00 || u64(n)` and associated
  data ad. `Open` is its inverse and fails closed.
- `KDF3(k, label || ctx)` is the KDF of WFAS v3 (its section 2):
  HKDF-Expand(PRK = k, info = `WFAS3 ` || label || ctx, L = 32). WFSS never
  computes it with K_fix or with an entry key: the library does, and gives
  WFSS only the results (section 5).
- `HKDF0(ikm, info, L)` is HKDF-SHA256 with no salt: PRK =
  HMAC-SHA256(key = 32 zero bytes, ikm) (RFC 5869 section 2.2), then
  HKDF-Expand(PRK, info, L). It derives the keys of a completed handshake
  or rekey from its final chaining key (section 10).

### 3.3 ML-KEM

Every encapsulation key received is checked as FIPS 203 section 7.2 requires
(length, and the decoded coefficients encoded again give the same bytes)
before any use. Decapsulation uses the implicit rejection of FIPS 203. Every
ML-KEM key pair is ephemeral and used once. The implementation pinned by
WFAS v3 (libcrux, through the header of OpenSSH V_10_2_P1) is constant time;
the continuous integration still checks on the binary that decapsulation,
its comparison and key generation take constant time.

### 3.4 Random values

Every random value of WFSS (ephemeral X25519 keys, ML-KEM randomness, the
random fields of the Hello, the request of the Init, the challenge of T,
PING values, media indices, clock origins, group identifiers, keys and
addresses, tag slots, the archive key and salts) comes from the kernel
generator, `getrandom(2)` with flags 0, which waits until the generator is
initialised. WFSS keeps no generator state of its own. A failed or short
`getrandom` is fatal: the operation that needed the value fails closed.
The library of WFAS v3 keeps its own HMAC-DRBG, seeded and reseeded from the
same kernel generator (`wfas3_device_init`, `wfas3_add_entropy`).

## 4. Keys of a pair

### 4.1 From K_fix

K_fix and the static private key of the pair never leave the library of
WFAS v3. WFSS asks for the keys below with `wfas3_ext_derive`, which accepts
only this closed list, each label with its exact context length (WFAS v3
section 19, item 1), and refuses a suspect pair:

| Name | Label | Context | Use |
| --- | --- | --- | --- |
| K_tagH | `wfss1 tag hello` | none | tag of the Hello |
| K_tag | `wfss1 tag i` | none | tag of the Init |
| K_hint | `wfss1 hint` | none | hint of the Hello |
| K_hctr | `wfss1 hctr` | none | mask of the Hello counter |
| K_mac | `wfss1 mac r` | none | MAC of T on Resp and Refuse |
| psk0[d] | `wfss1 psk` | `s_i || s_r`, 64 bytes | initial psk of the chain of direction d |

`s_i` and `s_r` are the static public keys of the pair of the side that
opens (R) and of the side that answers (T). The same device is R in one
chain of a pair and T in the other (section 11), so psk0 differs per
direction, while the other five keys are the same in both directions and
the order `s_i || s_r` inside each MAC tells the directions apart.

**No common prefixes.** The KDF of WFAS v3 concatenates label and context
without lengths, so two derivations with the same key coincide only if one
label is the beginning of the other. No label of WFSS is the beginning of
another label of WFSS, nor of a label of WFAS v3 (`pair tag `,
`entry counter `, `probe `, `cookie `, `resp `, `reject ` followed by `LH`
or `HL`, `replace`, and `mac1` with an entry key), nor the reverse. A new
label in either protocol enters only if this stays true. With
an entry key WFSS has one label, `wfss1 mac1` (section 4.2).

### 4.2 Entry keys

`K_mac1` is `KDF3(entry key of the receiver, label)` with the label
`wfss1 mac1` and no context. WFSS gets it from the library:

- for what it receives, `wfas3_ext_mac1_in(dev, i, key, pairs)`: index 0 is
  the key from the current entry key of the device, for which every pair is
  a candidate; indexes 1, 2, ... are the keys from the older entry keys and
  the guest keys still in use, each with the bit mask of the pairs that
  hold it (bit n for pair n); the call fails past the last index;
- for what it sends to the peer of a pair, `wfas3_ext_mac1_out(dev, pair,
  key)`: the key from the peer's entry key (for a guest, the key that T made
  for that guest only).

The label differs from the `mac1` of WFAS v3, so a mac1 of one protocol is
never valid in the other. WFSS refreshes these keys when an output of the
library carries `WFAS3_EV_ENTRY_KEYS`, only after the stores of that output
are done (section 5.4).

### 4.3 Keys held by WFSS

WFSS keeps the keys of sections 4.1 and 4.2 in RAM only, in memory that is
locked (`mlock`), excluded from core dumps (`MADV_DONTDUMP`) and erased with
writes the compiler cannot remove as soon as they are not needed. Because
the library refuses derived keys for a suspect pair, WFSS MUST erase every
key it holds for a pair as soon as the pair becomes suspect (an alarm of
WFSS, section 11.6, or an output of the library with `WFAS3_EV_SUSPECT`),
and MUST read the suspect flag with `wfas3_ext_pair_info` before starting
any handshake step that uses those keys. When a pair is erased
(`WFAS3_EV_PAIR_ERASED`) its keys and its WFSS record are erased too.

## 5. Use of the WFAS v3 library

WFSS uses WFAS v3 draft 8 through the calls of its section 19 and of section
17 (asynchronous stores), never through its records, which it stores without
reading them.

### 5.1 The device

- One `wfas3_device` in the main process, in locked memory excluded from
  dumps. All calls into it are made by one thread, the library thread. A
  "turn" is a sequence of calls with no other call in between.
- Start: `wfas3_selftest()`; `wfas3_device_init(dev, seed, record,
  record_valid, now)` with 48 bytes of `getrandom` and the stored device
  record (section 6); the device record it returns is stored before any
  other call; then `wfas3_pair_import` for every stored pair, in archive
  order, pair slot i for the i-th pair; then `wfas3_store_async(dev, 1)`.
  That store is the first write of the archive (section 6.6), and the
  import waits for its success.
- `WFAS3_E_ENTROPY`: `wfas3_add_entropy` with 32 bytes of `getrandom`, then
  the same call again.

### 5.2 Calls of section 19

| Need of WFSS | Call |
| --- | --- |
| the keys of section 4.1 | `wfas3_ext_derive(dev, pair, label, label_len, ctx, ctx_len, key)` |
| X25519 with the static private key of the pair | `wfas3_ext_dh(dev, pair, point, point2, out, out2)`; on T, step 6 of the Init asks es and ss in one call with two points |
| static public keys, guest, suspect, WFAS v3 permissions of a pair (read only) | `wfas3_ext_pair_info(dev, pair, info)` |
| the keys of section 4.2 | `wfas3_ext_mac1_in`, `wfas3_ext_mac1_out` |
| mark a pair suspect (never unmark) | `wfas3_ext_suspect(dev, pair, out)` |
| report its sessions | `wfas3_ext_session(dev, pair, what, out)` with `WFAS3_EXT_HANDSHAKE` at every completed WFSS handshake, `WFAS3_EXT_OPEN` when a session opens, `WFAS3_EXT_CLOSED` when it ends |
| ENTRY_KEY, ENTRY_KEY_ACK and FORGET received in a WFSS session | `wfas3_ext_entry_key_in`, `wfas3_ext_entry_ack_in`, `wfas3_ext_forget_in` |
| the current entry key of the device, the hash its ACK carries, and whether the peer still lacks it | `wfas3_ext_entry_key_out(dev, pair, key, hash, due)` |

The limit of one new entry key per session and per direction is kept by
WFSS (WFAS v3 section 19, item 8; part 3).

### 5.3 Stores

- Every output of the library that asks for a store (`WFAS3_EV_STORE_PAIR`,
  `WFAS3_EV_STORE_DEVICE`) is a modification for the archive writer (section
  6.6): WFSS takes the record with `wfas3_pair_export` or
  `wfas3_device_export` at once, in the same turn.
- When the write that contains it ends, WFSS calls `wfas3_store_done(dev,
  ok, out)`: with ok = 1 the library releases the datagram it kept; with
  ok = 0 it drops that datagram and asks for the same stores again, which go
  into the next write. Until a write that contains them succeeds, WFSS makes
  no call that changes the library; the calls that change nothing (exports,
  the reads of section 19, `wfas3_next_deadline`, `wfas3_set_time`,
  `wfas3_add_entropy`) stay allowed.
- A WFAS v3 store in a failed write is never dropped: it stays pending
  and goes into the next write.
- The events of a held output wait until a write with its stores
  succeeds; a store of a pair that the archive does not have adds its WFSS
  record (section 6.5). A new pair with the peer key of a pair of the
  archive, or a suspect one, is not taken.

### 5.4 Order

- **Events after stores.** An event of an output (keys of mac1
  changed, pair erased or replaced, pair suspect) is acted on by WFSS only
  after the stores asked by that output are on the disk.
- **Step 6 first.** On T, step 6 of an Init asks for the two DH with
  the static key (es and ss) in one call. When a WFAS v3 store is on the
  disk, a step 6 that waited for it calls the library before any WFAS v3
  datagram still to process, audio included; only the steps 6 already
  waiting go first, in their order, and at most as many as the CPU cap of
  the handshakes lets through (part 2). In every other case the audio of
  WFAS v3 goes first.
- **The entry of WFSS never calls the library.** mac1 and the tags are
  checked by WFSS with the keys it holds (section 4.3).

## 6. Stored state and the archive

On disk there are only pairs and settings: no addresses, dates, names
declared by others, activity or logs. A guest pair is never written. The
portal restore token is never written.

### 6.1 Directory and files

- The archive lives in one directory of the application, mode 0700, owned
  by the user who runs the application: on the desktop a directory of the
  application under `$XDG_DATA_HOME` (by default `$HOME/.local/share`); on
  Android the directory of `Context.getNoBackupFilesDir()`, with
  `android:allowBackup="false"` and data extraction rules that exclude it.
- Files, each mode 0600: `archive` (the current image), `archive.lock` (the
  lock), `archive.key` (Android only, section 6.2) and, while a write runs,
  one temporary file `archive.tmp.` followed by 16 lower-case hexadecimal
  digits (8 random bytes).
- Every file is opened with `O_CLOEXEC` and `O_NOFOLLOW`; a symbolic link in
  place of the directory or of a file is an error. Nothing else is written
  in the directory.
- **One process.** At start the main process opens `archive.lock`
  (`O_RDWR | O_CREAT`) and takes `flock(LOCK_EX | LOCK_NB)`, and keeps it
  while it lives. `EWOULDBLOCK` means another instance runs: this one does
  not start, and says so. The lock file is never removed. With the lock
  held, leftover temporary files are removed.
- **Not shared, not synchronised.** The directory MUST NOT be on a network
  or user-space filesystem: at start the application reads `statfs` of the
  directory and refuses to use an archive on NFS, SMB/CIFS or FUSE, and says
  why. On the desktop it also tells the person when the directory is inside
  a folder that a synchronisation client is known to synchronise (the list
  is in section 38.3).

### 6.2 The archive key

- K_arch is 32 bytes from `getrandom`, made with the first archive. It is
  kept in RAM in locked memory excluded from dumps, and erased at exit.
- **Desktop.** K_arch is one secret item of the Secret Service
  (`org.freedesktop.secrets`), in the default collection, found by its
  attributes (`application` with the identifier of the application, and
  `wfss-item` = `archive-key-1`), with content type
  `application/octet-stream`. If the Secret Service is missing or the item
  cannot be read, the application does not start WFSS or WFAS v3 and says
  why; it never falls back to a key in a file. The Secret Service gives the
  key to any process of the user: this is declared in section 39 (row
  "Archive and keystore").
- **Android.** K_arch is wrapped with an AES-256-GCM key of the Android
  Keystore (alias `wfss-archive-wrap`, not exportable, in StrongBox where
  the device has it), and `archive.key` holds the wrapped key: `57 46 53 53
  4B 45 59 31` ("WFSSKEY1"), the 12-byte GCM IV that the Keystore chose, and
  the 32-byte ciphertext with its 16-byte tag: 68 bytes. A key that does not
  unwrap stops the application, which says why.

### 6.3 File format

`archive` is one header, one ciphertext and one tag:

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 8 | `57 46 53 53 41 52 43 48` ("WFSSARCH") |
| 8 | 1 | version: 1 |
| 9 | 7 | reserved, all zero |
| 16 | 32 | salt: random, new for every write |
| 48 | 4 | n: length of the image, in bytes |
| 52 | n | ciphertext of the image |
| 52 + n | 16 | tag |

- `K_w = HKDF-Expand(PRK = K_arch, info = label || salt, L = 32)`, with the
  label `wfss1 archive` (13 bytes) and the salt of the header; ciphertext
  and tag are `Seal(K_w, 0, file[0..52], image)`. A fresh salt
  for every write gives every write its own key, so a nonce of 0 never
  repeats under a key, even after the file is put back to an older copy.
- A reader checks, in order: the file length is exactly 52 + n + 16 with n
  in the range of section 6.4; magic, version and reserved bytes; the tag;
  then the image. Any failure stops the application, which says that the
  archive cannot be read; it never starts with an empty archive in its
  place, because that would erase the pairs in silence.
- A missing `archive` (first start) means: no pairs, a new device record
  (`wfas3_device_init` with record_valid = 0), default settings, and a first
  write before any network activity.

### 6.4 The image

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 40 | device record of WFAS v3 (`wfas3_device_export`, `WFAS3_DEVICE_RECORD_LEN`), opaque |
| 40 | 136 | settings (section 6.7) |
| 176 | 1 | p: number of pairs, 0 to 64 |
| 177 | p x 1212 | the pairs, each a WFAS v3 pair record of 420 bytes (`wfas3_pair_export`, `WFAS3_PAIR_RECORD_LEN`, opaque) followed by its WFSS pair record of 792 bytes (section 6.5) |

So n = 177 + 1212 p, at most 77,745 bytes. The pairs are in ascending order
of the peer static public key, compared as 32-byte big-endian numbers, with
no two equal: one canonical image for each state. After
`wfas3_pair_import`, the peer static public key that
`wfas3_ext_pair_info` gives for the pair MUST equal the first field of its
WFSS record; otherwise the archive is not read.

### 6.5 The WFSS pair record, 792 bytes

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 32 | peer static public key of the pair: binds this record to its WFAS v3 record |
| 32 | 32 | local name: the name the person on this device gave the pair, UTF-8, cleaned as WFAS v3 13.2, zero padded; at pairing the cleaned declared name is proposed |
| 64 | 362 | chain "this device opens": this device is R (section 11.1) |
| 426 | 362 | chain "the peer opens": this device is T |
| 788 | 1 | permission screen: 0 never, 1 ask every time, 2 always |
| 789 | 1 | permission control: 0 never, 1 ask every time, 2 without confirmation (section 28.1) |
| 790 | 1 | limit of a grant (section 32.1): 0 30 minutes, 1 one hour, 2 four hours, 3 eight hours, 4 no limit |
| 791 | 1 | bit 0: without confirmation also while this device is in use (section 28.1); other bits zero |

- **One state, one record.** With control 0, byte 790 is 0 and byte 791
  is 0; with control 1, byte 791 is 0. Any other value of bytes 788 to
  791, or a reserved bit set, makes the record invalid, and the archive is
  not read (section 6.3). The levels of bytes 788 to 791 grow with what
  they allow (for byte 791, bit 0 set allows more); section 6.6 uses that
  order.
- A pair paired by an application with WFSS starts with screen 1, control
  1, limit 0 and byte 791 zero; a pair that WFSS finds in an archive
  written without WFSS (migration, outside this format) starts with screen
  0 and control 0. Nothing is ever taken from a pair that a new one
  replaces (WFAS v3 13.5) or from one removed before. Both chains start
  with cur = psk0 of their direction and every other field zero.
- **Pair code.** With the local name the application shows the pair code:
  the first 4 bytes of SHA-256(`wfss1 pair code` || low || high), where low
  and high are the two static public keys of the pair in ascending order, as
  8 upper-case hexadecimal digits in two groups of 4 ("3F9A-07C2"). Both
  devices of a pair show the same code.

### 6.6 Writes (rule 3 of the chain)

- **One writer, the last image.** Every write of the archive,
  of WFSS and of WFAS v3, is made by one writer in the main process, one
  after the other: a write begins only after the previous one has ended,
  takes its image when it begins, with every modification made before, and
  reaches the disk before the next one begins. Requests are not queued one
  by one: the writer keeps the pending modifications and, when it is free,
  writes one image that holds them all. A message that waits for a
  modification leaves with the first successful write that began after that
  modification. Every modification is on the disk within two writes of the
  moment it is made, and no write stops the reading of records.
- **One write.** A new temporary file in the directory (`O_WRONLY |
  O_CREAT | O_EXCL | O_CLOEXEC | O_NOFOLLOW`, mode 0600), all bytes written,
  `fsync`, `rename` over `archive`, `fsync` of the directory.
- **A failed write** is one where the write, the `fsync`, the rename or the
  `fsync` of the directory fails. The temporary file is removed and the next
  write starts from a new file; `fsync` is never called again on the failed
  one, because after an error Linux can mark as clean data that is not on
  the disk.
- **Advancing and restricting modifications.** A modification that
  advances (cur, cand, history, anchor, confirmation, the counter limit of R,
  a new entry key, a raised permission, the switch of control without
  confirmation turned on) enters the state in RAM only with
  its successful write: if the write fails, nothing that depends on it is
  sent (no Resp, no first record, no ENTRY_KEY_ACK), and the connection
  closes silently, or the session with BYE 0 for a confirmation; a failed
  write drops every advancing modification it held and those asked after it
  that depend on them, and no message of theirs is sent, nor the WFAS v3
  datagrams of the same output. A modification that restricts (chain
  blocked, pair suspect or removed, the maximum of the Hello counter raised,
  a permission lowered, the switch turned off) holds in RAM at once even if
  its write fails, goes
  into the next write, and the alarm leaves anyway. In both cases the
  application says that the disk does not write.
- **WFAS v3 stores** in a failed write stay pending and go into the next
  write (section 5.3).
- **Order and waits.** At start the record of `wfas3_device_init` is the
  first write. After a failed write the next one waits 1 s, doubled at
  every failure in a row, at most 60 s; a success ends the wait. The
  events of a WFAS v3 output wait until a write with its stores succeeds.
  After a failed advancing write the chain goes back to its image on the
  disk, and the machine of the chain gives its state again; a raised
  permission whose write failed goes back to the value in force. No write
  makes a file that a reader would refuse, and the local names are
  cleaned. A new pair with the peer key of a pair of the archive is not
  taken, nor a suspect pair that the archive does not have, and the answer
  to a write belongs to the pair it was asked for: it is "written" only if
  the slot still holds the peer key it held when it was asked.
- **Permissions field by field.** Each of the four permissions of a pair
  (bytes 788, 789, 790 and bit 0 of 791) is raised or lowered by itself,
  so one change can lower one field at once and raise another only with
  its write. A state taken field by field can hold a limit, or bit 0 of
  byte 791, that the control in force does not use; it is then made
  canonical by lowering those fields (the rule "one state, one record" of
  section 6.5), in force and to write, which only restricts. The switch of
  control without confirmation (section 6.7, bit 5) follows the same rules
  as a permission.

### 6.7 Settings, 136 bytes

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 1 | maximum number of viewers: 1 to 16, default 4 |
| 1 | 1 | flags: bit 0 multicast on (default 0); bit 1 DSCP marks on (default 1); bit 2 Super blocked among the combinations (default 0); bit 3 software encoder only (default 1); bit 4 sharing on (default 1); bit 5 control without confirmation allowed on this device (default 0, section 28.1); other bits zero |
| 2 | 1 | v: number of VPN or tunnel interfaces enabled by hand, 0 to 8 |
| 3 | 5 | reserved, all zero |
| 8 | 128 | 8 interface names of 16 bytes each (`IFNAMSIZ`), NUL padded; the first v are used, each 1 to 15 bytes of printable ASCII other than '/' and ':', neither "." nor ".."; the others are all zero |

Settings that the application keeps for its own interface (window sizes,
theme) are outside this format and MUST NOT hold addresses, dates, names of
peers or activity.

## 7. Network

### 7.1 Addresses

- Only the local network: 10/8, 172.16/12, 192.168/16, 169.254/16, 127/8,
  fe80::/10, fc00::/7 and ::1; addresses only as literals, never names.
  Both the peer address and the local address of a connection or a datagram
  must be in these ranges.
- **169.254/16.** T accepts a TCP connection from a peer in
  169.254/16 only if the local address of the connection is in 169.254/16
  too. The rule is for WFSS over TCP; WFAS v3 datagrams follow WFAS v3.
- An IPv4 address inside IPv6 (`::ffff:0:0/96`) that arrives anyway is
  turned into IPv4 before any check, cap or table.

### 7.2 Ports

| Flow | Transport | Port on T | Notes |
| --- | --- | --- | --- |
| control and WFSS-control | TCP | 14114 | `TCP_NODELAY` on both sides |
| media (video, audio, returns) | UDP | 14115 | one socket on T for all sessions; sessions are told apart by index |
| probes and pairing | UDP | 14114 | those of WFAS v3, unchanged |

The ports are provisional, to be asked from IANA together with that of WFAS
v3 when the specifications are published.

### 7.3 Sockets and interfaces

- One socket for IPv4 and one for IPv6, the latter with `IPV6_V6ONLY` = 1.
- Ports open only on the interfaces of the local network: by default not on
  point-to-point interfaces, WireGuard or tun; a VPN or tunnel interface is
  enabled by hand, by name (settings, section 6.7). T checks the arrival
  interface of every connection and datagram.
- **Discovery.** No mDNS and no periodic announcement. A paired device finds
  the other with the probes of WFAS v3 (WFAS v3 section 12); the address
  found only says where to open, the handshake authenticates everything.
  The last address of T, the choice between probes and the remembered
  address, and the address that T writes in the Resp are in part 2.

### 7.4 TCP options

| Option | Where | Value |
| --- | --- | --- |
| `TCP_DEFER_ACCEPT` | listening sockets of T | 2 (seconds: the 2 s in which the Hello must arrive) |
| `SO_TIMESTAMPNS` | listening sockets of T (inherited by accepted ones) | 1 |
| `SO_RCVBUF` | listening sockets of T (inherited) | 4096 |
| `SO_RCVBUF`, `TCP_WINDOW_CLAMP` | a connection of T when it becomes a session (Resp with outcome 0 or 4) | 65536, 65535 |
| `SO_LINGER` | only a connection that T closes without an answer, at the moment it closes it; never a listening socket | on, 0 s |
| `TCP_NODELAY` | control sockets, both sides | 1 |
| `TCP_NOTSENT_LOWAT` | control sockets, both sides | 512 |
| `IP_TOS`, `IPV6_TCLASS` | audio and control (EF), video (AF41), when DSCP is on | 0xB8 (EF, 46), 0x88 (AF41, 34) |

## 8. Handshake messages

```
R                                          T
|  -------------- TCP connect ---------->  |
|  -------------- Hello, 68 B ---------->  |  hint, counter, tag of the Hello, mac1
|  <------------- Challenge, 36 B -------  |  10 ms after the Hello, only if mac1, tag and counter pass
|  -------------- Init, 1364 B --------->  |  mac1, tag over the whole Init, Noise -> psk, e, e1, es, ss
|  <------------- Resp, 1236 B ----------  |  Noise <- e, ee, ekem1, se
|  ============== records of 256 B ======  |  the first record of each side confirms the session to the other
```

T answers a valid Init whose psk matches neither cur nor cand with Refuse
instead of Resp. There is no preamble and no negotiation: one version, in
the prologue.

### 8.1 Header and types

Every handshake message begins with 4 bytes: `A5` (marker of WFSS), the type,
`00`, `00`. Each type has one exact length and no length field: the receiver
reads the header, then exactly the bytes of that type. A header other than
the one expected at that point closes the connection silently.

| Type | Name | Direction | Bytes |
| --- | --- | --- | --- |
| `01` | Hello | R -> T | 68 |
| `02` | Challenge | T -> R | 36 |
| `10` | Init | R -> T | 1364 |
| `11` | Resp | T -> R | 1236 |
| `12` | Refuse | T -> R | 32 |

### 8.2 Keys of the entry

In this section `K_mac1` is the key of section 4.2 for the entry key of T: R
uses `wfas3_ext_mac1_out(pair)` (the peer entry key of T, or for a guest the
key that T made for it); T checks with the keys of `wfas3_ext_mac1_in`
(part 2). K_tagH, K_tag, K_hint, K_hctr and K_mac are those of section 4.1,
and `s_i`, `s_r` the static public keys of R and of T.

### 8.3 Hello, 68 bytes

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 4 | `A5 01 00 00` |
| 4 | 16 | hint |
| 20 | 8 | masked counter |
| 28 | 8 | random, new for every Hello |
| 36 | 16 | tag of the Hello |
| 52 | 16 | mac1 of the Hello |

- n is the Hello counter of this chain (section 11.1), 1 to 2^63 - 1,
  strictly increasing, never reused; its blocks, jumps and the five kinds of
  Hello on T are in part 2.
- hint = `MAC16(K_hint, s_i || s_r || u64(n))`.
- masked counter = `u64(n)` XOR the first 8 bytes of `HMAC-SHA256(K_hctr,
  s_i || s_r || hint || random)`.
- tag = `MAC16(K_tagH, Hello[0..36] || s_i || s_r)`.
- mac1 = `MAC16(K_mac1, Hello[0..52])`.
- `Hello[4..36]` is the nonce of R, which enters the prologue.
- R sends the Hello with one write, right after the connection is
  established, so that it arrives in the first segment.

### 8.4 Challenge, 36 bytes

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 4 | `A5 02 00 00` |
| 4 | 32 | challenge: random, new for every connection |

### 8.5 Prologue, 69 bytes

`57 46 53 53` ("WFSS") || `01` (version) || nonce of R (32, `Hello[4..36]`)
|| challenge (32, `Challenge[4..36]`). Version and random values enter the
transcript: changing them makes the handshake fail, and an Init recorded on
one connection is not valid on another.

### 8.6 Init, 1364 bytes

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 4 | `A5 10 00 00` |
| 4 | 16 | request: 16 random bytes |
| 20 | 16 | tag of the pair |
| 36 | 32 | `e`: ephemeral X25519 public key of R |
| 68 | 1200 | `e1`: ML-KEM-768 encapsulation key (1184), encrypted, with its 16-byte tag |
| 1268 | 80 | payload of 64 bytes, encrypted, with its 16-byte tag |
| 1348 | 16 | mac1 of the Init |

- h_noise = SHA-256(Init[36..1348]), 32 bytes.
- tag of the pair = `MAC16(K_tag, prologue || request || s_i || s_r ||
  h_noise)`.
- mac1 = `MAC16(K_mac1, prologue || Init[0..1348])`.
- R computes the Noise part first (section 9), then h_noise and the tag,
  then mac1. T computes h_noise once, after mac1, and then one short HMAC
  for the pair that the tag of the Hello selected.

**Payload of the Init, 64 bytes in clear:**

| Offset | Bytes | Field | Values |
| --- | --- | --- | --- |
| 0 | 1 | flows asked | bit 0 video, bit 1 audio, bit 2 control possible in this session; other bits zero |
| 1 | 1 | codecs that R decodes | bit 0 H.264, required; bit 1 H.265; other bits zero |
| 2 | 2 | maximum width | 16 to 8192 |
| 4 | 2 | maximum height | 16 to 8192 |
| 6 | 2 | maximum fps | 0 = no limit; with bit 2 asked, 0 or at least 10, otherwise Resp does not grant bit 2 (not an error) |
| 8 | 2 | largest datagram R accepts | 576 to 1400; for video and audio, unicast and group |
| 10 | 4 | media index of R | random, never 0, distinct from those of R's other open sessions |
| 14 | 2 | UDP port of the media socket of R | 1 to 65535 |
| 16 | 1 | multicast | 1 if R can join a group, 0 otherwise |
| 17 | 16 | confirmation of R on this chain | rule 5 of section 11.3, or zero |
| 33 | 31 | reserved | all zero |

The flows asked are video, or audio without control: byte 0
is 1, 2, 3, 5 or 7. A media index 0 and a media port 0 are out of their
ranges.

A payload with a reserved bit or byte not zero, a value out of its range,
flows asked other than those above or bit 0 of the codecs at 0 makes T
close silently (step 7, part 2).

### 8.7 Resp, 1236 bytes

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 4 | `A5 11 00 00` |
| 4 | 32 | `e`: ephemeral X25519 public key of T |
| 36 | 1104 | `ekem1`: ML-KEM-768 ciphertext (1088), encrypted, with its 16-byte tag |
| 1140 | 80 | payload of 64 bytes, encrypted, with its 16-byte tag |
| 1220 | 16 | MAC of T |

MAC of T = `MAC16(K_mac, prologue || Init (1364 bytes) || s_i || s_r ||
Resp[0..1220])`.

**Payload of the Resp, 64 bytes in clear:**

| Offset | Bytes | Field | Values |
| --- | --- | --- | --- |
| 0 | 1 | outcome | 0 accepted, 1 busy, 2 not allowed, 3 nothing in common, 4 accepted waiting for consent, 5 suspect keys, 6 chain busy |
| 1 | 1 | flows granted | bit 0 video, bit 1 audio, bit 2 control possible; only bits asked in the Init; bit 0 or bit 1 at least; bit 2 only with bit 0, never to a guest, nor with maximum fps 1 to 9 |
| 2 | 1 | codec in use | 1 H.264, 2 H.265, one that R decodes; 0 without video |
| 3 | 1 | media path | 0 unicast, 1 multicast (only if R said 1; the parameters come in GROUP, part 4) |
| 4 | 2 | D: size of the video datagrams | 576 to the smaller of R's largest datagram and T's; 0 without video |
| 6 | 4 | media index of T | random, never 0, distinct from those of every open session on T |
| 10 | 4 | Opus audio bitrate, bit/s | 64000, 96000, 128000, 160000, 192000 or 256000 |
| 14 | 1 | audio frame duration, ms | 10 or 20 |
| 15 | 1 | audio channels | 1 or 2 |
| 16 | 2 | A: size of the unicast audio datagrams | exactly bitrate x duration / 8000 + 56, and not above R's largest datagram |
| 18 | 16 | confirmation of T on this chain | rule 5, or zero |
| 34 | 8 | highest Hello counter T accepted on this chain | at most 2^62 |
| 42 | 16 | local address of the connection on T | the address the Init arrived at, as `getsockname` gives it, an IPv4 address inside IPv6 turned into IPv4; IPv4 in the last 4 bytes with the first 12 zero; no scope for a link-local IPv6 address; never IPv4-mapped (`::ffff:0:0/96`) nor all zero |
| 58 | 2 | local port of the connection on T | 1 to 65535 |
| 60 | 4 | reserved | all zero |

What the payload carries by outcome:

- **0 and 4**: every field as above. Without audio, bytes 10 to 17 are zero;
  without video, the codec (2) and D (4) are zero and bit 2 of the flows is
  not set.
  With outcome 4 the values are those that the session would have alone,
  which depend neither on the other viewers nor on the screen.
- **1, 2 and 3**: the outcome, the confirmation (18) and the maximum (34);
  every other byte zero. The chain advances as for outcome 0 (rule 3).
- **5**: the outcome; every other byte zero.
- **6**: the outcome, the confirmation (18) and the maximum (34); every other
  byte zero. Neither side writes the chain; the session keys serve only a
  BYE 6.

**Order of the outcomes.** When more than one holds, T gives the first
of: 5, 6, 2, 1, 3, then 4 or 0. Busy (1): T has its maximum number of
viewers, or a control grant is in progress. Busy also covers the other cases
of part 2 (for example a question of this pair already in the queue). Not
allowed (2): permission screen 0, sharing off, the pair in the pause after a no, or a guest that has
had its session (a confirmed session).

**After the Resp.** With outcome 1, 2, 3 or 5 T closes right after the Resp;
with 6 it waits only for a BYE 6 (part 2); with 0 or 4 the session starts,
and with 4 the media waits for VIEW_STATE (part 3).

**Checks on R, in order:** header; MAC of T; ee (an all-zero output closes);
the AEAD tag of ekem1; decapsulation (with the implicit rejection of FIPS
203); se (an all-zero output closes); the payload (reserved bytes zero,
values in their ranges and consistent with the outcome, A not above R's
largest datagram, the maximum of T not above 2^62). The order is the one the
keys impose, because the key of ekem1 already contains ee (section 9.2), and
it is the order of WFAS v3 8.2. Any failure closes without sending anything
and without writing (for a maximum above 2^62, section 13.1). A forged Resp costs R one HMAC,
because R checks the MAC of T before any other work. Then: with outcome 5,
chain blocked and alarm; otherwise the announcement of T (rule 5); with
outcome 6 the rules of part 2; with the other outcomes, the write of the
chain (rule 3), then the first record (with outcomes 1, 2 and 3 T has
already closed, and the record is lost: the chain is in step anyway, because
T wrote it before the Resp).

### 8.8 Refuse, 32 bytes

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 4 | `A5 12 00 00` |
| 4 | 1 | reason: 1, neither psk matches |
| 5 | 11 | reserved, zero |
| 16 | 16 | MAC of T on the Refuse |

MAC of T on the Refuse = `MAC16(K_mac, prologue || Init (1364 bytes) || s_i
|| s_r || Refuse[0..16])`.

T sends Refuse only to an Init that passed mac1 and the tag of the pair over
the whole Init, after a Hello with the tag of the same pair. For R it is the
signal of rule 4 (section 11.3). A Refuse, or a
rise of the errors of a chain, is obtained only with an Init whose tag,
computed with K_tag of that pair, covers the prologue of this connection and
the whole Noise part; knowing the entry key of T is not enough.

## 9. Noise

### 9.1 Names, prologues, patterns

| | Handshake | Rekey |
| --- | --- | --- |
| Protocol name | `Noise_KKhfs+psk0_25519+MLKEM768_ChaChaPoly_SHA256` | `Noise_NNhfs+psk0_25519+MLKEM768_ChaChaPoly_SHA256` |
| Prologue | section 8.5, 69 bytes | `57 46 53 53 01`, then `rekey` in ASCII, then the number of the rekey, u32, from 1 (14 bytes) |
| Pre-messages | `-> s`, `<- s`: the static keys of the pair, known from pairing | none |
| Messages | `-> psk, e, e1, es, ss` (Init); `<- e, ee, ekem1, se` (Resp) | `-> psk, e, e1` (part 3); `<- e, ee, ekem1` |
| psk | the psk that the chain rules choose (section 11.3) | the key `wfss1 rekey` of the session |

R is always the initiator. In the Noise naming rules the first modifier is
attached to the pattern and the next ones are separated by `+`.

Deviations from Noise, declared:

1. **Order of e1.** The hfs modifier is not part of the Noise specification:
   its only source is the draft "KEM-based Hybrid Forward Secrecy for Noise"
   (Appendix A). For KK the draft contradicts itself: its rule gives `-> e,
   es, e1, ss`, its table writes KKhfs as `-> e, e1, es, ss`. WFSS uses the
   table, as WFAS v3 does; neither order is "the standard", and the
   symbolic model of section 0.3 covers both. For NN the rule and the table
   agree.
2. **Output keys** are derived from the final chaining key with labels
   (section 10), instead of `Split()`.
3. **Entry outside Noise.** mac1, the tags and the MACs of T are outside the
   Noise transcript, as mac1 and mac2 of WireGuard, but cover the prologue;
   the tag and mac1 of the Init also cover its whole Noise part.
4. **Chaining key from the prologue and the static keys.** After
   `InitializeSymmetric`, the prologue and the pre-messages, ck is set to h
   (section 9.3, step S4; for the rekey K3). In Noise and in WFAS v3 2.1 ck
   stays the hash of the protocol name, and the prologue and the static keys
   enter only h; here every chaining key, the final one included, depends on
   them.
5. **Clear bytes in the transcript.** The header and the request of
   the Init (`Init[0..20]`) and the header of the Resp (`Resp[0..4]`) enter
   h before the first token, as deviation 4 of WFAS v3 2.1 does for its own
   headers. The tag of the Init is computed over the Noise part and cannot
   enter it. The messages of the rekey have no clear bytes.
6. **Big-endian nonces.** The nonce of every encryption is `00 00 00
   00 || u64(n)` with n big-endian (Noise uses little-endian for
   ChaChaPoly), as deviation 1 of WFAS v3 2.1 and every other nonce of WFSS.

The transcript hash h is the associated data of every encryption and
each `MixKey` gives a cipher key k apart from ck, as in Noise.

### 9.2 Order of the operations

The order of the operations, as a chain of keys: each chaining key is
`kdf(previous, input)`, and each encryption uses the cipher key of the
chaining key of that point (section 9.3 gives the bytes):

| Step | Chain | Operation |
| --- | --- | --- |
| R1 | `ck0 = h(<name, prol, pkI, pkR>)` | start from the protocol name, the prologue and the static keys of R and T, in this order |
| R2 | `ck1 = kdf(ck0, psk)` | psk |
| R3 | `ck2 = kdf(ck1, eI)` | e of R |
| R4 | `ce1 = senc(e1, ck2)` | e1: the encapsulation key, encrypted with the key of ck2 |
| R5 | `ck3 = kdf(ck2, pkR^~ei)` | es = X25519(e of R, s of T) |
| R6 | `ck4 = kdf(ck3, pkR^~si)` | ss = X25519(s of R, s of T) |
| R7 | `cpl = senc(payload, ck4)` | payload of the Init |
| T1 | `ck5 = kdf(ck4, eT)` | e of T |
| T2 | `ck6 = kdf(ck5, eI^~et)` | ee |
| T3 | `cct = senc(ct, ck6)` | ekem1: the ML-KEM ciphertext, encrypted with the key of ck6 |
| T4 | `ck7 = kdf(ck6, ~kss)` | the ML-KEM shared secret |
| T5 | `ck8 = kdf(ck7, pkI^~et)` | se = X25519(e of T, s of R) |
| T6 | `cpr = senc(payload, ck8)` | payload of the Resp |
| - | `kdf(ck8, label)` | the keys of section 10 come from ck8 |

Each side computes the same values with its own private keys: on T, es =
X25519(s of T, e of R), ss = X25519(s of T, s of R), ee = X25519(e of T, e
of R) and se = X25519(e of T, s of R); on R, es = X25519(e of R, s of T), ss
= X25519(s of R, s of T), ee = X25519(e of R, e of T) and se = X25519(s of
R, e of T). A DH with a static private key is always a call to the library
(section 5.2): on T, es and ss in one call; on R, ss and se in two calls,
one per message. The DH with ephemeral keys only (ee, es on R, se on T) are
computed by WFSS.

Rekey: `c0 = kdf(h(<name, prologue>), rekey psk)`, `c1 = kdf(c0, e)`, e1
encrypted with the key of c1; on T `c2 = kdf(kdf(c1, e of T), ee)`, ekem1
encrypted with the key of c2, `c3 = kdf(c2, ML-KEM shared secret)`; the new
keys come from c3. The payloads of the rekey (part 3) are encrypted at the
end of each message.

### 9.3 Symmetric state, byte by byte

The state is h (32 bytes), ck (32), k (32, or empty) and n (u64). HKDF below
is the HKDF of Noise, which is RFC 5869 with salt = ck and empty info:
PRK = HMAC-SHA256(ck, ikm), then the output blocks of HKDF-Expand.

| Function | Definition |
| --- | --- |
| `InitializeSymmetric(name)` | h = SHA-256(name) (both names are 49 bytes, longer than 32); ck = h; k empty; n = 0 |
| `MixHash(d)` | h = SHA-256(h \|\| d) |
| `MixKey(ikm)` | (ck, k) = HKDF(ck, ikm, 64 bytes): ck the first 32, k the last 32; n = 0 |
| `MixKeyAndHash(ikm)` | (ck, t, k) = HKDF(ck, ikm, 96 bytes); `MixHash(t)`; n = 0 |
| `EncryptAndHash(pt)` | ct = `Seal(k, n, h, pt)`; n = n + 1; `MixHash(ct)`; output ct. Every call in WFSS has a key: a call with k empty is a programming error and fails closed |
| `DecryptAndHash(ct)` | pt = `Open(k, n, h, ct)`, or the handshake fails; n = n + 1; `MixHash(ct)` |

n is at most 1 in WFSS. The DH outputs are checked as section 1 says (an
all-zero output aborts) before they enter `MixKey`.

**Handshake.** Both sides, before the first message; the last column names
the step of section 9.2:

| Step | Operation | 9.2 |
| --- | --- | --- |
| S1 | `InitializeSymmetric("Noise_KKhfs+psk0_25519+MLKEM768_ChaChaPoly_SHA256")` | |
| S2 | `MixHash(prologue)`, the 69 bytes of section 8.5 | |
| S3 | `MixHash(s_i)`; `MixHash(s_r)` (pre-messages `-> s`, `<- s`) | |
| S4 | ck = h (deviation 4) | R1, ck0 |

Init, written by R and read by T:

| Step | Operation | Bytes of the Init | 9.2 |
| --- | --- | --- | --- |
| I1 | `MixHash(Init[0..20])` (deviation 5) | 0..20 | |
| I2 | `MixKeyAndHash(psk)` | | R2, ck1 |
| I3 | e: `MixHash(e_R)`; `MixKey(e_R)` | 36..68 = e_R | R3, ck2 |
| I4 | e1: `EncryptAndHash(ek)`, ek the ML-KEM encapsulation key of R (1184) | 68..1268 | R4 |
| I5 | es: `MixKey(DH)`, DH = X25519(e of R, s_r) on R, X25519(s of T, e_R) on T | | R5, ck3 |
| I6 | ss: `MixKey(DH)`, DH = X25519(s of R, s_r) on R, X25519(s of T, s_i) on T | | R6, ck4 |
| I7 | `EncryptAndHash(payload)`, the 64 bytes of section 8.6 | 1268..1348 | R7 |

Then R computes h_noise, the tag and mac1 (section 8.6). T checks mac1 and
the tag first (part 2); then it runs I1 and saves the state, and runs I2 to
I4 with cur: if `DecryptAndHash` of e1 fails, it goes back to the saved
state and runs I2 to I4 with cand, if cand is not zero. Neither: Refuse
(section 8.8). Then the input check of ek (section 3.3), I5 and I6 (step 6,
one call to the library, section 5.2) and I7.

Resp, written by T and read by R:

| Step | Operation | Bytes of the Resp | 9.2 |
| --- | --- | --- | --- |
| P1 | `MixHash(Resp[0..4])` (deviation 5) | 0..4 | |
| P2 | e: `MixHash(e_T)`; `MixKey(e_T)` | 4..36 = e_T | T1, ck5 |
| P3 | ee: `MixKey(X25519(e of T, e_R))` on T, `MixKey(X25519(e of R, e_T))` on R | | T2, ck6 |
| P4 | ekem1: T computes (ct, kss) = Encaps(ek) with 32 random bytes; `EncryptAndHash(ct)`. R: `DecryptAndHash`, then kss = Decaps(ct) | 36..1140 | T3 |
| P5 | `MixKey(kss)` | | T4, ck7 |
| P6 | se: `MixKey(X25519(e of T, s_i))` on T, `MixKey(X25519(s of R, e_T))` on R | | T5, ck8 |
| P7 | `EncryptAndHash(payload)`, the 64 bytes of section 8.7 | 1140..1220 | T6 |

Then T computes the MAC of T (section 8.7). R checks the MAC of T before P1
(section 8.7). The final ck is ck8: the keys of section 10 are
`HKDF0(ck, info, L)`. As soon as they are derived, h, ck, k, t, the DH
outputs, kss, the ephemeral private keys and the ML-KEM decapsulation key
are erased; a failed handshake erases them too.

**Rekey.** The message of R is e (32), e1 (1200) and its payload (32); the
message of T is f (32), ekem1 (1104) and its payload (32). The pieces and the
records that carry them are in part 3.

| Step | Operation | Bytes | 9.2 |
| --- | --- | --- | --- |
| K1 | `InitializeSymmetric("Noise_NNhfs+psk0_25519+MLKEM768_ChaChaPoly_SHA256")` | | |
| K2 | `MixHash(prologue)`, the 14 bytes of section 9.1 | | |
| K3 | ck = h (deviation 4) | | `h(<name, 'rekey'>)` |
| K4 | `MixKeyAndHash(psk)`, psk the key `wfss1 rekey` of the session | | c0 |
| K5 | e: `MixHash(e)`; `MixKey(e)` | R: 0..32 | c1 |
| K6 | e1: `EncryptAndHash(ek)`, n = 0 | R: 32..1232 | ce1 |
| K7 | `EncryptAndHash(payload)`, the 16 bytes of part 3, n = 1 | R: 1232..1264 | |
| K8 | f: `MixHash(f)`; `MixKey(f)` | T: 0..32 | `kdf(c1, f)` |
| K9 | ee: `MixKey(X25519(f, e))` on T, `MixKey(X25519(e, f))` on R | | c2 |
| K10 | ekem1: `EncryptAndHash(ct)`, n = 0 | T: 32..1136 | cct |
| K11 | `MixKey(kss)` | | c3 |
| K12 | `EncryptAndHash(payload)`, the 16 bytes of part 3, n = 0 | T: 1136..1168 | |

The final ck is c3: the five keys of section 10 for a rekey.

## 10. Session keys and fingerprint

From the final chaining key ck of the handshake (ck8 of section 9.2), each
key is `HKDF0(ck, info, L)`:

| info (ASCII) | Bytes | Use |
| --- | --- | --- |
| `wfss1 ctl r2t` | 32 | records R -> T |
| `wfss1 ctl t2r` | 32 | records T -> R |
| `wfss1 med r2t` | 32 | unicast datagrams R -> T |
| `wfss1 med t2r` | 32 | unicast datagrams T -> R |
| `wfss1 rekey` | 32 | psk of the first rekey |
| `wfss1 psk next` | 32 | cand of the chain after this session |
| `wfss1 last` | 16 | fingerprint of this session |
| `wfss1 code` | 32 | K_code, for the code of the control requests (part 5) |

- A rekey derives from its final chaining key (c3) only `wfss1 ctl r2t`,
  `wfss1 ctl t2r`, `wfss1 med r2t`, `wfss1 med t2r` and `wfss1 rekey`. The
  fingerprint, K_code, the psk chain and the clock origins do not change.
- ck, h, the ephemeral private keys, the ML-KEM secret key and the shared
  secrets are erased as soon as these keys are derived.
- R writes the chain after it has checked the Resp and the announcement of
  T, and before it sends anything (rule 3). The first valid record of each
  side confirms the session to the other (rule 6) and confirms the keys; T
  sends nothing on the media before the first record of R.

## 11. Psk chains

### 11.1 Two chains per pair

WFSS has psk chains of its own, apart from the pair psk of WFAS v3, and one
per direction: the chain "A opens towards B" and the chain "B opens towards
A". A can watch B while B watches A without the chains advancing out of
order. Both sides keep, for each chain, this record (offsets inside the 362
bytes):

| Offset | Bytes | Field | Contents |
| --- | --- | --- | --- |
| 0 | 32 | cur | psk in use |
| 32 | 32 | cand | candidate psk, or zero for none |
| 64 | 256 | history | 16 slots of 16 bytes: the fingerprints of the last 16 sessions recorded on this side, the most recent in the last slot; empty slots are zero and come first |
| 320 | 16 | confirmation | fingerprint of the last session confirmed on this side (rule 6), or zero |
| 336 | 16 | anchor | the last non-zero announcement of the other side that this side accepted (rule 5), or zero |
| 352 | 1 | errors | Refuse in a row without a success in between |
| 353 | 1 | blocked | 1 after an alarm, otherwise 0 |
| 354 | 8 | Hello counter | on the side that opens: the limit already written of the counters it may use; on the side that answers: the highest accepted (part 2) |

At pairing: cur = `psk0` of the direction (section 4.1, context `s_i || s_r`
of that direction), every other field zero.

### 11.2 Fingerprint, recorded, confirmed

- **Fingerprint:** `HKDF0(ck, "wfss1 last", 16)` (section 10). The rekey
  does not change it: it names the session, not the keys of the moment.
- **Recorded session:** one that a side wrote into the chain by rule 3.
- **Confirmed session:** one in which this side verified the first valid
  record of the other side (rule 6). The other side has recorded it for
  sure, because it writes before it sends any record.

### 11.3 Rules

1. R uses cand if there is one, otherwise cur. T tries cur, then cand.
2. After a successful handshake with the psk p, both compute next =
   `HKDF0(ck, "wfss1 psk next", 32)`; then cur := p, cand := next, the
   fingerprint is appended to the history (dropping the oldest slot when
   all 16 are used), and errors := 0.
3. **When to write** (section 6.6 for the writer): T after it has checked
   the Init and the announcement of R (rule 5) and before it sends the Resp;
   R after it has checked the Resp and the announcement of T and before it
   sends anything. So T is never behind R and at most one step ahead: if the
   Resp is lost, or R crashes before writing, R uses the same psk again,
   which for T is now cur. T is behind only if its archive goes back to an
   older copy: for that, rules 4 and 5.
4. **Refuse.** If R used cand and gets Refuse, it tries once more with cur.
   Two Refuse in a row on the same chain, on R or on T, are the alarm; on T
   also two Refuse of the same chain within 60 s with a successful handshake
   in between. **Errors on the disk first:**
   on T, errors := errors + 1 is a modification that restricts, and the
   Refuse leaves only after the write that carries it succeeded; if that
   write fails, T closes silently, as after a crash before the write. On R,
   errors + 1 (and the alarm, at two) is written before R sends anything
   more on the chain. A Refuse of a read-only handshake counts only in the
   60 s window in RAM (part 2) and writes nothing.
5. **Announcement, checked before writing.** R puts its confirmation in the
   payload of the Init (offset 17), T its own in the payload of the Resp
   (offset 18). The receiver accepts an announcement that is zero, equal to
   a fingerprint of its own history, or equal to its own anchor. T checks it
   after the payload of the Init and before writing (steps 7 and 8, part 2);
   R after checking the Resp and before writing. If accepted and not zero,
   the anchor becomes that value, in the same write as rule 3. If not
   accepted, it is the alarm and the chain does not advance.
6. **Confirmation.** A side confirms a session when it verifies the first
   valid record of the other side in it: then confirmation := fingerprint,
   written by rule 3. The write does not stop the reading of records; the
   confirmation is announced only after its write succeeded. A first record
   that carries BYE 6 does not confirm. **Only forward:** the
   side writes the confirmation only if the fingerprint is in its history
   and is more recent there than the confirmation it already has (or is
   writing); otherwise the first record changes nothing. The first record of
   a session arrives after a write of the other side, which may be slow,
   while the chain goes on: a later session, perhaps of a copy, may have
   been recorded and confirmed meanwhile, and the late confirmation of the
   older session would take its place and hide it from the next
   announcement. On T the confirmation is a write of its own, an
   advancing modification that waits for a pending advancing write of the
   chain and enters every image from its write on (section 6.6).

With rules 5 and 6 a session recorded and never confirmed (Resp lost, crash,
connection dropped right after the handshake) is never announced, so it
cannot raise anything; and the check is in the handshake, so an interrupted
session cannot skip it.

### 11.4 The alarm

The alarm comes only from two causes: the keys of the pair completed a
session or a handshake elsewhere (a copy of one side), or the archive of one
side went back beyond a session that side had recorded, confirmed or not. Lost packets, crashes, Resp dropped by whoever is in the middle and
sessions in the two directions never raise it. It shows as:

- **T refuses the announcement of R:** T marks the chain blocked (a
  restricting write), sends Resp with outcome 5 and closes. R checks the
  Resp as always; with outcome 5 it marks the chain blocked and shows the
  alarm.
- **R refuses the announcement of T:** R marks the chain blocked, sends as
  its first record one that carries BYE 6, and closes. T, on BYE 6, marks the
  chain blocked and shows the alarm.
- **Two Refuse in a row** (rule 4).
- **Chain already blocked on T:** to every new valid Init of that pair whose
  psk matches, T answers Resp with outcome 5 without writing anything, so R
  learns the alarm even if the first outcome 5 was lost; a psk that does not
  match is closed silently, without counting errors.
- **Busy chain, read-only handshakes, outcome 6**: on R the second outcome 6 that counts without
  a Resp with outcome 0 to 4 in between; on T the second Refuse of a chain
  within 60 s, read-only or not, the fourth read-only handshake within 60 s
  (not counting those behind a slow handshake: its chain write over 0.15 s,
  or over 0.8 s from its Init to the end of that write), and a fourth
  connection of the chain waiting for the first record of R after an outcome
  6. The details are in part 2.
- **Hello counter beyond the maximum + 2^24** on T (part 2).

Both sides show the alarm with its two possible causes. With the alarm T
also lowers the control permission of the pair from 2 to 1 (section
28.1).

### 11.5 One state for the two protocols

An alarm of WFSS marks the pair suspect in WFAS v3 too
(`wfas3_ext_suspect`), and a pair that WFAS v3 marked suspect (Reject,
unknown report, stale counter notice) is a blocked chain for WFSS. WFSS opens
nothing for a suspect pair, in either direction; the remedy is the
replacement of the pair in WFAS v3 (its 13.5, `replaces`), which makes new
static keys, a new K_fix and so new chains. To avoid raising it by
themselves, the archive is excluded from backups (section 6.1) and its key
is in the keystore of the system (section 6.2).

### 11.6 What it detects and what it does not

As section 39 declares (row "Limits of the alarm"): after a session made with a copy of
the keys of R and confirmed by T, the first handshake of the real R in which
R receives a Resp fails with the alarm before R writes the chain, whatever
interrupted sessions came in between; the same after an archive of R
put back beyond a session confirmed by T; after an archive of T put back
beyond a session confirmed by R, T refuses the announcement of R at the
first Init that reaches step 7. A copy used only in sessions that the other
side never confirmed leaves no trace, unless it keeps the chain busy while
the real R tries to enter; an archive put back by one session, the last,
that the other side had not confirmed, with no loss and no stop after it,
is indistinguishable from a crash before its write, and gives no alarm.

## 12. Ingress of T

Part 2 fixes the order of the checks on T and on R, the times and caps of
the entry, the Hello counters and the lane of the old counters, and the
behaviour of R between attempts. Every constant of part 2 is in Appendix
C.

### 12.1 Connections and sources

- T accepts a TCP connection on port 14114 only from a local address and
  only towards a local address (section 7.1), on an enabled interface
  (section 7.3). An IPv4 address inside IPv6 (`::ffff:0:0/96`) is turned
  into IPv4 before any check, cap or table. A connection from 169.254/16 is
  accepted only if its local address is in 169.254/16 too.
- **Source.** A source is one IPv4 address or one IPv6 address (all 128
  bits). A /64 prefix groups IPv6 sources only for the openings
  (section 12.3). On UDP, a source of WFAS v3 is a different source from
  the same address on TCP (section 15.2).
- The listening sockets have the options of section 7.4; the kernel hands
  a connection to T when its first data arrives (`TCP_DEFER_ACCEPT`).

### 12.2 Instants

- **Arrival of a message.** The instant at which the kernel received its
  last byte: T reads every message with reads that never ask for more bytes
  than the message still lacks, and takes the instant from the read that
  completes it (`SO_TIMESTAMPNS`, moved to `CLOCK_MONOTONIC_RAW` as section
  2 says). A message sent in several pieces arrives with its last piece,
  however far apart the pieces are.
- **Arrival of a connection.** The instant of its first data; a connection
  that the kernel hands over without data, after the wait of
  `TCP_DEFER_ACCEPT`, arrives when T accepts it.
- **Extra byte.** A byte that arrives after a message and before
  the answer of T to it (after the Hello and before the Challenge, after the
  Init and before the Resp or the Refuse) is a protocol error: the
  connection closes silently at the instant at which a failure of that
  message would close it (section 12.5), whatever the outcome of its
  checks, and T sends neither the Challenge nor the Resp nor the Refuse.
- **Ingress thread.** One thread accepts, reads, keeps the instants, the
  slots and the openings, sends the Challenges and closes; it computes no
  cryptography and has a timer slack of 1 ns (`PR_SET_TIMERSLACK`). The
  checks of steps 2 and 3 run elsewhere and return only their outcome.

### 12.3 Openings and eviction

- **Openings.** A connection counts in the openings while its Hello is
  incomplete, and again from its Challenge on, until its handshake ends;
  between a complete Hello and its Challenge (while T waits for the outcome
  of the checks or for the instant of the Challenge) it does not count and
  has only its slot. So the openings change only at fixed instants (an
  arrival, a Challenge, a closure, the end of a handshake), never at the end
  of a check. A connection waiting for its fixed-time closure does
  not count.
- **Caps of the openings.** At most 16 openings in all, 2 per source and 8
  per IPv6 /64 prefix. The caps are nested: source inside /64 inside the
  total.
- **Eviction.** When a connection that enters the openings finds a cap full,
  T picks the victim in the narrowest of the full caps that contain it:
  the oldest connection with an incomplete Hello, otherwise the oldest
  evictable connection with a Challenge. Closing it frees a place in the
  wider caps too. If there is no victim, the new connection does not enter:
  it is closed at its fixed instant (section 12.5) without a Challenge,
  even if its checks passed. Every entering connection causes at most one
  eviction. An eviction happens at the instant at which the connection that
  causes it enters (its arrival, or its Challenge).
- **Not evictable**: the connection of a new Hello on
  a free chain outside an opening pause (section 13.5), and its first twin
  (section 13.6), for 500 ms from its Challenge; then they stay until the
  deadline of the Init, evictable. From step 3 on, the connection that took
  the chain and a read-only connection, also while it waits behind a
  handshake in progress, until its Resp or Refuse, and after an
  outcome 6 until the first record of R or the end of its 2 s.
- **Evictable** until the tag of their Init: the connections of the lane,
  the twins after the first, a second new Hello of the same chain, and every
  Hello of a busy chain or arrived in an opening pause, twins included.

### 12.4 Slots and descriptors

- **Reserve.** At start T raises the soft limit of `RLIMIT_NOFILE` to the
  hard limit and keeps a reserve of 512 descriptors for everything else (the
  archive, WFAS v3, PipeWire, D-Bus, the sessions, at most two per chain,
  and the connections that cannot be evicted when they lose their slot, at
  most 208). The slots of the ingress take what remains, at most 4096. With
  fewer than 256 slots T does not open port 14114 and says so.
- **Slots.** Every connection takes a slot when it arrives,
  before any check, and keeps it until it closes or becomes a session
  (Resp with outcome 0 or 4): a session leaves the slots and lives in the
  reserve, and no arrival closes it.
- **Full slots.** The arrival of a connection frees the slot that arrived
  first: its connection closes at once, even if one of its checks is in
  progress, except a connection that cannot be evicted (section 12.3),
  which only loses its slot and goes on inside the reserve. There are
  at most 16 such connections in the openings plus 3 per chain waiting for
  a first record after an outcome 6 (section 16.2), 208 with 64 pairs.

### 12.5 Fixed instants

- **Hello deadline.** The Hello MUST arrive within 2 s of the arrival of the
  connection.
- **Challenge.** T sends the Challenge 10 ms after the arrival of the Hello,
  never earlier, whatever way the Hello took (forward hint, backward hint,
  slow search) and whatever entry key verified its mac1. If the
  checks end later, under a very heavy load, T sends it as soon as they end.
- **Init deadline.** The Init MUST arrive within 2 s of the Challenge.
- **Fixed-time closure.** Every closure without an
  answer of steps 1 to 4 happens 100 ms after the arrival of the message
  that causes it, or at the deadline that causes it, never earlier. The
  instant of a closure therefore tells neither which check failed nor
  whether mac1 verified. T closes such a connection with `SO_LINGER` set to
  0 at that moment (section 7.4), and reads nothing more from it.
- **Answer deadline.** T takes the chain, or answers read-only, only
  within 2 s of the arrival of the Init. An Init that waits beyond that, or
  that T looks at later (a stopped process, an extreme load), is closed
  without an answer at that deadline, without taking the chain and without
  counting in the alarms of T; it counts only in the cap of the read-only
  handshakes per source (section 16.1).

## 13. The Hello counter

### 13.1 On R

- n is the Hello counter of the chain that R opens: from 1, strictly
  increasing, never reused, below 2^63. The field "Hello counter" of the
  chain record on R is the limit L already written; R keeps in RAM the next
  value to use, `next`.
- **Blocks.** When R loads the chain, `next` = L + 1. Before
  R writes a Hello with n = `next` > L, R writes L := `next` + 31 with the
  procedure of rule 3 (section 6.6) and sends the Hello only after that
  write succeeded. After a crash R starts again from the limit written: it
  skips at most 32 values and never reuses one.
- R uses a new value for every Hello that it writes on an open connection,
  even if the Challenge does not arrive, because it cannot know whether T
  has already burned it.
- **Skip after silence.** After 3 attempts in a row on connections
  that opened without a Challenge, R sets `next` := `next` + 64, once,
  until it receives a Resp: this serves when its counter is among the last
  64 that T burned, for example after a rollback of the archive of R.
- **Maximum of T.** A Resp carries the highest counter T accepted on the
  chain (offset 34 of its payload, at most 2^62). R sets `next` := max(`next`,
  maximum + 1) and carries the new limit in the write of rule 3 that follows
  the Resp (with outcome 6, in a write of the counter alone). A maximum above
  2^62 closes without sending anything and without writing; the chain is
  then unusable on R until the pair is replaced, and the app asks to pair
  again.
- **End of the counters.** If `next` + 31 would reach 2^63,
  the chain is unusable on R: R opens nothing more on it and
  the app asks to pair again. An honest R never gets there.

### 13.2 On T

- T keeps in RAM, for each chain that it answers, the maximum m: the
  highest counter it accepted. m is also the field "Hello counter" of the
  chain record on T. Raising m is a restricting modification (section 6.6):
  it holds in RAM at once, even if its write fails.
- T writes m with the writes of rule 3 and, when only maxima changed, with
  one write of the whole archive at most once every 2 s. After a
  crash of T the Hellos burned in the last 2 s without another write become
  new again, once.

### 13.3 Hints

- For every chain that it answers, T keeps the hints of the 256 counters
  after m (m + 1 to m + 256, the forward hints) and of the last 64 burned (m
  - 63 to m, the backward hints; fewer while m < 64), each with its chain
  and its counter: with 64 pairs, 16,384 forward and 4,096 backward hints.
  T computes them at start and, when m moves, one HMAC for every counter
  that enters the forward window (counted in the cap of the tags with a
  hint, section 15.1). The hints of a chain are dropped when its pair
  becomes suspect or is erased.
- A forward hint tells T the chain and n without a search: T computes the
  tag of that chain only. A backward hint tells T the chain and n, so
  whether the Hello is recent or a twin. **With a forward or backward hint T
  does not read the masked counter**: n is that of the hint.
- **Slow search.** Only if mac1 verified and the hint is neither a forward
  nor a backward hint of a candidate chain: T tries the tag of the Hello on
  the candidate pairs, starting from one chosen at random (section 3.4) and
  going round in the order of the pair slots, and stops at the first that
  matches; at most 64 tags. Then it reads n from the masked counter (one
  HMAC).
- **Counter zero.** A counter of 0, which only the slow search
  can read, is a failure of the Hello, as a wrong tag.

### 13.4 Kinds of a Hello

A Hello whose tag verified is of one of these five kinds, by its n and the
maximum m of its chain before the Hello:

| Kind | Condition | What T does |
| --- | --- | --- |
| new | m < n <= m + 2^24 | burns n at once: m := n, as soon as the tag verifies, even if the chain is busy or a cap closes the Hello afterwards; opens the twin window of n for 2 s |
| twin | n = m, and the twin window of m is open (2 s from the burn) | the Hello that T has just accepted, arrived again: the lane (section 13.6) |
| recent | m - 63 <= n <= m, not a twin | a repeated Hello: closed |
| old | n <= m - 64 | the lane (section 13.6) |
| beyond | n > m + 2^24 | T blocks the chain with the alarm (a restricting write); the Hello goes through the lane |

On a blocked chain every Hello whose tag verified, whatever its n, goes
through the lane, so that the real R reaches step 4 and gets outcome 5.

### 13.5 Free and busy chain, opening pause

- **Free and busy.** A chain is free if no WFSS handshake of it is
  past the tag of its Init and none finished in the last 2 s; "finished" is
  the last event of that handshake on T (its Resp or Refuse sent, or its
  connection closed), and never before the end of its chain write: a handshake whose connection closes while its write is
  pending keeps the chain until that write ends, and the verdict on a slow
  holder (section 16.3) is taken then. Otherwise it is busy. A read-only
  handshake does not make the chain busy.
- A busy chain does not close a Hello: the Hello gets its Challenge, with
  the caps of its kind, and its connection stays evictable until the tag of
  its Init.
- **Opening pause.** When the connection of a new Hello, or
  of its first twin, ends after its Challenge without any connection having
  taken the chain, an opening pause of 2 s starts: during it, the Hellos of
  the chain that arrive are evictable until the tag of their Init, twins
  included. The lane and the other twins do not start a pause. A pause is
  not a finished handshake: at the tag of an Init it does not make the
  chain busy (step 3). Outside a pause the first twin takes the state of its
  new Hello.

### 13.6 Lane of the old counters and twins

- An old Hello, a twin, a Hello beyond the threshold and every Hello of a
  blocked chain get the Challenge, but their connection is evictable like
  one that has sent nothing, and does not reserve the chain: the chain goes
  to the first connection that passes the tag of its Init (step 3).
- **Exception.** The first twin of a new Hello cannot be evicted, as
  the new Hello, for 500 ms from its Challenge, unless it arrives in an
  opening pause.
- **Caps of the lane.** At most one Challenge of the lane every
  2 s per chain and per source, for the old Hellos, those beyond the
  threshold and those of a blocked chain. **Twins:** at most
  one twin per source and per chain within a twin window. Beyond these caps
  the Hello is closed at its fixed instant.

## 14. Order of the checks on T

T runs these steps in order for every connection; "close" means a closure
without an answer at the fixed instant of section 12.5, unless the step
says otherwise.

1. **Connection** (section 12.1); slot (section 12.4); openings (section
   12.3).
2. **Hello**, within 2 s of the connection, with the exact header:
   - **mac1** (section 8.3): first with the current entry key, then with
     each older or guest key that some pair still holds (section 4.2), in
     the order of their indexes, stopping at the first that verifies. The
     key that verifies decides the candidate pairs. None: close. Each key
     tried costs one HMAC in the mac1 cap (section 15).
   - **Hint** among the forward hints of the candidate chains, then among
     their backward hints; otherwise the slow search (section 13.3).
   - **Tag of the Hello**: one HMAC, for the chain of the hint; in the slow
     search, one per candidate pair. Wrong tag: close.
   - **Kind of n** (section 13.4): recent closes; beyond blocks the chain.
   - **Chain** (section 13.5) and the caps of the lane and of the twins
     (section 13.6).
   - Then T sends the Challenge at its fixed instant. The chain is not
     reserved here.
3. **Init**, within 2 s of the Challenge, with the exact header and a mac1
   that verifies with the same key as the mac1 of the Hello; then h_noise
   and the tag of the Init, one HMAC, for the pair of step 2 (section 8.6).
   Otherwise close. **Only now T reserves the chain** for this connection,
   if it is still free: no other connection of the chain has passed the tag
   of its Init and no handshake of it finished in the last 2 s; an opening
   pause does not count. Otherwise the connection goes on read-only (step
   4). **Handshake in progress:** if the chain is held by a handshake
   past the tag of its Init that has not finished, the connection waits for
   it to finish and then goes on read-only, within the answer deadline
   (section 12.5). From here the connection that took the chain cannot be
   evicted, and the other connections of the chain that were waiting become
   evictable again. The caps of section 15 apply to every HMAC of steps 2
   and 3 and to the handshake as a whole.
4. **Chain**: the one reserved at step 3, or, for a read-only connection,
   the chain of its Hello.
   - **Blocked chain:** T runs steps 5 to 7 without writing anything; if
     the psk matches it answers a Resp with outcome 5; if not, it closes
     without counting errors.
   - **Busy chain, read-only:** section 16.
5. **psk** (rule 1, section 11.3; I2 to I4 of section 9.3): cur, then cand
   if it is not zero; the check is the AEAD tag of e1. Neither: errors :=
   errors + 1, written before the Refuse leaves (rule 4), and a
   Refuse (section 8.8); if that write fails, close silently. Two Refuse in
   a row block the chain (section 16.3).
6. **ML-KEM key and static DH.** The input check of FIPS 203 on the
   encapsulation key (section 3.3); then es and ss in one call to the
   library (section 5.2, I5 and I6); an all-zero output closes.
7. **Payload of the Init** (section 8.6): otherwise close. Then **the
   announcement of R** (rule 5): if it is not accepted, the chain is blocked
   (a restricting write), T answers a Resp with outcome 5 and closes.
8. **Decision and write.** The outcome is the first that holds in the order
   5, 6, 2, 1, 3, then 4 or 0 (5 and 6 come from steps 4 and 7; 2, 1,
   3, 4 and 0 from the state of the application: permissions, viewers,
   pause after a no, guest, a grant in progress). With outcome 0 to 4 T
   writes the chain (rule 2 and rule 3: cur, cand, history, anchor, errors
   := 0, the maximum of section 13.2) and sends the Resp only after that
   write succeeded; if it fails, close silently. With outcome 0 or 4, at
   the Resp, T closes with BYE 0 the session of the same chain that is not
   yet confirmed, if there is one. After a Resp with outcome 1, 2, 3
   or 5 T closes at once; after outcome 6 it waits only for a BYE 6
   (section 16.2).

The ML-KEM implementation is constant time (section 3.3) and every
comparison of a MAC, a tag, a hint or a fingerprint is constant time.

## 15. Caps of the entry

### 15.1 Three caps per second, and the handshakes

The caps are counted in HMACs per second, measured on the slowest supported
device after the caps that the library of WFAS v3 keeps by itself (its 7.2
and 15), for example 20,000 HMACs per second for WFSS; an implementation
takes them as parameters. Each cap
is shared, in each second, in equal parts among those that ask in that
second; who asks less than its share leaves the rest to the others:

| Cap | Shared among | Counted there |
| --- | --- | --- |
| mac1 | sources, in two parts (section 15.2) | every key tried on every Hello, even on one without any key |
| tags with a hint | chains | the tag of a Hello with a forward hint; the hints that enter a forward window; the HMACs of the Init (mac1, h_noise and tag) of a new Hello |
| slow search | sources | the tags and the counter of a Hello with a backward hint or with no hint; the HMACs of the Init of the lane and of the twins |

The WFSS handshakes (steps 5 to 8, read-only ones included) have a cap of
their own, in handshakes per second, shared among the sources as the mac1
cap. Beyond a cap: close.

**Realization of the share.** A request that a cap cannot
serve at once waits in a queue of its source (of its chain, for the cap of
the tags with a hint). The queues of a cap are served one request at a
time, in round-robin order, at the rate of the cap. A request not served
within 1 s of the arrival of its message is dropped, and its connection is
closed at the fixed instant of its message. So a source that asks once in a
second is served within that second while the sources that ask are fewer
than the cap, whatever the others ask.

### 15.2 The mac1 cap of the two protocols

- The mac1 of WFSS and that of WFAS v3 share one cap. The cap has two
  parts: one for the TCP sources (the Hellos and Inits of WFSS) and one for
  the UDP sources (the datagrams of WFAS v3 that the library checks with
  mac1: Probe, ProbeReply, CookieRequest and Init). Each part is at least
  half of the cap and is shared among the sources of its class that ask in
  that second; what a class does not use in a second goes to the other.
- The caller passes a datagram of WFAS v3 to the library only within the
  share of its source, at the cost of 1 + k HMACs, k being the older and
  guest entry keys in use; beyond it the datagram is dropped before the
  library, as a loss.
- A TCP source in 169.254/16 counts only towards a local 169.254 address.

## 16. Read-only handshakes and the alarm on T

### 16.1 Read-only handshake

If the chain is not blocked but is busy at the tag of the Init, T runs
steps 5 to 7 on a copy of the state of the chain and writes nothing, except
an alarm:

- a psk that does not match gets a Refuse, which counts only in the window
  of section 16.3, not in the errors of the chain;
- an announcement of R that is not accepted is the alarm of step 7 (chain
  blocked, written, and outcome 5);
- otherwise a Resp with outcome 6: the confirmation of T (offset 18) and its
  maximum (offset 34), every other byte zero (section 8.7).

At most one read-only handshake per chain and per source every 2 s, counted
from the Init of the previous one; beyond it, close.

### 16.2 After an outcome 6

- After a Resp with outcome 6 T waits at most 2 s for the first record of
  R. If it carries BYE 6, T blocks the chain and shows the alarm; any other
  frame, or no record, closes.
- At most three connections per chain wait for that record. When a
  connection gets an outcome 6 and its chain already has three waiting, T
  stops waiting for the oldest, closes it **and blocks the chain with the
  alarm**, with a restricting write.

### 16.3 The alarm of T

T keeps in RAM, for each chain, the Refuse of the last 60 s, read-only or
not, and the counted read-only handshakes of the last 60 s, on the boot
clock (section 2):

- the second Refuse within 60 s, even with a successful handshake in
  between, blocks the chain with the alarm;
- errors = 2 in the chain record (two Refuse in a row, rule 4) blocks it;
- the fourth counted read-only handshake within 60 s blocks it;
- **slow holder.** A read-only handshake is not counted if the handshake
  that held the chain was slow on T: more than 0.8 s from the arrival of
  its Init to the end of its chain write, successful or not, or a write of
  that chain longer than 0.15 s from its start to its end. In that case the
  application on T says that the archive is slow.

Blocking a chain is a restricting write (section 6.6): it holds in RAM at
once, and the alarm goes out even if the write fails.

## 17. R

### 17.1 Attempts and the gesture

- R opens a session only for an explicit gesture of the person on R, with R
  unlocked; never automatically and never in the background.
- **Retries.** The attempts that R makes by itself, after an
  outcome 6, a closure without an answer, the deadline of the Resp or a
  Refuse after which rule 4 asks to try cur, belong to the gesture that
  started them: R makes them only with the application in the foreground
  and R unlocked, at most for 120 s from the gesture, showing that it is
  trying again, and the person can stop them; then it waits for a new
  gesture.
- R makes one attempt at a time on a chain, and opens nothing on a blocked
  chain or for a suspect pair.

### 17.2 One attempt

1. R opens a TCP connection to port 14114 of T (the address of section
   17.5) and, as soon as it is established, sends the Hello in one write,
   with a new counter (section 13.1).
2. The Challenge MUST arrive within 5 s of the Hello, with the exact header;
   otherwise R closes. A byte other than a Challenge closes.
3. R builds the Init (section 9.3, I1 to I7, then h_noise, the tag and
   mac1) with the psk of rule 1 (cand if not zero, otherwise cur; cur after
   a Refuse of cand, rule 4) and sends it in one write.
4. The Resp or the Refuse MUST arrive within 30 s of the Init: T
   writes the chain before the Resp, and a slow disk takes seconds.
5. **Checks of a Resp, in order:** header; MAC of T; ee (an all-zero output
   closes); the AEAD tag of ekem1; decapsulation; se (an all-zero output
   closes); the payload (section 8.7, with A not above the largest datagram
   of R, the flows granted only among those asked, the codec one that R
   decodes, D not above the largest datagram of R, and the maximum of T not
   above 2^62). Any failure closes without sending and without writing; a
   maximum above 2^62 also makes the chain unusable (section 13.1). **Checks of a Refuse:** the header, reason
   1, reserved bytes zero, and the MAC of T on the Refuse; any failure
   closes without writing.

### 17.3 Outcomes on R

- **Outcome 5:** R blocks the chain (a restricting write) and shows the
  alarm.
- **Otherwise, the announcement of T** (rule 5) is checked first: if it is
  not accepted, R blocks the chain, sends as its first record one that
  carries BYE 6 (part 3), and closes.
- **Outcome 6:** R does not write the chain, except the
  counter (section 13.1); the outcome counts as a failure for the waits
  (section 17.4); it does not reset the errors of rule 4; R closes and tries
  again by itself (section 17.1). The second counted outcome 6 without a
  Resp with outcome 0 to 4 in between is the alarm: R blocks the chain,
  sends a first record with BYE 6, and closes. **An outcome 6 after an
  unseen attempt** is not counted: if in the last attempt of the
  chain in which R sent the Init R saw neither a Resp nor a Refuse, the
  outcome 6 may come from that Init, which T finished late. The count and
  the "unseen" mark are in RAM, per chain.
- **Outcomes 0 to 4:** R writes the chain (rule 2 and rule 3: cur, cand,
  history, anchor, errors := 0, the counter), and only after that write
  succeeded it sends its first record (part 3). The counted outcomes 6 and
  the rule 4 retry are reset. With outcomes 1, 2 and 3 T has already closed,
  and the first record is lost: the chain is in step anyway.
- **Refuse:** errors := errors + 1 is written before R sends anything more
  on the chain (rule 4); at errors = 2 R blocks the chain and
  shows the alarm. If R used cand, the next attempt uses cur.
- **No answer** (closure, reset, a deadline of section 17.2): the attempt is
  unseen if R had sent the Init; it counts as a failure for the waits.

### 17.4 Waits between attempts

- **After the end of an attempt.** Between two attempts on the same chain
  R waits at least W = min(2100 ms x 2^k, 30000 ms) plus a random delay U
  from 0 to 999 ms (whole milliseconds from the kernel generator), counted
  on `CLOCK_MONOTONIC_RAW` from the instant R saw the end of the previous
  attempt (closure, Resp or Refuse). k is the number of failed attempts in
  a row on the chain since the last Resp with outcome 0 to 4 or the last
  gesture; a failed attempt is one that did not end with a Resp with
  outcome 0 to 4. The 100 ms above the 2 s of T cover raw clocks 1% apart
  and the closure of T right after a Resp.
- **After an unseen attempt.** After an attempt in which R sent the Init
  and saw neither a Resp nor a Refuse, R sends the next Hello of the chain
  not before 5 s from the Challenge it received: the Init deadline of T,
  the 2 s of the busy chain, and 1 s of margin, which covers up to about
  0.9 s of work of T between the Init and the Resp.
- Both waits hold between any two attempts of the chain, also with a new
  gesture in between, which resets only k.

### 17.5 The address of T

- **Remembered address.** R keeps in RAM, never on disk, the address of T
  of its last session confirmed with T (section 11.2), and forgets it when
  its own network changes (its interface, its address or its gateway) and
  when the application closes.
- **Choice.** At each attempt R asks the library for the probes of WFAS v3
  (section 7.3). If within 300 ms a verified answer of the probes arrives,
  R opens towards the address it gives. Otherwise, if R remembers an
  address of T, it opens towards that address on port 14114 and sends its
  Hello there without waiting longer for the probes. A verified answer of
  the probes always decides: if it arrives later with another address and
  R has not yet sent the Init towards the remembered one, R closes that
  attempt, which does not count among the 8 below, forgets the remembered
  address and opens towards the address of the probes, with the usual
  waits (that next attempt goes straight to the address of
  the answer). **Only the first answer:** only the first verified answer
  to each probe counts, and it only moves R away from the remembered
  address.
- **At most 8 Hellos** in a row towards the remembered address without a
  Resp; then R forgets it. Only connections that establish count.
- **Address seen by T.** R remembers an address as that of T only if
  the address and the port that T writes in the payload of the Resp (bytes
  42 to 59) are those towards which R opened the connection, compared after
  turning an IPv4 address inside IPv6 into IPv4. If they differ, the
  session goes on, but R does not remember that address, forgets the one
  that brought it there, and the application says that T was reached
  through another device.
- **On T.** T writes in the Resp the local address and port of the
  connection as `getsockname` gives them, an IPv4 address inside IPv6
  turned into IPv4 and written in the last 4 bytes with the first 12 zero,
  with no scope (section 8.7).

## 18. Control channel: records

After the handshake the TCP connection carries only records of **exactly
256 bytes**, at a rate fixed at the start of the session that does not
change until its end. There is no length field and there are no shorter
records: whoever listens sees the same stream whatever is inside.

### 18.1 The record

| Element | Value |
| --- | --- |
| Size | 256 bytes: 240 of ciphertext and 16 of tag |
| Cipher | ChaCha20-Poly1305, key `wfss1 ctl r2t` (records of R) or `wfss1 ctl t2r` (records of T), section 10 |
| Nonce, 12 bytes | `00 00 00 00` followed by the counter as u64 (big-endian, as every nonce of WFSS); the counter starts at 0 in each direction and starts again at 0 after every rekey |
| Associated data | none: the counter and TCP give the order. No field is outside the ciphertext; a future field that had to travel in clear would go into the associated data |
| Limit | at 2^60 records in a direction the session closes; the rekey comes long before |
| Rate T to R | one record every 100 ms on the raw monotonic clock of T, from the first record of R; before it, after the Resp, only the first record of T, which carries no PING |
| Rate R to T | every 10 ms for the whole session if the Resp granted bit 2 of the flows (control possible), otherwise every 100 ms, on the raw monotonic clock of R, from the first PING of T; before it, only the first record of R |
| Silence | no valid record for 3 s, or an echo stopped for 3 s (section 20): the session closes with BYE 5. Both count from the first record of R: T waits for it at most 30 s from the Resp, and R counts the silence of T from its own first record. After 30 s without the first record of R, T closes without any record, since until it arrives T sends nothing more |
| Record reserve on T | 3.5 s of the rate of R (350 records at 10 ms, 35 at 100 ms), full at the start of the session, refilled 2% faster than the rate (102 or 10.2 records per second) on the raw monotonic clock of T; every valid record of R takes one, and a record that finds none closes with BYE 4 |
| Record reserve on R | the same in the other direction: 35 records, full at the start, refilled 2% faster than the rate of T (10.2 records per second) on the raw monotonic clock of R; every valid record of T takes one, and a record that finds none closes with BYE 4 |

**The first records.** T sends its first record right after the
Resp with outcome 0 or 4; it carries no PING. R sends its first record as
soon as the write of rule 3 succeeded (section 11); it carries no PONG,
because no record of T with a PING has reached it yet. A side verifies the
first valid record of the other and confirms the session (rule 6); a first
record that carries BYE 6 does not confirm. Until the first record of R
arrives T sends nothing more on the control channel and nothing on the
media.

**Turns.** The turns of a side are the instants s + k x p on
its raw clock, k = 0, 1, 2, ..., where p is its period (100 ms for T; 10 ms
or 100 ms for R) and s is the instant of the event that starts its rate:
for T the arrival of the first record of R, for R the arrival of the first
record of T that carries a PING. A record leaves only at its turn, never
before, and at most one per turn; if at its turn the socket does not accept
data, the turn is skipped and is not made up later. **A record is never
written in part:** if the socket accepts only part of it, the rest
leaves as soon as the socket accepts it, before any other record, and the
skip of a turn applies only to starting a new record; otherwise a new
record in the middle of an old one would break the stream, and the tag
would fail. So records do not pile up in the send buffer and a command does
not wait behind old records. When there is nothing to say a record is all
PADDING. A wrong tag closes the connection without anything more. Because
the nonce is the counter, a record reordered, repeated or removed makes the
tag fail: on the control channel there is no reordering, only closure.

The fast rate holds from the start to the end of the session, also when
nobody controls: whoever listens learns at most that this session could
control, not when it does (section 39). It costs about
240 kbit/s from R to T with TCP and IPv4 (236.8 without TCP timestamps,
246.4 with them), about 250 with IPv6, ACKs excluded.

### 18.2 Clocks and buffers

The rates and the reserves are counted on `CLOCK_MONOTONIC_RAW` (outside
Linux, the monotonic clock that the system does not correct).
`CLOCK_MONOTONIC` changes its frequency with the corrections of NTP, and
chrony by default may change it by up to 83,333 ppm; the raw clock follows
only the crystal, which errs by tens of ppm, at worst by a few hundred.
**Two honest clocks** are two raw clocks whose ratio of frequencies lies
between 0.99 and 1.01, however it is measured.

The reserve is refilled 2% faster than the rate, that is with twice that
margin (with a margin equal to the tolerance, an honest R at exactly
1%, measured on the clock of R, emptied the reserve in about 10 hours), and
holds a burst of 3.5 s. An honest R never exceeds it: it sends at most one
record per turn; none of its records arrives more than 3 s after it left,
without the session having already closed for a stopped echo (section 20);
and its first record, which leaves before any PING, is the only one it
sends without having received one. In an interval of L seconds at most 101
x (L + 3) + 1 = 101 x L + 304 records of R reach T, against the 350 + 102 x
L of the reserve (at 100 ms, 10.1 x L + 31.3 against 35 + 10.2 x L). **The
reserve on R** holds an honest T in the same way: T sends at most one record
per turn, and closes when its echo has stopped for 3 s, so in L seconds R
receives at most 10.1 x (L + 3) + 2 records of T, the record with BYE
included, against 35 + 10.2 x L. To a hostile R the reserve takes away the
speed of the network: beyond the rate, at most 350 records in the whole
session, then BYE 4; this also bounds the records that T must decrypt.

Both sides set `TCP_NODELAY` and `TCP_NOTSENT_LOWAT` of 512 bytes (two
records) on the socket of the control channel: with the default of the
kernel, records not yet sent can stay queued for seconds.

## 19. Frames inside the record

### 19.1 Format

The 240 bytes in clear are a sequence of frames `type u8, length u8,
content`. Type `00` is PADDING: from there to the end of the record every
byte is zero.

These close the session with BYE 4:

- an unknown type, or a type in the wrong direction;
- a length other than that of the type, a frame that runs past the end of
  the record, a padding byte that is not zero;
- two frames of the same type in the same record, except the commands `01`
  to `08`;
- a value outside the limits written for its field;
- a frame out of order (section 19.2).

No frame is split across two records, except REKEY_PART and TEXT, which say
so in their fields. Type `20` is not used: a frame `20` closes as every unknown type.

### 19.2 Order and precedence

Inside a record the frames are in this order. A sender with more frames
ready than fit in 240 bytes takes them in this order while they fit; those
that remain go to the next record, before the new ones of the same type.

- **T to R:** CONTROL_STATE, PING, REKEY_PART, ENTRY_KEY_ACK, VIEW_STATE,
  PATH, GROUP, CONFIG, AUDIO_PARAMS, ENTRY_KEY, PREFS, STATE, CLOCK.
- **R to T:** CONTROL_ACK, PONG, REKEY_PART, ENTRY_KEY_ACK, AUDIO_ACK,
  GROUP_ACK, CONTROL_RELEASE, CONTROL_REQUEST, ENTRY_KEY, PREFS, then the
  commands `01` to `08` in the order in which R produced them.
- **End:** a record with BYE carries only BYE, preceded by FORGET when the
  reason is 8, and then PADDING; after sending it the sender closes.

With this order the frames that a rule wants in the next record always fit:
CONTROL_ACK and PONG of R, CONTROL_STATE and PING of T, and one piece of the
rekey in every record of a rekey. The fullest record of T with a piece is
CONTROL_STATE, PING and the piece, 5 + 6 + 225 = 236 bytes; that of R is
CONTROL_ACK, PONG and the piece, 4 + 6 + 225 = 235, and leaves room for
RELEASE_ALL. The other frames may slip by a few records: their rules say so
("in the first record in which it fits"), and none of them has a deadline
shorter than one second.

### 19.3 Types

| Type | Name | Direction | Length | Content |
| --- | --- | --- | --- | --- |
| `00` | PADDING | both | - | zeros to the end of the record |
| `01` to `08` | commands | R to T | see part 5 | MOUSE_ABS 4, MOUSE_REL 4, BUTTON 2, SCROLL 4, KEY 3, TEXT 1 + n (n from 1 to 220), RELEASE_ALL 0, VIDEO_WANTED 1; their contents and rules are in part 5 (section 33) |
| `21` | CONFIG | T to R | 9 | configuration u8, codec u8, width u16, height u16, rotation u8 (0 to 3), nominal fps u16 |
| `22` | STATE | T to R, every second | 24 | section 19.7 |
| `23` | PREFS | both | 44 | section 19.8 |
| `24` | CLOCK | T to R, every second | 16 | video capture instant u64 (microseconds), audio sample position u64, both with the origins of the session (section 21) |
| `25` | AUDIO_PARAMS | T to R | 12 | epoch u8, channels u8 (1 or 2), frame duration in ms u8 (10 or 20), reserved u8 (zero), bitrate u32 (one of the six of section 8.7), A u16, A multicast u16 |
| `26` | AUDIO_ACK | R to T | 1 | epoch accepted |
| `27` | REKEY_PART | both | 3 + n | phase u8 (1 from R, 2 from T), piece u8 (from 0), pieces u8, n bytes of the message, n from 1 to 220 |
| `28` | VIEW_STATE | T to R | 1 | 0 waiting for consent, 1 granted, 2 refused |
| `29` | GROUP | T to R | 100 | parameters of the multicast group, part 4 ("Piu' spettatori") |
| `2A` | GROUP_ACK | R to T | 8 | group u32, epoch u32 accepted |
| `2B` | PATH | T to R | 1 | path of the media for this viewer: 0 unicast, 1 multicast for the flows that the group carries, the others in unicast |
| `2C` | ENTRY_KEY | both | 32 | the current entry key of the sender (WFAS v3 9.4); never in a guest session (section 19.9) |
| `2D` | ENTRY_KEY_ACK | both | 8 | first 8 bytes of SHA-256 of the key received, after writing it; never in a guest session |
| `2E` | FORGET | both | 0 | the sender removed the pair (WFAS v3 9.4): the application of the receiver removes it, unless its user decides to keep it; precedes BYE 8 in the same record; never in a guest session |
| `2F` | BYE | both | 1 | reason: 0 normal, 1 rekey failed or missed, 2 busy, 3 permission withdrawn or refused, 4 protocol error, 5 silence, 6 suspect keys, 7 removed by T, 8 pair removed or replaced |
| `30` to `33` | the grant of control | see part 5 | | CONTROL_REQUEST R to T 0, CONTROL_STATE T to R 3 (state u8, epoch u16), CONTROL_RELEASE R to T 0, CONTROL_ACK R to T 2 (epoch u16); their rules are in part 5 (sections 29 and 30) |
| `34` | PING | T to R, in every record except the first of the session and the one with BYE | 4 | random value, different from those of the PINGs still unanswered (section 20) |
| `35` | PONG | R to T | 4 | the value of the last PING received, once, in the first record that R sends after receiving it (section 20) |

The limits of the fields of the frames of parts 4 and 5 (GROUP, the
commands, the grant) are written there; every other field of this table is
checked against the limits written here and in sections 19.4 to 19.9.

### 19.4 Consistency of CONFIG

The codec is one that R decodes: 1 (H.264), or 2 (H.265) if R said so in
its Init; T may move between the two with a CONFIG (section 26);
width and height between 16
and 8192, within the maxima of the Init of R and at most 36,000,000 pixels;
fps within the maximum of R if R gave one. T sends a CONFIG at most every
2 s, for any reason (sizes, scale, fps), except for a change of the geometry
of the monitors or of the codec; these too count in the bucket
of the CONFIGs of T. **The buckets of the CONFIGs:** every CONFIG
that R receives takes a token of a bucket of 20, full at the start of the
session, with two tokens back each second on the raw clock of R; a CONFIG
that finds no token closes with BYE 4. T keeps a narrower bucket for its
own CONFIGs, 10 tokens with one back each second, and never goes beyond
it: a CONFIG that finds no token waits for one in the queue, even for a
change of geometry, so an honest T never reaches the limit of R, even with
clocks 1% apart. A change of codec makes R start a new decoder child
(section 36.8); the 7th change of codec within 60 s on R closes with BYE
4 (an honest T changes codec at most twice in 60 s, section 26). T sends on the media frames of
a new configuration only after it sent the record with its CONFIG; R keeps
for at most 500 ms the frames of a configuration number that it has not yet
seen in a CONFIG, within its limits of frames waiting, and then drops them
without closing: TCP and UDP do not arrive in the same order, and the
CONFIG may slip by a few records (section 19.2). The descriptor of the
keyframe must carry the same values. The parameter sets do not travel in
CONFIG: they are in the keyframe.

### 19.5 Consistency of the audio, and its epochs

- A = bitrate x duration / 8000 + 56 and A multicast = bitrate x duration
  / 8000 + 188, exact; A not above the largest datagram of the Init of R,
  and A multicast not above that of R if R is in the group. R closes with
  BYE 4 an A or an A multicast above its own maximum. Without audio
  AUDIO_PARAMS is not sent.
- The epoch is one for the encoder of T, from 0 to 255 and then 0 again,
  the same in unicast and in the group. T gives it to every session with
  audio in an AUDIO_PARAMS, with the parameters of the Resp or with those in
  force if they changed meanwhile, in the first record after the first
  record of R (with outcome 4, after VIEW_STATE 1) and before the first
  AUDIO: R learns it only from there.
- A change holds from the new epoch: T sends AUDIO_PARAMS with the new epoch
  to every session with audio and moves to the new epoch when all have
  answered with AUDIO_ACK, or after 2 s, as for the key of the group. One
  change at a time: T does not announce a new epoch before it has moved to
  the previous one, so two epochs are enough for R. An AUDIO_ACK of an epoch
  that T has not sent to that session closes with BYE 4.
- R keeps the parameters of the last two epochs announced, and drops
  silently, after the tag and without closing, an AUDIO of another epoch and
  every AUDIO before its first AUDIO_PARAMS: UDP and TCP do not arrive in
  the same order, and a slow viewer, or one that does not answer, loses only
  its own audio until it answers.
- How T chooses the parameters is in part 4 ("Piu' spettatori", audio): an
  allowed choice always exists, because the smallest A is 136 bytes and the
  smallest A multicast 268, both under the smallest declarable datagram of
  576.

### 19.6 VIEW_STATE and the time before consent

- With outcome 4 in the Resp, T sends no media until it sends VIEW_STATE 1.
  With 2, BYE 3 follows. No answer of the person within 30 s counts as 2;
  the 30 s count from the appearance of the question, also for a session
  that attaches to a question already shown.
- Before VIEW_STATE 1 T sends nothing that depends on the screen or on the
  other viewers: no STATE, CLOCK, CONFIG, AUDIO_PARAMS, PATH, GROUP or PREFS,
  and no media. STATE and CLOCK start, every second, from VIEW_STATE 1, and T
  sends CONFIG and AUDIO_PARAMS before the first media. R closes with BYE 4
  any of these frames that arrives before VIEW_STATE 1 in a session with
  outcome 4: in the same record VIEW_STATE comes before all of them (section
  19.2), so an honest T never does it.
- **A viewer that waits does not touch the others:** the maxima of
  its Init (sizes, fps, largest datagram, H.265), its PREFS and its
  recoveries count for the others only from its VIEW_STATE 1. With outcome 4
  the Resp carries the values that the session would have alone (the best
  codec that R decodes, the highest audio parameters that fit in its
  maximum), which depend neither on the other viewers nor on the screen; at
  the yes T sends it CONFIG and AUDIO_PARAMS with the values in force before
  the first media.

### 19.7 STATE, 24 bytes

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 4 | video bitrate, bit/s |
| 4 | 2 | fps |
| 6 | 1 | scale in percent, 10 to 100 |
| 7 | 1 | flags: bit 0 starved, bit 1 paused, bit 2 this viewer slows the group down; other bits zero |
| 8 | 2 | width |
| 10 | 2 | height |
| 12 | 4 | estimate of the bandwidth towards this viewer, bit/s |
| 16 | 4 | audio bitrate, bit/s |
| 20 | 2 | loss towards this viewer, per thousand (0 to 1000) |
| 22 | 2 | round trip towards this viewer, in units of 100 microseconds |

### 19.8 PREFS, 44 bytes

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 1 | profile: 0 no request, 1 reading, 2 frame rate, 3 smooth |
| 1 | 13 | scale |
| 14 | 13 | fps |
| 27 | 13 | bitrate |
| 40 | 4 | audio bitrate u32: 0 no request, otherwise one of the six values allowed (section 8.7) |

Each field of 13 bytes is mode u8, fixed u32, minimum u32, maximum u32. Mode
0: no request, the rest zero. Mode 1: automatic, fixed zero, minimum not
above the maximum, maximum 0 meaning no ceiling. Mode 2: fixed, minimum and
maximum zero. One way only to write each request. T applies PREFS at most
every 500 ms and answers every viewer with the values in force. With several
viewers, how they combine is in part 4.

### 19.9 Entry keys and FORGET in a session

The entry key is one for WFAS v3 and WFSS, and WFAS v3 governs it (9.4).
A new key of a side reaches the peer with ENTRY_KEY in any session of the
pair, of WFAS v3 or of WFSS, once per session, until ENTRY_KEY_ACK arrives
with the first 8 bytes of its SHA-256 (WFAS v3 repeats it in every packet
because it travels on UDP; TCP loses no records, and a session that ends
before the ACK sends it again in the next one). The receiver writes the
record with the new key before it answers (the library: section 6.1,
`wfas3_ext_entry_key_in`, `wfas3_ext_entry_ack_in`, `wfas3_ext_forget_in`).

**Limits of the receiver:** at most one ENTRY_KEY per session and
per direction; a second one, even with the same key, closes with BYE 4; a
key equal to the one already written gets ENTRY_KEY_ACK without any write.
An ENTRY_KEY, an ENTRY_KEY_ACK or a FORGET from a guest, or towards a guest,
closes with BYE 4: the guest pair has no entry key to confirm nor a record
to erase, and ends with a local command. So a peer makes the other write at
most one key per session.

**Limits of the sender:** an ENTRY_KEY_ACK closes with BYE 4
when this side sent no ENTRY_KEY in the session, when its 8 bytes are not
the first 8 bytes of SHA-256 of the key sent, and when it is the second of
the session. So a peer makes the other call `wfas3_ext_entry_ack_in` at most
once per session, and only for the key sent.

### 19.10 BYE

A record with BYE carries only BYE, preceded by FORGET when the reason is 8,
and then PADDING (section 19.2); after sending it the sender closes the
connection, and the receiver closes it on reading it. A record of T with
BYE carries no PING. A first record of R with BYE 6 is the alarm of
rule 5 on R (section 11.4): T marks the chain blocked and shows the alarm.
A BYE leaves at the next turn of its sender; one that the socket has not
taken within 1 s, or that would leave before the rate of its sender has
started (the first records), is not sent, and the side closes without
it. A frame of a flow that the session does not have (CONFIG
without video, AUDIO_PARAMS without audio) closes with BYE 4.

## 20. Echo

- **PING.** T puts in every record of its own, except the one with BYE and the first of the session, a PING with 4 random bytes,
  from a cryptographic generator and different from those of the PINGs
  still unanswered, and remembers when it sent it, on its raw clock.
- **PONG.** R, in the first record that it sends after receiving a record of
  T with a PING, puts a PONG with the value of the PING of that record (the
  first record of T carries none, so the first record of R carries no PONG); if meanwhile more than one arrived, only that of the last. A PONG
  also answers every PING sent before its own. A PONG with a value that T
  did not send, that was already answered, or that is older than the last
  one answered closes with BYE 4. T compares a PONG only with the PINGs
  still unanswered, which are at most 31, because beyond 3 s of stopped
  echo the session is already closed.
- **Age of the echo.** On T, e = now - the sending instant of the most
  recent PING that got an answer; before the first answer, the instant of
  the first PING. T updates e with the PONG of a record before it looks at
  the other frames of the same record. The round trip of a PONG is its
  arrival minus the sending of its PING.
- **Why it is enough.** R puts in a record only the PONG of a PING already
  received, and TCP delivers the records in order; so every record of R,
  with the commands it contains, left after R had received a PING sent by T
  at most e before. The age of the echo bounds the age of every record on
  the clock of T without comparing clocks, without references to calibrate
  and without assumptions on the drift: it holds with any correction of NTP
  and from the first record of the session. A hostile R can answer late,
  that is make itself look slower, not faster: to answer earlier it would
  have to guess 32 bits, and a mistake closes.
- **Stopped echo.** e beyond 3 s closes the session with BYE 5, as silence.
  So no record of R arrives more than 3 s after it left: a record that left
  at the instant x and arrives at the instant y finds, just before it
  arrives, e > y - x, because the last PONG that arrived was in a record that
  left before x. The record reserve rests on this (section 18.2).
- **Cost.** 6 bytes in every record of T and 6 bytes in one record of R
  every 100 ms. In exchange T knows the round trip of the control channel of
  every viewer, which also goes into STATE.

## 21. Origins of the clocks

Every value of time or of position that a side sends (the 32-bit sending
instant of the datagrams, the 64-bit capture instants in VIDEO, AUDIO and
CLOCK, the positions of the audio samples) is the value of its clock plus a
random origin chosen by that side at the start of the session, one for the
instants and one for the positions of the samples, 64 bits each, from a
cryptographic generator; the 32-bit values are the low 32 bits of the sum
(wrapping). The differences, which are the only things needed, do not
change; the absolute value no longer says how long the machine has been on
nor what time it is, and is no longer a stable identifier across sessions
and pairs. The rekey does not change the origins.

## 22. Rekey

- **End of a rekey.** For T, the first valid record of R with the new keys;
  for R, the first valid record of T with the new keys. For the handshake
  the same holds with the first valid record of the other side. Each side
  measures its own times from its own event of end; the two events are at
  most one round trip plus one record interval apart.
- **Who and when.** R starts it 120 s after the end of the previous one (or
  of the handshake), plus a random phase between 0 and 30 s chosen per
  session. T enforces the limits: a rekey started (first piece received)
  less than 90 s after the end of the previous one closes with BYE 4; if
  210 s after the end of the previous one another has not ended, T closes
  with BYE 1. A device never computes more than one rekey at a time.
- **Noise.** Name `Noise_NNhfs+psk0_25519+MLKEM768_ChaChaPoly_SHA256`,
  pattern `-> psk, e, e1` and `<- e, ee, ekem1` (for NN the rule and the
  table of the hfs draft agree, Appendix A); psk = the key `wfss1 rekey` of
  the session in progress (section 10). Prologue: `57 46 53 53 01`, then
  `rekey` in ASCII, then the number of the rekey as u32, from 1. The same
  checks as in the handshake hold: the ML-KEM key, X25519 outputs never all
  zero. The symmetric state is that of section 9, with the steps K1 to K12.
- **Payload.** 16 bytes in each message: the new media index of the sender
  (u32, never 0, different from the previous one and from those of the other
  open sessions of whoever chooses it) and 12 zero bytes. The message of R
  is 1264 bytes, that of T 1168.
- **Canonical pieces.** Each message is split into pieces of 220 bytes,
  except the last: 6 pieces for R (the last of 164 bytes) and 6 for T (the
  last of 68), one per record, in consecutive records, numbered from 0, all
  in the same order and without gaps. A piece out of place closes with
  BYE 4. A piece always fits, with the CONTROL_ACK or the CONTROL_STATE and
  the PING or the PONG of the same record (section 19.2). **Order of the
  two messages:** T sends its first piece in its first record
  after the one in which the last piece of R arrived, and its six pieces in
  consecutive records; on R, records of T without a piece are normal until
  the first piece of T, then each record of T carries the next one. A piece
  of the other side while this side sends its own pieces, a piece of T
  before R has sent all of its own, a piece of R after its message is whole:
  out of place.
- **A failed message.** A message of the rekey that fails (a
  tag, an X25519 output all zero, the input check of the ML-KEM key, a
  payload with a media index 0, equal to the previous one of its sender, or
  with reserved bytes not zero) closes with BYE 1, the reason of a failed
  rekey.
- **New keys.** From the new ck, with the labels `wfss1 ctl r2t`,
  `wfss1 ctl t2r`, `wfss1 med r2t`, `wfss1 med t2r`, `wfss1 rekey`. The
  fingerprint of the session, K_code, the psk chain and the origins of the
  clocks do not change.
- **Switch on the control channel.** T uses the new keys from the record
  after the one with its last piece; R receives with the new keys from
  there, and sends with the new keys as soon as it has processed the message
  of T. T tries the new key on every record of R and, until it works, the
  old one; at the first record with the new key it erases the old one.
- **Switch on the media.** R sends with the new index of T and the new key
  as soon as it has processed the message of T. T sends with the new keys
  only after it received the first record of R with the new keys: before
  that, R might not have them. Each side still accepts the datagrams with
  the old index until the first with the new one, for at most 2 s from its
  own switch.
- **Failure.** A rekey not ended within 20 s of the first piece closes with
  BYE 1; the session is opened again from the handshake. With the last legal
  start at 150 s and 20 s of duration the worst case ends at 170 s, with
  40 s of margin on the limit of 210 s of T; a rekey takes 12
  records, at most 1.2 s, and a network stopped for 3 s closes the session
  anyway for silence.

## 23. Media channel: unicast datagrams

In unicast every UDP datagram has a header of 16 bytes in clear, with only
the index and the counter; the type, the times and the fields of the frame
are inside the encrypted part. The sizes are fixed per direction: towards R,
D bytes for the video and A bytes for the audio (section 8.7, 19.5); towards
T, always 256 bytes. The multicast has its own header (section 27).

### 23.1 Addresses and ports

- T sends from UDP 14115 to the port that R wrote in its Init (section 8.6),
  to the IP of the TCP peer, **and from the same local address on which T
  accepted the TCP connection**: on a T with several addresses the system
  would otherwise pick any source address, and R would drop all the media.
  T gets it with one socket per local address or by fixing the source of
  each datagram (`IP_PKTINFO`, `IPV6_PKTINFO`), and accepts the datagrams of
  a session only if they arrive on that same local address, from the IP and
  the port of the session.
- R binds its media socket to the local address of the TCP connection
  (with the scope of the interface for a link-local address) and to the
  port that it writes in the Init, so that its datagrams leave from the IP
  that T expects. R accepts only from the IP of the TCP peer (the address of
  T on which it opened the connection) and from port 14115.
- If the local address of either side disappears during the session, the
  session closes and opens again. No port is learnt from the first packet
  that arrives: a copy of a PUNCH from another port moves nothing.

### 23.2 PUNCH and the consent of the media

- **PUNCH** only opens the firewall of R. R sends one every 100 ms from its
  media socket, from its first record on, until the first valid datagram of
  T arrives, for at most 12 s counted from its first record or, with outcome
  4, from VIEW_STATE 1. R also sends PUNCH while the question of outcome 4
  is shown, so that at the yes its firewall is already open. If in those
  12 s R receives nothing, it closes with a message about the firewall.
- **Consent of the media:** T sends media to a session, in unicast, only if
  a valid datagram (PUNCH, REPORT, NACK or RECOVER) arrived from the IP and
  the port of that session in the last 2 s. So the media starts after the
  first record of R (with outcome 4 after VIEW_STATE 1) and after the first
  valid datagram of R, a PUNCH sent from the first record: an honest R
  waits almost nothing. R sends its REPORTs every 50 ms also when it
  receives no media. If no valid datagram arrives for 2 s, T stops sending
  it media and starts again at the next one, with a keyframe that counts as
  a recovery of that viewer; the records go on and the group does not
  change. **Keyframes and recoveries.** The spacing of the keyframes
  starts at 500 ms; a keyframe made within 2 s of the previous one doubles
  it, up to 2 s, and one made more than 2 s after it brings it back to
  500 ms; the first keyframe of a configuration, and the one that follows
  a frame too large for the narrowest path, are not held by the spacing. A
  recovery of a viewer is a RECOVER, the return of the consent, or
  VIDEO_WANTED 1 after 0, when the viewer is not already waiting for a
  keyframe; a RECOVER whose last good frame is older than the keyframe
  sent to that viewer, less than 1 s after it, is the same recovery (R
  repeats it every 500 ms while the keyframe travels); the entry of a
  viewer causes a keyframe but is not a recovery; the 11th recovery in
  60 s marks the viewer, and from it the recoveries of that viewer are
  served at most every 5 s.

### 23.3 The unicast header, 16 bytes in clear

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 4 | `A5 20 00 00` |
| 4 | 4 | media index of the receiver |
| 8 | 8 | counter, u64, per direction and per key, from 0; it is the nonce |

The encryption is ChaCha20-Poly1305 with `wfss1 med t2r` or `wfss1 med r2t`
(section 10, and after a rekey the keys of section 22), nonce `00 00 00 00`
followed by the counter, associated data the 16 bytes of the header.
The anti-replay window is 4096 counters (section 23.6); at 2^60 datagrams
in a direction the session closes.

**Unique indices.** The receiver sorts datagrams by the index (T has
one socket for all sessions), so each side draws its own index until it is
different from those of all its open sessions, including the old indices
still accepted after a rekey.

### 23.4 The encrypted part

Always 6 common bytes, then the body of the type, then zero bytes up to the
fixed size, then the tag of 16 bytes.

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 1 | type |
| 1 | 1 | reserved, 0 |
| 2 | 4 | sending instant, us, the clock of the sender with its random origin (section 21); only for short differences, taken modulo 2^32 |

| Type | Name | Direction | Datagram | Body | When |
| --- | --- | --- | --- | --- | --- |
| 1 | VIDEO | T -> R | D | 20 + fragment | every piece of a frame, and the retransmissions |
| 2 | AUDIO | T -> R | A | 18 + Opus frame | one datagram per audio frame, always, also in silence |
| 3 | PROBE | T -> R | D | zero bytes | only while T probes the bandwidth towards this R, within the budget of the retransmissions |
| 4 | REPORT | R -> T | 256 | 26 | every 50 ms |
| 5 | NACK | R -> T | 256 | 1 + 8 per entry, 1 to 27 entries | when pieces are missing |
| 6 | RECOVER | R -> T | 256 | 6 | when a keyframe is needed |
| 7 | PUNCH | R -> T | 256 | none | section 23.2 |

So a unicast datagram of D bytes carries a fragment of F = D - 58 bytes
(16 of header, 6 common, 20 of the VIDEO body, 16 of tag), and an AUDIO of A
bytes an Opus frame of A - 56. A datagram of 256 bytes towards T has room
for 218 bytes of body.

### 23.5 Order of the checks

1. Size allowed for the direction: towards T, 256; towards R, D, the A of
   the audio parameters of the Resp of the session, and the A of the audio
   epochs that R knows (in the group Dg and the A multicast of those
   epochs, section 27.6). Any other size is dropped
   silently.
2. The 4 fixed bytes.
3. A known index (on R also the old index of a rekey, for at most 2 s after
   its own switch, section 22).
4. The counter in the window and never seen (section 23.6).
5. The tag.

Only then is the counter marked as seen. Before the tag, a datagram that
fails is dropped silently. After the tag, that is from a peer that has the
keys, every inconsistency closes the session with BYE 4: a type that does
not match the size or the direction, a reserved byte or the padding not
zero, a field out of its limits. **For an AUDIO the epoch comes before the
size:** after the tag R looks first at the epoch, and an AUDIO of an epoch
that it does not know is dropped silently, whatever its size among those
allowed before the tag (section 19.5); only for a known epoch must the size
be its A, or its A multicast in the group, and another size closes with
BYE 4.

### 23.6 The anti-replay window

Each receiver keeps, per key and direction (and in the group per group and
epoch, section 27.6), the highest counter accepted H and a bitmap of the
4096 counters up to H. A counter c passes step 4 of section 23.5 if c > H,
or if H - 4096 < c <= H and c is not marked; after the tag a counter above H
moves the window to it, and c is marked. A counter at or above 2^60 is
dropped at step 4: no honest sender reaches it.

## 24. VIDEO

### 24.1 Body, 20 bytes

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 1 | configuration number |
| 1 | 1 | flags: `01` keyframe, `04` droppable, `08` retransmission; other bits zero; `01` and `04` never together |
| 2 | 4 | frame number |
| 6 | 2 | index of the fragment |
| 8 | 4 | length L of the whole frame, at least 1 |
| 12 | 8 | capture instant, us, u64, with the origin of the session |

The fragment always takes F = D - 58 bytes (1142 with D = 1200). The
fragments are ceil(L / F), at most 8192, so a frame is at most L_max = F x
8192 bytes: 9,355,264 with D = 1200, 4,243,456 with D = 576, and in the
group Fg x 8192 (section 27.6). **The encoder of T respects L_max:**
the cap per frame of the rate control is the L_max of the narrowest path
(unicast or group), and a frame that exceeds it anyway is not sent: T sends
at once a keyframe at a lower quality. R closes with BYE 4 an L above L_max;
the index is lower than the number of fragments; the last fragment carries
the bytes that remain and then zero bytes. All the fragments of a frame
carry the same configuration, flags (without `08`), L and capture instant:
a fragment that differs closes the session.

### 24.2 Keyframes and retransmissions

A keyframe is the descriptor of 6 bytes (codec u8, rotation u8 from 0 to 3,
width u16, height u16), then the parameter sets with `00 00 00 01` before
each, then the access unit in Annex B. The descriptor must say the same
things as the last CONFIG (section 19.4). A retransmission is the same body
with `08` and a new counter.

### 24.3 Fixed instants

In every session with video T sends to each viewer a frame at every step of
the frame rate in force for it, also when the screen does not change: then
a frame that changes nothing, droppable (`04`), that no later frame uses as
a reference. In the sessions with bit 2 the minimum is one frame every
100 ms if the frame rate in force is below 10 fps. T asks the encoder for a
frame at each step of the frame rate only while a viewer with video has
the consent; the steps start again at a change of the frame rate, and with
bit 2 a frame comes 100 ms after the last one when the next step is
further. So whoever looks
at the packets sees frames at the same instants whatever the screen does; a
change that fits in one datagram, as the echo of a key usually does, looks
like a still frame. What stays visible is how much changes, from the number
of datagrams of each frame (section 39). A still
screen costs one datagram per frame: about 290 kbit/s at 30 fps with
D = 1200, per viewer in unicast, once for the group. The encoder makes it by
repeating the last image captured: the ScreenCast portal sends a frame only
when something changes, and T does not wait for one.

### 24.4 The pairing window and the video

While the app of T shows a pairing window of WFAS v3 (13.2), for a pair or
a guest, or the question that approves a pairing (13.4), T captures no new
frame for any viewer, in unicast and in the group: at the fixed instants it
sends frames that repeat the last frame sent before the window opened, and
the indicator of the app of T says "video stopped: pairing window open".
The code, the PIN and the six digits to compare never pass in the video.
It costs the still video while the window is open (at most 120 s) and while
a question of approval is open (at most 60 s each, one at a time); the
audio goes on. A keyframe or a new CONFIG asked meanwhile, for a viewer that
enters for example, is made from the last image captured before the window
opened. Lab test for every supported desktop: with a pairing window or a
question of approval open, no viewer receives a new frame.

### 24.5 Before the decoder

The H.264 or H.265 decoder is the most exposed part of R: third-party C
code that reads a stream chosen by T. The core of the protocol checks
everything before it hands it a byte:

- **NAL units allowed:** H.264 types 1 and 5, and 7 and 8 only at the head
  of a keyframe; H.265 types 0 to 9 and 16 to 21, and 32, 33 and 34 only at
  the head of a keyframe. SEI, delimiters and every other type close the
  session: T removes them before sending.
- **Parameter sets:** read by the core, not by the decoder. Profiles
  allowed: H.264 Constrained Baseline, Main and High; H.265 Main. Always
  8 bits and 4:2:0; sizes equal to the descriptor and to CONFIG, within the
  maxima of the Init; level not above what those sizes and fps need.

What each check reads and allows, and what T does so that its frames pass,
is in section 24.6; a frame that fails closes the session with BYE 4.

### 24.6 What the checks read

- **The form of a frame:** a keyframe is its descriptor, then the
  parameter sets of its codec, each once, in order and each after
  `00 00 00 01` (H.264 SPS and PPS; H.265 VPS, SPS and PPS), then its
  slices; any other frame is its slices alone. Every NAL unit follows a
  start code of 3 or 4 bytes and the frame begins with one; there is no
  other zero byte between the units, no unit is empty or ends with a zero
  byte, and inside one there is no `00 00 00` nor `00 00 02`, and
  `00 00 03` only before a byte up to 3 or at its end (H.264 7.4.1, H.265
  7.4.2).
- **Headers:** the forbidden bit zero; in H.264 `nal_ref_idc` not 0 for
  SPS, PPS and IDR; in H.265 `nuh_layer_id` 0, `nuh_temporal_id_plus1` not
  0, the temporal id 0 for the parameter sets and for types 16 to 21, not 0
  for TSA and STSA (types 2 to 5), and never above the
  `sps_max_sub_layers_minus1` of the last keyframe.
- **Frames:** all the slices of a frame of one type, and at least one; a
  keyframe is a random access picture (H.264 IDR, type 5; H.265 types 16
  to 21); a frame with the flag `04` is no reference (H.264 `nal_ref_idc`
  0; H.265 an even type up to 8 with the temporal id of the highest
  sub-layer).
- **What is read:** the H.264 SPS up to `vui_parameters_present_flag`,
  every field in its range (ids up to 31, the logarithms up to 12,
  `pic_order_cnt_type` up to 2, up to 255 offsets of the cycle,
  `max_num_ref_frames` up to 16, the scaling lists read through), the
  cropping inside the picture; of the PPS its id (up to 255), that of its
  SPS, which is that of the keyframe, and `num_slice_groups_minus1`, 0,
  because slice groups are in none of the three profiles; the H.265 VPS up
  to its `profile_tier_level`, with one layer, the base layer internal and
  available, the 16 reserved bits all ones and at most 7 sub-layers; the
  SPS up to `log2_diff_max_min_luma_coding_block_size`, with the VPS of the
  keyframe, no more sub-layers than it, a decoded picture buffer up to 16,
  sizes that are multiples of the minimum coding block and a conformance
  window inside the picture; of the PPS its id (up to 63) and that of the
  SPS of the keyframe. The rest of the parameter sets, and every slice, go
  to the decoder unread.
- **Profiles:** H.264 66 with `constraint_set1_flag` (Constrained
  Baseline), 77 (Main) and 100 (High) with `chroma_format_idc` 1 and both
  depths of 8 bits, the two reserved bits zero; H.265
  `general_profile_space` 0 and `general_profile_idc` 1 (Main), in the VPS
  and in the SPS, 4:2:0 and 8 bits, and the Main tier
  (`general_tier_flag` 0).
- **Sizes:** those after the cropping (H.264) or in the conformance window
  (H.265) equal those of CONFIG, and the coded ones are less than one
  macroblock above them (two rows of macroblocks with fields) in H.264,
  less than one minimum coding block in H.265: otherwise a small CONFIG
  could carry a picture as large as the stream wanted.
- **The level** is the lowest one, in the order of Table A-1 of H.264 (1b
  after 1) and of Tables A.8 and A.9 of H.265, that holds the coded
  picture at the fps of CONFIG: `MaxFS` and `MaxMBPS` in macroblocks for
  H.264, `MaxLumaPs` and `MaxLumaSr` in luma samples for H.265, and each
  side within the square root of 8 times `MaxFS` or `MaxLumaPs` (A.3.1,
  A.4.1); the highest when none does. A value that is no level of the
  tables, or a level above that one, closes; a lower one passes; the
  levels of the sub-layers of H.265 are valid and not above the general
  one. T gives its encoder that level, so its bitrate stays within the
  `MaxBR` of the level.
- **Where:** R reads a frame when it gives it to the decoder (a frame that
  it drops before is not read) and closes with BYE 4 at the first that
  fails, with nothing after it. T checks each frame of its encoder in the
  same way before it sends it, and does not send one that fails; from the
  access unit of the encoder T removes SEI (also the suffix SEI of H.265),
  delimiters, ends of sequence and of stream and filler, and puts the
  parameter sets, only in a keyframe and each once, after the descriptor.

These checks reduce what reaches the decoder but **are not enough**: they
cannot exclude a bug in the decoding of a legal stream within the allowed
profiles, and from there an execution of code in the decoder. Only the
isolation contains that case (section 36), which is therefore a condition of
the release of the desktop, not an option.

## 25. AUDIO and the returns of R

### 25.1 AUDIO, body of 18 bytes, then the Opus frame

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 1 | epoch of the audio parameters (section 19.5) |
| 1 | 1 | reserved, 0 |
| 2 | 8 | position of the first sample, u64, with the origin of the session |
| 10 | 8 | capture instant, us, u64, the same clock and origin as the video |
| 18 | A - 56 | Opus frame |

The rules of WFAS v3 (8.3), with frames of 10 and 20 ms only: Opus in hard
CBR only, application RESTRICTED_LOWDELAY, without DTX and without in-band
FEC, at 48 kHz, so every frame has the same size: A = bitrate x duration /
8000 + 56 (216 bytes at 128 kbit/s with frames of 10 ms; from 136 to 696
bytes over all the allowed combinations). There is no PCM. **Source:** only
the audio output of the system (the monitor of the default output in
PipeWire), never a microphone; the app says so in the question of consent.
Video and audio have the same capture clock; CLOCK stays for the drift. On
R the Opus frame is decoded in the decoder process, as the video.

### 25.2 REPORT, 26 bytes

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 4 | highest counter received, low 32 bits |
| 4 | 2 | datagrams received in the interval |
| 6 | 2 | datagrams lost in the interval |
| 8 | 4 | bytes received in the interval |
| 12 | 2 | length of the interval, ms |
| 14 | 2 | queueing delay, units of 100 us |
| 16 | 4 | echo of the sending instant of the last datagram received |
| 20 | 2 | time between that arrival and this REPORT, units of 100 us |
| 22 | 4 | number of the last complete frame |

In the group the counts cover everything the viewer receives, group and
unicast together, with the losses from the gaps of each counter, and the
highest counter is that of the unicast. Every value of these
fields is allowed. R sends REPORT
every 50 ms from the first valid datagram of T, also without media; the
queueing delay is the last one-way difference minus the smallest one of the
last 2 s.

### 25.3 NACK

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 1 | entries k, 1 to 27 |
| 1 + 8i | 4 | frame number |
| 5 + 8i | 2 | first missing fragment |
| 7 + 8i | 2 | how many fragments, from 1; `FFFF` = up to the end of what was already sent |

27 entries fit in 256 bytes (217 bytes of body); other holes go into the
following NACKs. **Limits of an entry:** the first missing
fragment is below 8192, and the count is `FFFF` or from 1 with first +
count at most 8192; a value outside these, or k outside 1 to 27, closes
with BYE 4. A piece counts as lost 5 ms after the last arrival or three
datagrams later, is asked for at most twice, and never before its answer
had a round trip plus 5 ms. R sends at most one NACK every 5 ms; the round
trip is the one of the last STATE, 100 ms before the first.
Retransmissions always go in unicast, also to the viewers that receive from
the group.

### 25.4 RECOVER, 6 bytes

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 1 | configuration |
| 1 | 1 | reason: 1 frames lost, 2 decoder in error or restarted, 3 first keyframe not arrived (not before 400 ms) |
| 2 | 4 | last good frame |

A reason outside 1 to 3 closes with BYE 4. The recovery is
always a keyframe, one for all the viewers. R sends RECOVER at once and
again every 500 ms while it waits; the last good frame is the last one
given to the decoder.

### 25.5 Limits and costs

- T keeps the frames 500 ms for the retransmissions. **Budget:** per
  viewer, half of its bandwidth estimate, at least 500 kbit/s, but never
  above the video bytes sent for it in the last second; for all the viewers
  together, never above the bytes produced by the encoder in the last
  second plus 500 kbit/s. **Division:** the common budget is split
  in equal parts among the viewers that ask for retransmissions in that
  second, as the caps of the ingress (section 15): a viewer that asks less
  than its part leaves the rest to the others. So the retransmissions at
  most double the video that leaves T. **PROBE:** the PROBEs count in
  the budget of the retransmissions, per viewer and for all, and T probes
  only up to the maximum bitrate of the encoder for that viewer: PROBE and
  video together never above that maximum. T does not send the same
  fragment to the same viewer more than twice, nor within half a round trip
  (between 5 and 100 ms); per viewer it reads at most 8 REPORTs every
  100 ms and keeps at most 1024 NACK entries; a keyframe at most every
  0.5 to 2 s, whoever asks for it. **How T serves them:**
  one datagram per viewer in turn, paced at the rate of the common budget,
  at most 100 ms of it at once, so that whoever asks first does not take
  the whole second; the budgets count the bytes of the datagrams, the
  common one the bytes of the frames of the encoder; a request waits while
  the budgets are spent and is dropped when its frame leaves the 500 ms;
  the NACK entries of a frame no longer kept or not sent to that viewer,
  and the fragments beyond the frame, are ignored; the round trip is the
  one of the control channel of that viewer (section 20), 100 ms before
  the first, and a fragment asked within half of it from its last sending
  is not resent for that ask; a PROBE asked waits for at most one second
  of the maximum of the viewer; the estimate of the bandwidth comes from
  the rate control of the implementation, and before the first the budget
  of a viewer is the minimum, 500 kbit/s; the REPORTs beyond 8 in 100 ms
  are not read, but they count for the consent, which needs a valid
  datagram at most 2 s before; the spacing of the keyframes is that of
  section 23.2.
- R keeps at most 256 frames and 64 MB incomplete, and 180 frames and 64 MB
  waiting for the decoder. **How the 64 MB incomplete count:** an
  incomplete frame counts for its L, declared by the first fragment of it
  that arrives, not for the fragments arrived; a frame that does not fit in
  the 64 MB left is dropped at its first fragment. **Order and losses:** an incomplete frame is abandoned 1 s after its first
  fragment; the complete frames go to the decoder in the order of their
  numbers; after the loss of a frame that is not droppable R gives nothing
  until a keyframe, and a new configuration starts with a keyframe; the
  frames held for a CONFIG count among the 180 waiting.
- **DSCP, optional:** with the option on, the default, T and R mark
  the audio and the records of the control with EF (46) and the video with
  AF41 (34); off, nothing is marked.
- Returns: 20 REPORTs per second of 256 bytes, about 45 kbit/s with UDP and
  IPv4 (48 with IPv6).

## 26. Several viewers

T may share the same screen with several viewers at once. Each has its
whole session, with handshake, consent, chain, keys, records, REPORTs and
NACKs; only the way the media arrives changes: one unicast copy for each
(the default) or one multicast stream for the group (section 27). Guests
may be among the viewers.

- **At most 16 viewers**, as the slots of the tags of the group; 4 by
  default, which can be raised. In unicast each viewer more costs T another
  copy of the video that leaves; beyond 4 the multicast is better, where the
  network holds it.
- **One encoder for all.** H.265 only if all the viewers decode it,
  otherwise H.264, which every viewer decodes: a new viewer without H.265
  moves all to H.264, with a new CONFIG and a keyframe, when its media is
  admitted (outcome 0, or from its VIEW_STATE 1). **Viewers that
  count:** in this section "all the viewers" and "all the Inits" are those
  with the media admitted; one with outcome 4 waiting for the yes changes
  nothing for the others. **Back to H.265:** only after 60 s
  without viewers that do not decode it; a viewer that moves all to H.264 is
  marked with bit 2 of STATE, as whoever slows the group down. Sizes
  and fps are within the minimum of the maxima of all the Inits, except the
  frames of the minimum rhythm of the sessions with bit 2: with
  several viewers they are droppable (`04`), and T removes them for those
  with lower maximum fps; when one leaves they may go up again, but
  not before 60 s from the last lowering, the same time as the
  return to H.265. **Values of the encoder:** the sizes of the
  encoder are always multiples of 16 per side, or the native size of the
  monitors shared brought down to even if it is odd, and come from a list
  of T: the native size, if it fits in 8192 per side and 36 million pixels,
  and the scale steps of T, from 10% to 100% every 5%, each the native size
  times the scale with each side brought down to a multiple of 16, never
  below 16. The minimum of the maxima of the Inits, the PREFS and the
  bandwidth only choose which element to use, the largest that fits in the
  maxima of all, and if no step fits, the maxima themselves brought down to
  a multiple of 16, never below 16. The fps are integers from 1 to the
  maximum of T, which exceeds neither the rate of the monitors nor 144, and
  the video bitrate goes in steps of 50 kbit/s, from 100 kbit/s to the
  maximum of T. No number chosen by a viewer reaches the encoder (between
  two sizes of the same area T takes the wider). **Who
  lowers with the Init:** a viewer whose maxima lower the values in
  force for the others is marked with bit 2 of STATE.
- **Bitrate:** towards a slow viewer T first drops the droppable frames
  (`04`), for it only. If that is not enough, the target of the encoder goes
  down to the minimum of the estimates: T marks that viewer with bit 2 of
  STATE and the app of T says who slows the group down.
- **PREFS:** the profile and the fixed values are decided by whoever has the
  control, or else by the first viewer that entered with the media
  admitted; the PREFS of the others can only lower the maxima, and those of
  a viewer waiting for the yes count only from its VIEW_STATE 1.
  Each receives in STATE the values in force. **Who lowers for all:**
  a viewer whose PREFS lower the maxima in force for the others is marked
  with bit 2 of STATE; a change of PREFS changes the CONFIG at most every
  2 s (section 19.4).
- **Keyframes:** one for all, whoever asks for it, with the same limit of
  0.5 to 2 s; the entry of a viewer causes one, within the same limit.
  **Recoveries of a viewer:** a viewer that asks more than 10
  recoveries in 60 s is marked with bit 2 of STATE, and its recoveries
  beyond that number are served at most one every 5 s. **Video wanted again:** a VIDEO_WANTED 1 after a 0 counts as a recovery of that viewer.
- **Audio:** one Opus encoder, the same parameters for all, chosen
  so that A fits in the minimum of the largest datagrams of all the viewers
  and A multicast in the minimum of those of the members of the group. If
  the parameters in force do not fit in the maximum of a new viewer, when
  its media is admitted, or of one that enters the group, T chooses new
  parameters that fit in the maxima of all and sends them to the others
  with AUDIO_PARAMS (a new epoch, section 19.5) and to the new one in its
  Resp and in its first AUDIO_PARAMS; the new one receives audio from the
  new epoch. An epoch is announced only to the viewers with audio whose D
  holds its A (a new viewer is not told the epoch in use if it does not
  fit, and gets audio again at the next one), and new parameters that do
  not fit every viewer with audio are refused. **Going up again:** the
  audio parameters go down at
  once when a new viewer needs it, and go up again (for the PREFS, or
  because the one that made them go down left) not before 60 s from the
  last lowering.
- **Control:** at most one viewer at a time. A CONTROL_REQUEST while another
  has the control gets CONTROL_STATE 8 (part 5).
- **One session per chain:** when a new session of a chain is
  confirmed (rule 6), T closes with BYE 0 the session opened before on the
  same chain (not for guests, which have only one). At the Resp of a
  new session T also closes, with BYE 0, the session of the same chain not
  yet confirmed, guests included. So a paired device holds at most
  one seat of a viewer.
- **Indicator on T:** the list of who watches, with the name given on T,
  who has the control, a button to remove each (BYE 7) and one to close
  everything, which sends BYE 7 to each. **Removing with permission 2:** removing a viewer, or closing everything, starts for that pair
  the pause of 60 s after a no, also with the screen permission 2; at the
  second BYE 7 of the same pair in 10 minutes the app proposes to lower its
  permission.

## 27. Multicast

### 27.1 When

The multicast is optional and off by default. On a cable it works well; on
Wi-Fi it travels at the basic rate and without retransmissions, and an
access point holds it for a device in power save until the DTIM beacon
(100 to 300 ms later). So T uses the group only for the viewers that
receive it well: a viewer with more than 2% of losses on the group for 5 s
goes to unicast (PATH 0) and does not come back for that session. The
datagrams of the group travel on the LAN and anyone in range can record
them; so the key changes also at every entry: whoever enters decrypts
nothing of what it recorded before.

### 27.2 Entering the group, always from the unicast session

1. The viewer said in its Init that it can join (byte 16 = 1), T has the
   multicast on, **the media of the session is admitted** (outcome 0, or
   after VIEW_STATE 1: never before the consent), and **the flows granted
   to the session contain every flow that the group carries**. A
   group carries, for its whole life, the flows with which T creates it:
   the video, and the audio if T shares the audio at that moment. A viewer
   that lacks one of those flows stays in unicast (PATH 0); one that has one
   more (the audio, in a group of the video only) receives it in unicast.
2. T creates a new epoch with a new key (section 27.7) and sends GROUP with
   the new epoch to whoever enters and to all the members; whoever enters
   never receives the key of the epoch in use. Whoever enters joins the
   group (IGMP or MLD) and, when it has received and authenticated the first
   datagram of the group of the new epoch, answers GROUP_ACK; until then it
   receives in unicast. **Before GROUP_ACK** it reads the
   group for at least 100 ms and learns the differences of the origins of
   the group from those of its session; T sends on the group as soon as it
   has a member, and one that does not answer within 5 s of an epoch of its
   own in use goes back to unicast (PATH 0).
3. T sends PATH 1 and stops the unicast copies, for that viewer, of the
   flows that the group carries. The flows more and the retransmissions
   stay in unicast; which frames are resent, and with which fragment size,
   is in section 27.8.
4. At the end of the session R leaves the group.

### 27.3 GROUP, 100 bytes

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 4 | id of the group, random, never 0 |
| 4 | 4 | epoch of the key |
| 8 | 8 | next counter of the group, below 2^60 |
| 16 | 32 | key of the group |
| 48 | 32 | key of the tags of this viewer, new and random at every GROUP, never given to two viewers |
| 80 | 1 | slot of its tag, 0 to 15, drawn at random among the free slots |
| 81 | 1 | family: 4 or 6 |
| 82 | 16 | address of the group; IPv4 in the last 4 bytes, the first 12 zero |
| 98 | 2 | Dg: size of the video datagrams of the group, the minimum of the D of the members |

Dg is from 576 to the D of the session of the receiver, which closes with
BYE 4 any other value; a next counter at or above 2^60, or a
slot above 15, closes with BYE 4 too.

### 27.4 Address of the group

T chooses it at random, different from those of its other groups. IPv4:
from 239.255.0.0 to 239.255.254.255 (local scope), with TTL 1; the 256
highest addresses, 239.255.255.0/24, are left out, because they are the
relative addresses of the scopes (RFC 2365) and other protocols use them
(SSDP, SLPv2). IPv6: ff12::/16, link-local with the flag T of transient
addresses, with the low 32 bits random from 8000:0000 to ffff:ffff and the
others zero (RFC 3307). R checks the family and the range and closes with
BYE 4 an address outside them, and joins the group only on the interface of
the TCP session. The port is always 14115. The datagrams of the group count
only if they come from the IP of T and from port 14115.

**One group per session:** the id of the group stays that of the
first GROUP of the session; a GROUP with another id closes with BYE 4. To
change group, T makes the viewer leave (PATH 0) and enter again in another
session.

### 27.5 Datagram of the group

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 4 | `A5 30 00 00` |
| 4 | 4 | id of the group |
| 8 | 4 | epoch |
| 12 | 8 | counter of the group, u64, the nonce |
| 20 | n | encrypted with the key of the group: the same 6 common bytes and the same body as VIDEO, AUDIO or PROBE, then zero bytes; associated data the 20 bytes above |
| 20 + n | 16 | AEAD tag of the group |
| 36 + n | 128 | 16 tags of 8 bytes, one per slot |

- The tag of slot j is the first 8 bytes of HMAC-SHA256(key of the tags of
  j, every byte before it: header, encrypted part and tag of the group).
  The free slots carry random bytes: there are always 16 tags, so the size
  does not tell how many watch. The slot of whoever enters is drawn with a
  cryptographic generator among the free ones.
- Whoever is in the group can read, but not forge for the others: that
  would need the key of the tags of each. So the key of the tags of a slot
  never passes to another viewer.

### 27.6 Sizes, checks, counter

- Sizes: video Dg, with a fragment Fg = Dg - 190 (1010 with Dg = 1200);
  audio Ag = bitrate x duration / 8000 + 188, not above the minimum of the
  largest datagrams of the members. A viewer in the group counts the
  fragments with Fg everywhere, also in the unicast retransmissions, which
  carry Fg bytes of fragment and then zero bytes.
- Checks: the size (Dg, or the Ag of a known audio epoch), the 4 fixed
  bytes, a known group and epoch, the counter in its window of 4096 and
  never seen, the tag of its own slot, the tag of the group; then as in
  unicast (section 23.5). Each viewer keeps its own window, per epoch, and
  at most 8 epochs.
- The instants and the positions of the group have origins of their own.
- One counter for the group, limit 2^60.

### 27.7 Key of the group

New, with a new epoch, at every entry, at every exit, at every revocation
and every 10 minutes, given to each member with GROUP before its use. A
member already in the group answers GROUP_ACK as soon as it has installed
the new key, in the first record where it fits (section 19.2); T moves to
the new key when all the members already in the group have answered, or
after 2 s. After a normal exit the old key stays valid 2 s: whoever leaves
by its choice and keeps listening decrypts at most 2 s more of media. After
a revocation (permission removed, BYE 3 or 7, a switch) it stops at once,
even at the cost of a short gap. **Epochs waiting:** the revocation
also discards every epoch waiting that the revoked viewer has already
received; T creates a new epoch for whoever stays and sends nothing on the
group until an epoch that the revoked viewer never had is in use. The same
holds for a viewer revoked after its exit, while it still has the key in
use; a normal exit drops the epochs waiting that the viewer received, and
its 2 s are a limit also when the epoch of the exit is dropped (section
27.8). **An epoch that cannot be made:** when T cannot make the
new epoch of an exit, a revocation or the 10 minutes (its random source
fails), it ends the group instead of keeping the old key: every member goes
back to unicast (PATH 0, its next frame a keyframe) and stays out like a
viewer that left, and the key of the group is erased; a later entry makes a
new group. It holds
against quantum computers as in WFAS v3: the key arrives inside hybrid
sessions and the tags are HMACs.

**Cost:** 164 bytes per datagram against 32 in unicast, about 14% of the
video with Dg = 1200; in exchange T sends one stream, whatever the number of
viewers in the group. An entry costs one GROUP of 100 bytes per member (at
most 16). The code is WFSS's own: the library of WFAS v3 exposes its
multicast only for the audio, and its epochs do not change at every entry;
WFSS follows its scheme (16 tags of 8 bytes, epochs,
window), not its code.

### 27.8 Joining, fragments and checks of the group

- **Origins.** The group has origins of its own for the instants and for
  the positions, random, drawn by T when it creates the group, because one
  datagram for all the members cannot carry the origins of each session. A
  viewer learns their differences from the origins of its session while it
  joins: from the capture instants of a VIDEO frame received by both paths
  (the same frame number, never a retransmission) the difference of the
  instants, and from an AUDIO frame received by both paths (the capture
  instant of the group plus that difference equal to that of its session)
  the difference of the positions. Everything of the group that R uses
  (instants, positions, the echo and the queueing delay) it takes with
  these differences.
- **Joining.** R answers GROUP_ACK, with the epoch of the last datagram of
  the group that it authenticated, when it has read the group for at least
  100 ms, knows the difference of the instants and, if it has seen AUDIO
  on the group, that of the positions; until PATH 1 it gives nothing of
  the group to the decoder. T sends on the group as soon as it has a
  member, joining or already in, so that whoever joins has something to
  read; PATH 1 goes when GROUP_ACK names an epoch, from the one of the
  entry on, that is in use; a viewer that has not answered GROUP_ACK 5 s
  after an epoch that it has is in use leaves (PATH 0). A keyframe, not
  counted as a recovery, follows PATH 1 and PATH 0. The members after
  PATH 1 receive the video, and the audio if the group carries it, only
  from the group.
- **Fragments.** R builds each frame with the fragment size of the copy
  that begins it: F for a copy in unicast, the Fg of its epoch for a copy
  of the group, and a retransmission (flag `08`) with the size of the
  frame it belongs to. T resends a frame to a viewer, in unicast, only if
  the frame reached that viewer by one path: sent to it in unicast while
  it did not have the key of the epoch of the copy of the group (with F),
  or only on the group, under a key it had (with Fg, also after it has
  left the group). A frame that reached it by both paths (while it joins
  with the key in use, or in the 2 s after an exit) is not resent: R may
  have begun it from either copy, and an Fg fragment read with F, or the
  reverse, can parse and give wrong bytes; the keyframe of PATH 1 and of
  PATH 0 covers it. R drops a retransmission of a frame it has not begun,
  and drops without closing a VIDEO that fails with the size it tried and
  parses with another size in use (F, or the Fg of an epoch it keeps).
- **Checks on R.** A GROUP whose epoch is not above every epoch it has, or
  with another address, closes with BYE 4, and so does PATH 1 before its
  GROUP_ACK; PATH 0 without a group does nothing. R keeps at most 8
  epochs, and drops the older ones when a datagram of a newer one
  authenticates (T never goes back). An audio frame received by both paths
  goes to the decoder once (R remembers the last 64 pairs of epoch and
  position). The counts of REPORT cover both paths, with the losses from
  the gaps of each counter, and the highest counter is that of the
  unicast.
- **Checks on T.** GROUP_ACK of an epoch never given to that viewer closes
  with BYE 4; a late GROUP_ACK of a viewer that has left is ignored.
- **Losses (section 27.1):** the received and lost datagrams of the REPORTs
  of the last 5 s, from 5 s after PATH 1.
- **Exits.** A normal exit also drops the epochs waiting that the viewer
  received, and the key in use lasts at most 2 s after it: if the epoch of
  the exit is dropped in the meantime, by a revocation or another exit,
  nothing goes on the group from the end of those 2 s until a new epoch is
  in use. A revocation stops the key in use and drops the epochs waiting
  also for a viewer that has already left the group and still has the key
  in use. T applies what is due on the group (switches, the end of the
  2 s, the joiners that do not answer, the 10 minutes) before every event,
  so a frame never goes under an epoch whose time is over.
- **Life of the group.** It ends when it has no member, and a new one has a
  new id, a new address and new origins; it carries the audio if T shares
  the audio when it creates it.

## 28. WFSS-control: what a grant gives

The commands travel as frames in the records of the control channel
(part 3): encrypted, of fixed size and at a fixed rate. There are two
levels. The **grant** is given by T for one session, always after a yes of
the person on T; it carries an epoch and can be taken back at any moment.
The **commands** are applied only inside a granted epoch that R has
confirmed.

For its duration a grant gives R everything the user of T can do, and what
R does can remain after the end: keys and chains of every pair read from
the keystore of the session, files, settings, programs started at login.
That is what remote control is. So
the security of control is not in the filters of the commands (blocked
combinations, allowed keys, buckets, the classes of TEXT are defence in
depth); it is in the human model:

1. a person present at every grant: no "always" for control unless the
   person on T chose it for one pair (section 28.1); every other grant
   passes through a question on T with the full warning, and every grant
   through the window of the system of the RemoteDesktop portal where the
   desktop has one, which R cannot click because before the grant it has
   no input channel;
2. a limited duration: at most the limit of the pair from the start of the
   grant, 30 minutes unless the person on T chose another, and none at all
   only if that person chose so (section 32.1);
3. the settings of WFSS locked during control (section 32.3), so that R
   does not turn a grant into a permission; lowering stays possible;
4. switches that R cannot cover in the instant: the screen lock, handled
   by the compositor, and "Stop and revoke" in the indicator of the app.

The screen lock stops a grant, it does not revoke: a new grant needs a new
yes and a new window of the system. "Stop and revoke" also lowers the
control permission of the pair to 0.

### 28.1 Control without confirmation

The person on T can give up, for one pair, the question and its code
(condition 8 of section 31.1). It takes two settings, both made on T,
both off by default: the switch of the device (section 6.7, bit 5) and the
control permission of the pair at 2 (section 6.5). The machine uses them
as they are in force (section 6.6).

- **When.** When a request of that pair reaches its turn in the queue of
  the device (section 30.8) and conditions 1 to 7 and 10 hold, T skips the
  question and its code if, at that instant, the switch is on, the pair is
  at 2 and either bit 0 of its byte 791 is set or the device is not in
  use. Otherwise the request is asked as with the permission at 1. Where
  the desktop has the window of the system (section 32.4) it still
  appears, with its 30 s from the turn of the request: control without
  confirmation removes the question and its code, never that window.
- **In use.** The device is in use while its last physical input
  (keyboard, pointer, touch) is younger than `CONTROL_IN_USE_MS`, not
  counting the input that WFSS itself injected. A device that cannot tell
  counts as in use. In use or not decides only at the turn of a request,
  never for a grant in course.
- **What holds.** Everything else of part 5 holds as after a yes:
  conditions 1 to 7, 9 and 10; the pause after a no (section 31.4), which
  answers 2 at once during the pause; one question at a time; the epoch;
  every end of section 32.1, the lock included; "Stop and revoke"; the
  indicator; the protected settings (section 32.3). A window of the system
  refused, or not accepted in 30 s, is a no as after a yes. Guests never.
- **Lowering.** The pair lowered below 2, or the switch turned off, ends
  at once with 7 the request and the grant that had no confirmation, of
  that pair or of every pair; a grant that had a yes is not touched by
  either. At an alarm of a chain of the pair (section 11.4), an outcome 5,
  a BYE 6 or the pair marked suspect, T lowers its control permission from
  2 to 1 (a restriction, section 6.6) and tells the person.
- **A local choice.** Nothing of it travels: no frame, no field and no
  value of the wire changes, R sends and receives what it always does, and
  R learns it only as a CONTROL_STATE 1 that follows its request sooner
  than a person would answer, inside records of fixed size and rate. No
  peer sets it. The switch and the permission are raised only by a gesture
  of the person on T, on screens that show the texts of section 40.3,
  never during a grant (section 32.3), never by a migration, an import or
  a pairing.
- **What it removes.** Point 1 of the human model, for that pair: whoever
  holds R, or a copy of the keys of its pair, controls T with nobody
  present (section 39, row "Control without confirmation").

## 29. Frames of the grant

### 29.1 Frames

| Type | Name | Direction | Length | Content |
| --- | --- | --- | --- | --- |
| `30` | CONTROL_REQUEST | R to T | 0 | R asks to control |
| `31` | CONTROL_STATE | T to R | 3 | state u8 (0 to 9), epoch u16 |
| `32` | CONTROL_RELEASE | R to T | 0 | R leaves control, or withdraws its request |
| `33` | CONTROL_ACK | R to T | 2 | the epoch u16 that R has seen |

A state above 9 is a value outside its limits (section 19.1): BYE 4.

### 29.2 States

| State | Meaning |
| --- | --- |
| 0 | not granted (also after CONTROL_RELEASE) |
| 1 | granted |
| 2 | refused |
| 3 | revoked with the switch or with "Stop and revoke" |
| 4 | expired (10 minutes without commands, or the limit of the pair from the start of the grant) |
| 5 | screen locked (or the system about to sleep) |
| 6 | suspended (silence, old echo, or a change of geometry) |
| 7 | permission lowered (also, for a grant without confirmation, its pair below 2 or the switch off) |
| 8 | another viewer controls, or has a request pending |
| 9 | conditions gone |

## 30. Epoch

### 30.1 The epoch and CONTROL_STATE

- Each session has its own epoch. T starts from epoch 0 and state 0
  without sending them. Each CONTROL_STATE that T sends in a session has
  the epoch of the previous one plus 1, the first 1. At 65535 the session
  closes: T never sends the epoch 65535; when a CONTROL_STATE would carry
  it, T changes state as always and closes the session with BYE 0 instead. T sends CONTROL_STATE only as the answer
  to a pending request and for the steps of a grant of that viewer
  (suspension, resume, end), never outside a grant and without a pending
  request.
- **T changes state before saying it.** Every revocation, end or
  suspension holds on T from the instant it happens: T stops applying,
  releases every key and button, drops the pieces of TEXT it holds, and
  only then sends CONTROL_STATE. It waits for nothing from R.
- R answers every CONTROL_STATE with a CONTROL_ACK of the same epoch, in
  the next record, where it always fits (section 19.2). If the state is 1,
  in the same record after the ACK it sends RELEASE_ALL, and only then
  commands; otherwise it drops the input commands in its queue.

### 30.2 Commands and the epoch

- T applies an input command (`01` to `06`) only if the current state of
  that viewer is 1 and the last ACK received is of the current epoch.
  Since the counter of the records imposes the order (a record out of order
  closes the connection), every command after the ACK belongs to that
  epoch.
- A command that arrives before the ACK of the current epoch was already in
  flight when T changed state: it is dropped **without closing**, and it
  costs no tokens (section 33.9). This is the usual case of the switch
  pressed while R works.
- A command after the ACK of an epoch not granted (a state other than 1)
  is an error or an attack: BYE 4. An ACK of a future epoch closes with
  BYE 4; one of a past epoch is ignored.
- **RELEASE_ALL and VIDEO_WANTED are outside the rules of the epoch:** the two points above are for the input commands `01` to `06`.
  RELEASE_ALL and VIDEO_WANTED are not input: they hold in every state and
  in every session, guests and sessions without bit 2 included, before and
  after any ACK, and always cost their token. RELEASE_ALL out of state 1
  changes nothing on T, which has already released everything.

### 30.3 CONTROL_RELEASE

T goes to 0, releases everything and sends CONTROL_STATE 0 with a new
epoch; R answers with the ACK as for every state. It counts as every other
end. A CONTROL_RELEASE without a grant (a state other than 1 and 6) and
without a pending request is ignored, without an answer and without
spending epochs. With a pending request it withdraws it (section
30.7).

### 30.4 Silence, echo and resume

- While the state is 1, if no valid record of R arrives for 500 ms (one
  arrives every 10 ms), or the age of the echo (section 20) exceeds 500 ms,
  T releases everything and sends 6; the input commands that arrive
  meanwhile are dropped without cost. T looks at the age of the echo before
  it applies the commands of each record, after the PONG of the same
  record, and also between records, at every instant at which a limit
  would pass (the text says "if the age exceeds", without
  saying when T looks; between records the age only grows).
- From a suspension for silence or echo T resumes when the PONG of a PING
  sent at or after the entry into 6 arrives with a round trip of at most
  150 ms (the record that carries CONTROL_STATE 6 carries the first PING
  that counts): if the grant has not ended for another reason,
  T evaluates conditions 3 to 5 again (section 31.1) and sends 1 with a new
  epoch, or 9. The records still queued in TCP arrive before the new ACK,
  so their commands are dropped. If it has not resumed after 30 s in 6
  (boot clock, section 2), the grant ends with 9, and the app says "link too
  slow for control". Since the echo counts from a PING that came back in a
  record, or from one sent before, its age is never less than the silence:
  the 500 ms of silence are already in those of the echo.
- **Resume and geometry:** a suspension for silence or echo
  also waits, to resume, for the video of the current geometry, if a
  change of geometry is pending; a suspension for geometry resumes at the
  start of that video if the age of the echo is then at most 500 ms, and
  otherwise at the PONG that resumes, as one for the echo.
- **What it guarantees:** every command applied is in a record that
  R sent after receiving a PING that T had sent at most 500 ms before. An
  honest R in a queue never sees its clicks arrive seconds later on a
  changed screen, whatever the clocks do and whatever delay builds up.
- An honest R on a LAN keeps the age of the echo under about 120 ms (a PING
  every 100 ms, plus the round trip, plus a turn of R). Beyond 150 ms of
  round trip control is not granted (condition 10), and beyond about 390 ms
  it is suspended.

### 30.5 Geometry changed

While the state is 1, if the geometry of the shared monitors changes
(resolution, rotation, scale, position), T releases everything and sends 6
to the viewer that controls; when the video with the new geometry has
started (a new CONFIG and its keyframe), it evaluates conditions 3 to 5
again and sends 1 with a new epoch, or 9. R computes the coordinates on
the new video. A change of geometry sends no CONTROL_STATE to the viewers
that are not in state 1. **State 6 only from 1:** T sends 6 only to
a viewer in state 1, for silence, echo or geometry, and from 6 it resumes
only the same grant. A monitor added and not shared, the portal
session closed by the desktop, or the lock signal that disappears end the
grant with 9.

### 30.6 Limit on the requests

- T ignores, without an answer and without spending epochs, a
  CONTROL_REQUEST that arrives less than 2 s after its last answer to a
  CONTROL_REQUEST of the same session, on its raw clock, counted from the
  instant at which T decided that answer (the decision comes before the
  record that carries it, so the gap T measures is never shorter than the
  one from the sending); and a CONTROL_REQUEST that arrives in state 1 or 6 of the viewer
  that has the grant.
- R sends one only at least 2.1 s after receiving the answer to the
  previous one, on its raw clock, and none while it waits for one: 0.1 s
  covers raw clocks 1% apart.
- **When R asks:** R sends no CONTROL_REQUEST in state 1 or 6, that
  is when the last CONTROL_STATE it has seen is 1 or 6, nor while one of
  its CONTROL_RELEASE waits for its answer: so the epoch with which R
  computes the code of the request is the one that T has when the request
  arrives. In a session with outcome 4, R sends none before
  VIEW_STATE 1, and T ignores one that arrives before it sent VIEW_STATE 1
  in the same way.
- A request that arrives while the screen is locked receives 2 at once and
  leaves nothing pending: after the unlock a new request is needed, with
  its question.

### 30.7 Pending request

From a CONTROL_REQUEST that is not ignored until its answer the request is
*pending*: in the queue, with its question shown, or with the window of the
system open. T sends no CONTROL_STATE during the wait, and the answer
counts for the limit of section 30.6 from when T decides it. During the
wait:

- a second CONTROL_REQUEST of the same session is ignored, without an
  answer and without restarting anything;
- CONTROL_RELEASE withdraws the request: T removes the question or closes
  the portal session and answers 0; it counts as a no for the pause of
  60 s and for the count of section 31.4;
- the screen lock withdraws the request and T answers 5, without a pause;
- the control permission lowered to 0 answers 7; condition 3 or 4 gone
  answers 9; the end of the session withdraws everything without an
  answer, and counts as a no.

### 30.8 One question at a time, and several causes

- T shows one consent question at a time, of any kind and of any viewer
  (screen, guest, control, and the approval of a pairing of WFAS v3, in one
  queue of the device): the others wait in the order of arrival, and their
  30 s start when they appear. A CONTROL_REQUEST that arrives while that of
  another viewer is pending, or granted, receives 8 at once, without a
  pause. While a grant is active T shows no question: new requests receive
  busy, and the windows of pairing do not open. A question of the
  application of another kind with no answer in 30 s counts as a no for
  that kind (the library times every question shown, of
  any kind, and refuses as busy one asked during a grant).
- A request without confirmation (section 28.1) waits in the same queue
  and in the same order. At its turn nothing is shown: its window of the
  system, or on a desktop without one its grant, holds the place of the
  question until it ends, and the next question waits for it. If the
  conditions of a grant are gone at its turn, it is answered 9, as a yes
  that finds them gone.
- If several causes of an end hold at the same instant, also during a
  suspension, T sends the first of: 7 (permission lowered), 3 (switch), 5
  (lock), 9 (conditions), 4 (expiry), 0 (release). A lock during a
  suspension gives 5, not 9.

## 31. When control is granted

### 31.1 The conditions

All of these, otherwise the answer is 2 (or 8, or 9 for condition 10):

1. the pair has the control permission 1; a guest never;
2. the Resp granted bit 2, so the session runs at the rate of 10 ms;
3. T shares the whole desktop: every monitor, neither a window nor one
   monitor among several, checked as in section 31.3;
4. T knows whether the screen is locked (`LockedHint` of logind, or the
   ScreenSaver interface of the desktop) **and** the pair desktop and lock
   program in use is in the table of the supported desktops (section 38.2),
   where it is proved in the laboratory that the signal exists and
   updates;
5. the screen is not locked;
6. no other viewer has control, and no other viewer has a request pending;
7. the pair is not in the pause after a no (section 31.4);
8. the person on T said yes, with the code of the request (section 31.2),
   or the request reached its turn without confirmation (section 28.1);
9. the person accepted the window of the system for the RemoteDesktop
   session of the portal (always with `persist_mode` 0) within 30 s of the
   yes, or of the turn of a request without confirmation. T creates the RemoteDesktop session only after the yes. If the
   window is not accepted in 30 s, T closes the **session** of the portal
   with `Session.Close`, and answers 2, which counts as an expiry
   of the question, with the pause of 60 s. The same `Session.Close`
   holds for every other end of the pending request and for every end of
   the grant;
10. the control channel is fast enough: the round trip of the last
    PONG is at most 150 ms and the age of the echo at most 500 ms. T looks
    at it before it shows the question and again before it sends 1;
    otherwise it answers 9.

Conditions 1, 2, 5, 6 and 7 are known when the request arrives: if one of
them fails T answers at once (2, or 8 for condition 6), as do conditions 3
and 4 (2) and condition 10 (9) (the text lists the
answers but not when they come; an answer at once leaves no question shown
for a request that cannot be granted). Otherwise the request is queued for
its question. Conditions 3, 4 and 5 hold for the whole grant: T watches
them, and every step to 1, also after a suspension, evaluates them again. A yes with the right code, or the window of the system accepted,
while the grant is no longer possible (the video does not yet have the
current geometry, or condition 10 fails) answers 9 at once, without the
window or the grant; a request without a video yet (no
geometry known) is answered 2 at once, as one that fails condition 3.

### 31.2 The code of the request

A request without confirmation (section 28.1) has no question and no code
on T; R, which cannot tell, shows its code anyway while it waits. While
its request is pending, R shows in its frame, outside the rectangle
of the video, a code of 3 digits; the question on T has a field for those 3
digits, and Yes works only with the right code, and only 1 s after the
question appears; Enter in the field does not answer, and three wrong codes
count as a no.

    code = u32(first 4 bytes of HMAC-SHA256(K_code, epoch)) mod 1000

where K_code is the key `wfss1 code` of the session (section 10), epoch is
the u16 of the epoch, big-endian as every integer (section 1), and u32 reads
the 4 bytes big-endian (the byte order). The code is shown
as 3 decimal digits with leading zeros. On R the epoch is that of the last
CONTROL_STATE R has seen when it sends the request (0 if none); on T, the
current epoch of the session when the request arrives. For an honest R they
are the same; if they differ the person does not find the code and
the request ends in a no, never in a grant. The code is no secret against
R, which computes it; it makes the person on T compare a number with the
person who uses R, against the bombing of requests. While T has a session
that watches the screen of R (the other chain of the same pair), the
question says so, and while it is open the app on T covers the view of the
screen of R and mutes its audio.

### 31.3 Two portal sessions

The video comes from the ScreenCast session with which T shares the screen,
the same for every viewer, and does not change during control. The
commands go into the RemoteDesktop session that T creates for the grant,
with the sources of every monitor in it, because the absolute movement
(`NotifyPointerMotionAbsolute`) needs a stream of the same session; the
streams of that session only translate the coordinates.

- **The list of the monitors** is that of the Wayland outputs that the
  compositor announces to the app (`wl_output` with `xdg-output`, logical
  position and size). R does not declare it.
- **Condition 3** holds only if the streams of the video session and those
  of the RemoteDesktop session both cover every monitor of the list, one
  per monitor, with the same logical position and size (`position` and
  `size` of each stream in the answer of `Start`). A desktop whose portal
  does not give them does not offer control.
- **During the grant:** a change of geometry in either session or in the
  list leads to 6 and the new check; a stream that disappears from
  one of them, or a new monitor not covered by both, leads to 9.
- **Restore:** a ScreenCast session restored with a token that picks fewer
  monitors fails condition 3; the app says "share every screen to allow
  control" instead of granting on a part.

### 31.4 The pause after a no

The pause holds for every pair, without confirmation included: a request
in the pause is answered 2 at once. After a no, an expiry of the question or of the window, three wrong codes
or a withdrawal (a CONTROL_RELEASE, or the end of the session, while the
request is pending), a request of control from that pair has an automatic
no for 60 s; after 3 noes of control in 10 minutes, counted per pair
whatever the number of sessions, the automatic no lasts the 10 minutes
after the third; at the sixth no of control of the same pair in one hour
the app proposes to lower its control permission to 0. In the app on T a
button "accept the requests of <name> again" removes every automatic no of
that pair and resets the count of the 10 minutes, not that of the hour;
it is a protected screen (section 32.3) (T proposes once,
at the no that makes six in the last hour; the button counts the 10
minutes again from the instant it is pressed; a request answered 2 during
the pause is not itself a no). All these times are on the boot
clock (section 2).

## 32. How long a grant lasts

### 32.1 Ends

Until the end of the session, CONTROL_RELEASE (0), the switch or "Stop and
revoke" (3), 10 minutes without commands or the limit of the pair from the
start of the grant (4), the screen lock or a suspension of the system (5),
the permission lowered, or for a grant without confirmation its pair below
2 or the switch off (7), conditions gone (9). Silence, old echo and a
change of geometry (6) suspend without ending; the time of a suspension
counts in the limit. At every end or suspension T releases every key and button;
at every end T also closes the RemoteDesktop session of the portal. After
an end a new request is needed: question and window. A command counts for
the 10 minutes when T takes it under the rules of the epoch, that is
every frame `01` to `06` that pays its tokens, with an effect or not; the 10 minutes keep counting during a suspension. The 10 minutes are hygiene, not a boundary: an R that
wants to stay sends a command every 10 minutes, and the limit does not
restart with the commands.

- **The limit of the pair** is byte 790 of its record (section 6.5): 30
  minutes (`CONTROL_MAX_MS`, the default), one hour
  (`CONTROL_LIMIT_1_MS`), four hours (`CONTROL_LIMIT_2_MS`), eight hours
  (`CONTROL_LIMIT_3_MS`), or none at all. The limit in force counts: a
  shorter one holds at once, and ends with 4 a grant already longer; a
  longer one cannot be set during a grant (section 32.3). Without a limit
  every other end of this section still holds.

### 32.2 Switches and indicator on Wayland

- **The screen lock** is the switch always at hand: the shortcut of the
  system or the power key work even when R moves the pointer all the
  time, because the compositor handles them.
- **"Stop and revoke":** the button in the indicator of the app, and where
  the desktop offers it the global shortcut of the GlobalShortcuts portal,
  stop every command at once, release everything, send 3 and set to 0 the
  control permission of the pair that controls, without screens and
  without questions.
- **Indicators:** the one of the app (a permanent notification and an
  entry in the list of the sessions) is always there; the one of the
  system for remote input is counted on only on the supported desktops.
- **Detector of the lock settings:** where the desktop allows reading
  them, T reads at the start of the grant, and then continuously, the lock
  shortcut, the action of the power key, the automatic lock and the global
  shortcut of "Stop and revoke"; if they change during the grant, the grant
  ends with 9 and the app says so.
- **Detector at the end of the grant:** at the start of the grant T takes
  a snapshot of the permissions of WFSS (bytes 788 to 791 of every pair),
  of the switch of control without confirmation and of the list of the
  pairs; at the end it compares both the values in memory and the archive
  on disk with it, and tells the person every value of WFSS raised during
  the grant and every new pair; the values of WFAS v3 only if the library lets them be
  read.
- **No control with the screen locked**, by choice.

### 32.3 Protected settings during control

While a grant is active, the screens of WFSS for permissions (the limit of
a grant and the use while in use included), pairs, the switch of control
without confirmation, windows of pairing, guests and blocked combinations,
the settings of WFAS
v3 of the pairs that raise a permission or add a pair (the permissions of
reception and microphone), and the button that removes the pause of the
requests (section 31.4) do not open, and those already open close when the
grant begins, without applying changes not yet confirmed.
When the grant begins T also answers no to every question of approval of a
pairing of WFAS v3 waiting in the queue. The only action
always available is lowering, with "Stop and revoke". No consent question
appears (new requests receive busy).

### 32.4 Restore tokens of the portal

RemoteDesktop always with `persist_mode` 0: the window of the system
appears at every grant and is the only consent that R cannot click.
ScreenCast alone (watching, without control) with `persist_mode` 1 and the
token only in memory; `persist_mode` 2 is not used, and no token goes to
disk.

## 33. Commands

### 33.1 The frames

| Type | Name | Length | Content | Limits |
| --- | --- | --- | --- | --- |
| `01` | MOUSE_ABS | 4 | x u16, y u16 | 0 to 65535 on the rectangle of the video in force (section 33.3) |
| `02` | MOUSE_REL | 4 | dx i16, dy i16 | logical pixels, each from -4096 to 4096 |
| `03` | BUTTON | 2 | button u8, state u8 | button 1 left, 2 middle, 3 right, 4 back, 5 forward; state 0 up, 1 down |
| `04` | SCROLL | 4 | vertical i16, horizontal i16 | in 1/120 of a notch, positive is down and right; each from -1920 to 1920 |
| `05` | KEY | 3 | code u16, state u8 | a USB HID usage of the keyboard page (0x07), only 0x04 to 0x65 and 0xE0 to 0xE7; state 0 up, 1 down |
| `06` | TEXT | 1 + n | flags u8, n bytes of UTF-8 | flags: bit 0 the last piece, the others zero; n from 1 to 220; section 33.6 |
| `07` | RELEASE_ALL | 0 | - | release everything that is pressed |
| `08` | VIDEO_WANTED | 1 | 0 or 1 | 0: R does not want the video and T stops sending it to R; 1: R wants it again |

The integers are big-endian (section 1); i16 is two's complement.

### 33.2 Checks of the fields

These are the limits of the fields of section 19.1: a command outside them
closes with BYE 4 in every state, also when the rules of the epoch would
drop it, because the check of the record comes before them (19.1):

- MOUSE_REL and SCROLL outside their ranges; BUTTON outside 1 to 5; a state
  of BUTTON or KEY other than 0 and 1; a code of KEY outside the list (it
  excludes 0x66 Power, 0x67 to 0xA4 and everything else outside the two
  ranges); VIDEO_WANTED other than 0 and 1;
- TEXT with a flag bit other than bit 0, with n outside 1 to 220, with
  bytes that are not valid UTF-8 by themselves (a piece is cut between two
  characters), or with a character of the classes that close (section
  33.7).

Each of these closes with BYE 4, as a check of the record, in every
state. An honest R never sends them.

### 33.3 Geometry

- **The rectangle** is that of the video of the current epoch: the picture
  that T composes with every shared monitor, in logical pixels. Its origin
  is the top left corner of the smallest rectangle that holds every
  monitor of the list (section 31.3), and its sides W and H are those of
  that rectangle; the picture of CONFIG is that rectangle scaled.
- **On T:** pixel = round(value x (side - 1) / 65535), that is
  `(value x (side - 1) + 32767) div 65535` (65535 is odd, so there is no
  half), x with W and y with H. The rectangles of the monitors are half
  open (left and top sides included, right and bottom excluded), so every
  point belongs to at most one monitor; T translates the point into the
  RemoteDesktop stream of that monitor, at the logical coordinates of the
  point minus the position of the monitor
  (`NotifyPointerMotionAbsolute`).
- **Empty zones:** a point in no monitor (monitors of different sizes or
  laid out in steps) goes to the nearest point of the nearest monitor: for
  each monitor the point clamped into it, the one at the smallest squared
  distance, and among equals the monitor that comes first in the order of
  their positions, top to bottom and then left to right (the measure and the order among equals).
- **On R:** R maps a point of the picture that it shows back to the
  picture of CONFIG (width w and height h, before the rotation of CONFIG),
  at the pixel (px, py), and sends x = round(px x 65535 / (w - 1)), and 0
  when w is 1; the same for y with h.
- **MOUSE_REL:** T keeps the pixel of the rectangle at which it last put
  the pointer in the current epoch; at each step to 1, before any MOUSE_ABS
  or MOUSE_REL, it is the centre, ((W - 1) div 2, (H - 1) div 2). A
  MOUSE_REL moves it by (dx, dy), clamped into 0 to W - 1 and 0 to H - 1,
  and then goes as a MOUSE_ABS to that pixel, empty zones included
  (the start and the clamp).
- A command computed on an old geometry never arrives: a change of
  geometry passes through 6 and a new epoch (section 30.5). Test vectors in
  the CI: corners, borders between monitors, empty zones, two different
  scales.

### 33.4 Key codes: USB HID to evdev

The KEY codes are usages of the keyboard page (0x07) of the USB HID Usage
Tables. T gives the portal (`NotifyKeyboardKeycode`) the evdev code of the
table below, fixed by this document and the same as the table
`hid_keyboard` of the Linux kernel (`drivers/hid/hid-input.c`) for these
usages: both 0x31 and 0x32 (Non-US # and ~) give `KEY_BACKSLASH`, as in
Linux, 0x64 gives `KEY_102ND` and 0x65 `KEY_COMPOSE`.

| HID | Key | evdev | Code |
| --- | --- | --- | --- |
| `04` | a | `KEY_A` | 30 |
| `05` | b | `KEY_B` | 48 |
| `06` | c | `KEY_C` | 46 |
| `07` | d | `KEY_D` | 32 |
| `08` | e | `KEY_E` | 18 |
| `09` | f | `KEY_F` | 33 |
| `0A` | g | `KEY_G` | 34 |
| `0B` | h | `KEY_H` | 35 |
| `0C` | i | `KEY_I` | 23 |
| `0D` | j | `KEY_J` | 36 |
| `0E` | k | `KEY_K` | 37 |
| `0F` | l | `KEY_L` | 38 |
| `10` | m | `KEY_M` | 50 |
| `11` | n | `KEY_N` | 49 |
| `12` | o | `KEY_O` | 24 |
| `13` | p | `KEY_P` | 25 |
| `14` | q | `KEY_Q` | 16 |
| `15` | r | `KEY_R` | 19 |
| `16` | s | `KEY_S` | 31 |
| `17` | t | `KEY_T` | 20 |
| `18` | u | `KEY_U` | 22 |
| `19` | v | `KEY_V` | 47 |
| `1A` | w | `KEY_W` | 17 |
| `1B` | x | `KEY_X` | 45 |
| `1C` | y | `KEY_Y` | 21 |
| `1D` | z | `KEY_Z` | 44 |
| `1E` | 1 | `KEY_1` | 2 |
| `1F` | 2 | `KEY_2` | 3 |
| `20` | 3 | `KEY_3` | 4 |
| `21` | 4 | `KEY_4` | 5 |
| `22` | 5 | `KEY_5` | 6 |
| `23` | 6 | `KEY_6` | 7 |
| `24` | 7 | `KEY_7` | 8 |
| `25` | 8 | `KEY_8` | 9 |
| `26` | 9 | `KEY_9` | 10 |
| `27` | 0 | `KEY_0` | 11 |
| `28` | Enter | `KEY_ENTER` | 28 |
| `29` | Escape | `KEY_ESC` | 1 |
| `2A` | Backspace | `KEY_BACKSPACE` | 14 |
| `2B` | Tab | `KEY_TAB` | 15 |
| `2C` | Space | `KEY_SPACE` | 57 |
| `2D` | - and _ | `KEY_MINUS` | 12 |
| `2E` | = and + | `KEY_EQUAL` | 13 |
| `2F` | [ and { | `KEY_LEFTBRACE` | 26 |
| `30` | ] and } | `KEY_RIGHTBRACE` | 27 |
| `31` | \ and \| | `KEY_BACKSLASH` | 43 |
| `32` | Non-US # and ~ | `KEY_BACKSLASH` | 43 |
| `33` | ; and : | `KEY_SEMICOLON` | 39 |
| `34` | apostrophe and quotation mark | `KEY_APOSTROPHE` | 40 |
| `35` | grave accent and tilde | `KEY_GRAVE` | 41 |
| `36` | , and < | `KEY_COMMA` | 51 |
| `37` | . and > | `KEY_DOT` | 52 |
| `38` | / and ? | `KEY_SLASH` | 53 |
| `39` | Caps Lock | `KEY_CAPSLOCK` | 58 |
| `3A` | F1 | `KEY_F1` | 59 |
| `3B` | F2 | `KEY_F2` | 60 |
| `3C` | F3 | `KEY_F3` | 61 |
| `3D` | F4 | `KEY_F4` | 62 |
| `3E` | F5 | `KEY_F5` | 63 |
| `3F` | F6 | `KEY_F6` | 64 |
| `40` | F7 | `KEY_F7` | 65 |
| `41` | F8 | `KEY_F8` | 66 |
| `42` | F9 | `KEY_F9` | 67 |
| `43` | F10 | `KEY_F10` | 68 |
| `44` | F11 | `KEY_F11` | 87 |
| `45` | F12 | `KEY_F12` | 88 |
| `46` | Print Screen | `KEY_SYSRQ` | 99 |
| `47` | Scroll Lock | `KEY_SCROLLLOCK` | 70 |
| `48` | Pause | `KEY_PAUSE` | 119 |
| `49` | Insert | `KEY_INSERT` | 110 |
| `4A` | Home | `KEY_HOME` | 102 |
| `4B` | Page Up | `KEY_PAGEUP` | 104 |
| `4C` | Delete | `KEY_DELETE` | 111 |
| `4D` | End | `KEY_END` | 107 |
| `4E` | Page Down | `KEY_PAGEDOWN` | 109 |
| `4F` | Right Arrow | `KEY_RIGHT` | 106 |
| `50` | Left Arrow | `KEY_LEFT` | 105 |
| `51` | Down Arrow | `KEY_DOWN` | 108 |
| `52` | Up Arrow | `KEY_UP` | 103 |
| `53` | Num Lock | `KEY_NUMLOCK` | 69 |
| `54` | Keypad / | `KEY_KPSLASH` | 98 |
| `55` | Keypad * | `KEY_KPASTERISK` | 55 |
| `56` | Keypad - | `KEY_KPMINUS` | 74 |
| `57` | Keypad + | `KEY_KPPLUS` | 78 |
| `58` | Keypad Enter | `KEY_KPENTER` | 96 |
| `59` | Keypad 1 | `KEY_KP1` | 79 |
| `5A` | Keypad 2 | `KEY_KP2` | 80 |
| `5B` | Keypad 3 | `KEY_KP3` | 81 |
| `5C` | Keypad 4 | `KEY_KP4` | 75 |
| `5D` | Keypad 5 | `KEY_KP5` | 76 |
| `5E` | Keypad 6 | `KEY_KP6` | 77 |
| `5F` | Keypad 7 | `KEY_KP7` | 71 |
| `60` | Keypad 8 | `KEY_KP8` | 72 |
| `61` | Keypad 9 | `KEY_KP9` | 73 |
| `62` | Keypad 0 | `KEY_KP0` | 82 |
| `63` | Keypad . and Delete | `KEY_KPDOT` | 83 |
| `64` | Non-US \ and \| | `KEY_102ND` | 86 |
| `65` | Application | `KEY_COMPOSE` | 127 |
| `E0` | Left Control | `KEY_LEFTCTRL` | 29 |
| `E1` | Left Shift | `KEY_LEFTSHIFT` | 42 |
| `E2` | Left Alt | `KEY_LEFTALT` | 56 |
| `E3` | Left GUI | `KEY_LEFTMETA` | 125 |
| `E4` | Right Control | `KEY_RIGHTCTRL` | 97 |
| `E5` | Right Shift | `KEY_RIGHTSHIFT` | 54 |
| `E6` | Right Alt | `KEY_RIGHTALT` | 100 |
| `E7` | Right GUI | `KEY_RIGHTMETA` | 126 |

The buttons of BUTTON go to the portal (`NotifyPointerButton`) with these
evdev codes, of `include/uapi/linux/input-event-codes.h` of Linux:

| Button | Name | evdev | Code |
| --- | --- | --- | --- |
| 1 | left | `BTN_LEFT` | 0x110 |
| 2 | middle | `BTN_MIDDLE` | 0x112 |
| 3 | right | `BTN_RIGHT` | 0x111 |
| 4 | back | `BTN_SIDE` | 0x113 |
| 5 | forward | `BTN_EXTRA` | 0x114 |

### 33.5 Keys and buttons on T

- T keeps the keys and buttons it has pressed and not released. A down for
  a key already pressed and an up for a key not pressed are ignored; R
  sends only changes of state, never autorepeat. At most 16 keys pressed
  together: one more down is ignored. Buttons follow the same rule
  (the text says it of the keys).
- **Blocked combinations, by default:** Ctrl+Alt+Delete, Ctrl+Alt+Backspace,
  Ctrl+Alt+F1 to F12, Alt+Print Screen (SysRq). T does not apply a down
  that, with the keys pressed on T, would complete one of them; Ctrl is
  0xE0 or 0xE4, Alt is 0xE2 or 0xE6, Delete is 0x4C and also 0x63 (Keypad
  . and Delete, which is Delete with Num Lock off), Backspace 0x2A, F1 to
  F12 0x3A to 0x45, Print Screen 0x46 (the codes, keypad
  Delete, and the down that completes the combination whatever its order).
  Super (0xE3, 0xE7) stays allowed, with an option that blocks its downs.
  A down not applied leaves the key not pressed on T, so its up is ignored.
  Defence in depth, not a boundary.
- **Releasing everything** (every end, suspension, RELEASE_ALL, and every
  step to 1, after which R sends RELEASE_ALL) is an up for every key and
  button pressed on T, and the pointer position of MOUSE_REL starts again
  from the centre at the next step to 1.

### 33.6 TEXT in pieces

- Each piece is valid UTF-8 by itself, that is cut between two characters;
  the whole text, up to the piece with bit 0, is at most 4096 bytes, and T
  checks it while it gathers the pieces (beyond: BYE 4). **T keeps the
  pieces and applies the text only whole**, when the piece with bit 0
  arrives; every change of state drops the pieces held without applying
  any. So a suspension or an end in the middle never leaves half a
  line or half a password written.
- **Between the pieces:** while T holds pieces of a text, between
  one piece and the next only other pieces of the same text, VIDEO_WANTED,
  which does not touch the input, and RELEASE_ALL, which drops the pieces
  held without applying them and releases everything, may arrive among the
  commands. The frames that are not commands follow their own rules: those
  that change the state (CONTROL_RELEASE, BYE) drop the pieces as every
  change of state, the others (CONTROL_ACK, AUDIO_ACK, GROUP_ACK, PREFS,
  PONG, REKEY_PART, ENTRY_KEY and the rest) do not touch them. A
  MOUSE_ABS, MOUSE_REL, BUTTON, SCROLL or KEY between two pieces closes
  with BYE 4.
- **Modifiers:** T applies a text only if at that moment no
  modifier (0xE0 to 0xE7) is pressed on T by a KEY; otherwise it drops it
  without applying it and without closing. R sends the pieces of a text
  only when it holds no modifier pressed towards T.
- **What is applied** is the text without the characters not assigned in
  the version of the tables (section 33.7), through the keyboard of the
  RemoteDesktop session; a text left empty is not applied.

### 33.7 TEXT: the characters, and the tables of Unicode

- The classes are read from the tables of the Unicode Character Database
  version 18.0.0, the same for R and for T, not from those of the library
  of the system: the General_Category of every code point, from the file
  `extracted/DerivedGeneralCategory.txt`.
- **Allowed:** the categories of letters (L), marks (M), numbers (N),
  punctuation (P), symbols (S) and space (Zs), plus line feed (U+000A) and
  tab (U+0009); of the format characters (Cf) only U+200C (ZWNJ) and
  U+200D (ZWJ). The line feed is only U+000A: U+000D is a control,
  which R removes.
- **Close with BYE 4:** controls (Cc) but line feed and tab; every other
  format character (Cf: the bidirectional controls U+061C, U+200E, U+200F,
  U+202A to U+202E, U+2066 to U+2069, the tags U+E0001 and U+E0020 to
  U+E007F, the soft hyphen U+00AD and the rest); private use (Co);
  surrogates (Cs, which valid UTF-8 cannot carry); line and paragraph
  separators (Zl, Zp).
- **Skipped without closing:** a code point not assigned in that version
  (Cn, noncharacters included). It is not injected, and an honest R with a
  newer version does not lose the session.
- R removes the characters that close and those not assigned before it
  sends, with the same tables, so an honest R is never closed.
- **The tables** come from the file `extracted/DerivedGeneralCategory.txt`
  of the Unicode Character Database 18.0.0 (SHA-256
  `d6b151d2d40ee9b1876d26f417980f45ffae47b6055ccf7203cb31f07a030f94`):
  28 ranges close and 735 are not assigned.

### 33.8 VIDEO_WANTED

VIDEO_WANTED holds for every session, guests included, in every state and
outside the rules of the epoch: it decides only the video of the
viewer that sends it. With several viewers T keeps sending it to the
others. A 1 after a 0 counts as a recovery of that viewer. With
VIDEO_WANTED 0, R sends no input commands.

### 33.9 Buckets

A bucket of tokens per session, **counted in records and not with the
clock**. Every frame `01` to `08` costs 1 token, except TEXT: its pieces
cost nothing, and the whole text costs ceil(L / 4) tokens, at least 1,
where L is its bytes (at most 4096, so at most 1024 tokens), paid once,
with the piece with bit 0.

- **T:** 2048 tokens at the start of the session; at every valid record of
  R, before it looks at its frames, T adds 10 tokens (1000 per second at
  the rate of 10 ms) without going above 2048; a command, or a whole text,
  that finds no tokens closes with BYE 4. The commands that T drops for the
  epoch or for the echo cost nothing; RELEASE_ALL and VIDEO_WANTED always
  cost their token.
- **R:** 1024 tokens at the start of the session; before it fills each
  record that it sends, R adds 8 tokens (800 per second) without going
  above 1024 (before, as T adds before it reads); it puts
  in a record no command that its bucket does not have, and it keeps the
  piece with bit 0 until the bucket has the cost of the whole text (a full
  text, from an empty bucket, waits about 1.3 s).
- **Why an honest R is never closed:** starting full, after every
  record T has at least the tokens of R plus 1024: if it holds before a
  record, after the refill T has min(2048, T + 10) >= min(2048, R + 1032)
  = min(1024, R + 8) + 1024, and the commands of the record cost T at most
  what they cost R. TCP delivers the records in order, so the count
  depends on neither delay, bursts nor clocks.
- **A hostile R** that sends records faster than its rate pays them with
  the reserve of records (section 18.1): in a state 1 lasting d seconds T
  applies at most 2048 + 3500 + 1020 d tokens. The buckets are
  defence in depth: they limit the rate of the injected events, so the
  input queue of the desktop does not fill and "Stop and revoke" stays
  ready.

## 34. Rules on T

- **Blocked combinations** as in section 33.5.
- **No commands on the lock screen:** with the lock the grant ends (5), and
  control is offered only where the lock signal is proved (condition 4).
- **Application** only through the RemoteDesktop portal of Wayland, on the
  supported desktops. Where the backend of the portal does not implement
  RemoteDesktop (for example `xdg-desktop-portal-wlr`), the Resp never
  grants bit 2 and the app says why ("this desktop does not offer remote
  control"). The Android app as transmitter accepts no commands: it never
  grants bit 2.
- **Activity on screen:** only counts (keys pressed, clicks, characters of
  text), never the contents, which could be passwords; only in memory,
  erased at the end of the session.
- **The bytes of the commands:** the activity of the control
  is in the class of the keys (section 0.2: locked memory, erased as soon
  as it is not needed). On T the pieces of a TEXT are
  gathered in a buffer of at most `TEXT_MAX` bytes that never grows by
  reallocation, so that no copy is left behind in freed memory; the
  buffer, the text filtered from it and the body of every command are
  erased when the command is applied or dropped, and at the end of the
  session. On R the same holds for the text the person types, its pieces,
  the commands waiting and the records written. A debugging print of these
  values shows their name, never their bytes.

## 35. Rules on R

- The commands wait for the next record, at most 10 ms. Those that do not
  fit in a record go to the next one, in order. A MOUSE_ABS replaces the
  one before it only when that one is the last command waiting (with
  nothing between them, a SCROLL or a KEY also keeps its position). Keys, buttons and text are never dropped, except when the
  grant ends or is suspended.
- R respects its bucket (section 33.9), counted on the records that it
  sends, and the limit on the requests (section 30.6); it sends no
  CONTROL_REQUEST while one is pending; it sends at most one record per
  turn of its raw clock (section 18); it answers every PING with a PONG in
  the first record after receiving it (section 20).
- R cuts the text into pieces of at most 220 bytes, between two
  characters, filters it with the tables of section 33.7 and sends it in
  the next records: the other input commands wait in the queue until the
  piece with bit 0, which leaves when the bucket has the cost of the whole
  text. It sends it only when it holds no modifier pressed towards T: if the person holds one, the text waits for its release.
- When R loses the focus or the person closes the view of the commands, R
  sends RELEASE_ALL, in any state, even in the middle of a text:
  then it does not send the pieces that remain.
- **Keys only to the one that controls:** R sends the input
  commands `01` to `06` only in state 1, and KEY and TEXT only while the
  view of the remote screen has the focus. No clipboard synchronisation,
  by choice.
- **State 1 only on request:** R accepts state 1 only as the first
  answer to one of its CONTROL_REQUEST, even if meanwhile it withdrew it
  with a CONTROL_RELEASE that T had not yet seen, or as a resume, that is
  when the last state it has seen is a 6 that arrived while it was in
  state 1; any other CONTROL_STATE 1 closes with BYE 4, and in a
  session without bit 2 it always closes. A CONTROL_STATE 6 that does not
  arrive in state 1 also closes with BYE 4. A CONTROL_STATE whose
  epoch is not that of the previous one plus 1 (the first 1) closes with
  BYE 4 (for an honest T it always holds, and the code of the request
  rests on it).
- **A frame that T cannot draw:** R shows the video
  always inside a frame drawn by R, outside the rectangle of the video,
  with the name R gave the pair and the state ("only watching" or "you are
  controlling"); in state 1, even in full screen, a band of R always
  visible ("you are controlling the screen of <name>"); R asks nothing
  inside the rectangle of the video; R never inhibits the shortcuts of its
  compositor (`keyboard-shortcuts-inhibit-unstable-v1` or similar), and
  offers the combinations that its system keeps in a menu of the frame;
  the code of the request (section 31.2) is in the frame while the request
  is pending.
- **Video behind:** in state 1 R keeps the queue of the decoder
  short: if the frame it shows has a capture instant more than 300 ms older
  than that of the most recent complete frame, R drops the frames waiting
  and asks for a keyframe with RECOVER reason 1. While it stays behind by
  more than 500 ms, R sends RELEASE_ALL once and then no input command,
  drops those the person gives, and says so in the frame ("video late:
  commands paused").
- **Video stopped:** in every session with bit 2, for the
  whole session, T sends a frame at least every 100 ms (section 24.3); R, in
  state 1, pauses the commands as when the video is behind, when no
  complete frame has
  arrived for 500 ms on its raw clock.

## 36. The isolated decoder

Part 6: the processes of the desktop that run the code of third parties on
hostile input, how they start, what restricts them and how they talk with
the main process.

### 36.1 Rule and processes

**Rule:** no third-party decoder runs in the process that holds keys,
chains and sockets. Code that runs in the decoder, in any of its threads,
MUST find itself in a process without keys, without network, without files,
and with nothing to read but the stream that T already sent it.

**Android.** The video with MediaCodec, which runs in a separate process of
the system; the Opus audio with MediaCodec too, so that no third-party
decoder enters the process of the app. The isolation is that of the
platform.

**Desktop: two kinds of process.**

| Process | Holds | Never holds |
| --- | --- | --- |
| Main | the core of the protocol, the C library of WFAS v3, keys and chains, sockets, portals, the user interface | libavcodec, the Opus decoder, the video and Opus encoders (section 37): it never loads them |
| Decoder, one per session that receives media | libavcodec (only its software H.264 and H.265 decoders), the Opus decoder, the minimum of the core for the local protocol (section 36.5) | keys, counters, network sockets, files, portals, the rest of the app |

**Kernel of the desktop: Linux 5.9 or later**, because `close_range` of step 2 (section 36.2)
exists only from 5.9, in the decoder child and in the encoder child;
`SECCOMP_RET_KILL_PROCESS` exists from 4.14. On an older kernel the desktop
app neither decodes nor encodes, and says so; Android does not change.

**The order.** Seccomp and Landlock bind the thread that installs
them and the threads it creates afterwards, not threads that already exist;
libavcodec creates its worker threads when the codec is opened, and the
decoding runs there. So in the child **no thread exists before the
restrictions**: they are installed while the child has one thread, and only
then is the decoder opened. Neither `SECCOMP_FILTER_FLAG_TSYNC` nor the
TSYNC of Landlock is used: the order makes them useless, and it does not
depend on the version of the kernel.

**The decoder process cannot be started without the app.** There is no
decoder program of its own: the child is the native binary of the app
(`/proc/self/exe`) with an entry point for the decoder. If the desktop
app runs on a JVM, its native binary is the launcher of the app, which
creates the JVM inside itself (the invocation API of JNI) in its normal
mode only: in a child mode no JVM, and no thread of any kind, exists before
the restrictions. The same holds for the encoder process (section 37).

**The checks of the start.** In a child mode the binary
checks, before anything else of step 2 but `close_range` and
`PR_SET_PDEATHSIG`, that the running main process of the app started it,
and exits at the first check that fails, without writing anything on any
descriptor:

1. exactly three arguments (section 36.5), the PID equal to `getppid()`
   and not 1;
2. descriptor 0 is a connected Unix socket of type `SOCK_SEQPACKET`
   (`SO_TYPE`) whose peer is that parent: `SO_PEERCRED` gives that PID, and
   the UID and GID of the child;
3. descriptor 1 is a memfd whose seals (`F_GET_SEALS`) are exactly
   `F_SEAL_SHRINK`, `F_SEAL_GROW` and `F_SEAL_SEAL`;
4. the environment is empty;
5. START arrives on descriptor 0 within 1 s of the start of the child.

Started by hand, from a shell, a script or another program, the binary in a
child mode finds no such parent, socket or zone, and exits: it decodes
nothing outside the app. The main process never passes its end of the pair,
or the zone, to any other process. **What the checks do not stop**, and
this document does not promise: a program of the same user that imitates
the main process (it creates the pair and the sealed zone and becomes the
parent itself) can still start it, as it could load a decoder of its own;
such a program already has everything the user has (section 39, row
"Archive and keystore"). The executable of the parent cannot be compared
through `/proc`: the main process is not dumpable, so its `/proc/PID/exe`
is closed to the child.

### 36.2 Start

For each session that receives media:

1. **In the main process.** Every descriptor of the main process is opened
   with `CLOEXEC` (`O_CLOEXEC`, `SOCK_CLOEXEC`, `MFD_CLOEXEC`), so that no
   descriptor passes to the child, even in the window before `close_range`.
   The main process creates a pair of Unix sockets `SOCK_SEQPACKET` and a
   shared zone with `memfd_create` and `MFD_ALLOW_SEALING`, gives the zone
   its fixed size (section 36.6) and seals it with `F_SEAL_SHRINK`,
   `F_SEAL_GROW` and `F_SEAL_SEAL` before it passes it: a compromised child
   cannot shorten it and make the main process take a SIGBUS while it
   copies the pixels. It sets `SO_PASSRIGHTS` to 0 on its own end
   of the pair where the kernel offers it (section 36.5). Then it starts
   its own native binary (`/proc/self/exe`, section 36.1) with
   `posix_spawn`, with the socket on descriptor 0 and
   the zone on descriptor 1 through the file actions of `posix_spawn`
   (`posix_spawn_file_actions_adddup2`), with the arguments of section
   36.5, which put it in decoder mode before anything else is initialised,
   and with an empty environment. The main process always starts the
   children from the same thread, which lives as long as the process:
   `PR_SET_PDEATHSIG` follows the thread that created the child, not the
   process, and a child started from a thread of a pool that ends would
   receive SIGKILL for no reason, count as a restart and lead to a false
   accusation of a malicious stream. At its own start the main
   process removes `READ_IMPLIES_EXEC` and `ADDR_NO_RANDOMIZE` from its
   personality, which the child inherits, and the binary is linked with
   `-z noexecstack`: on older kernels a binary without the declaration of
   a non-executable stack receives `READ_IMPLIES_EXEC` at start.
2. **In the child, in this order, with one thread:**
   - `close_range` of every descriptor but 0 and 1;
   - `PR_SET_PDEATHSIG` with SIGKILL, and right after it the check that
     `getppid()` is the PID it received (if the main process has already
     died the signal would never come: the child exits);
   - the checks of the start of section 36.1: the child exits at the first
     that fails;
   - `PR_SET_DUMPABLE` 0 and `RLIMIT_CORE` 0;
   - it reads START, the first message of the main process (section 36.5), within 1 s of its start, which gives the values the next
     steps need;
   - `mallopt(M_ARENA_MAX, 1)`: with glibc every thread may have a
     `malloc` arena of its own, and on 64 bits each arena reserves 64 MiB of
     addresses, outside the formula;
   - the number of the threads of the decoder and the size of their stacks
     are fixed (section 36.7), never chosen by libavcodec from the number
     of CPUs: every stack reserves address space, and a number chosen
     afterwards could pass the ceiling on a machine with many CPUs;
   - `RLIMIT_AS` to the ceiling of section 36.7;
   - `fstat` of descriptor 1, whose size MUST be the one START implies
     (section 36.6), and `mmap` of the zone;
   - where the kernel allows it, new and empty user and network namespaces
     (`unshare`), noting whether it succeeded;
   - the check that `/proc/self/task` holds one thread; otherwise the
     child exits;
   - **personality:** the child reads its own with
     `personality(0xffffffff)`, which does not change it, and exits if
     `READ_IMPLIES_EXEC` is set (with it every `mmap` with `PROT_READ`
     becomes executable, and the ban of `PROT_EXEC` in the filter would no
     longer help) or `ADDR_NO_RANDOMIZE`.
3. **Then the restrictions, still with one thread:**
   `PR_SET_NO_NEW_PRIVS`; Landlock, if the kernel offers it, with the mask
   of the rights computed from the ABI version that the running kernel
   declares (not fixed at build time: new versions add rights) and no rule,
   so no file; from ABI 4 also no TCP port (`bind` and `connect`); from ABI
   6 also the scopes, that is no abstract Unix socket and no signal to a
   process outside the domain. **Offered means active:**
   the child first asks the ABI version (`landlock_create_ruleset` with
   `LANDLOCK_CREATE_RULESET_VERSION`, which opens no descriptor); if the
   kernel answers that Landlock is absent or disabled at boot, the layer is
   missing and the settings say so; if it answers with a version, every
   error afterwards (creating the rules, applying them with
   `landlock_restrict_self`) is a fault, and the child exits instead of
   going on without. The descriptor of the rules is closed right after they
   are applied. **Only now `RLIMIT_NOFILE` to 2**, that is no descriptor
   beyond 0 and 1 (the limit is one more than the highest number a new
   descriptor may get, not a count). So the child has no stderr, and it
   writes its errors on the socket (ERROR, section 36.5). The check of the
   threads, which opens `/proc/self/task`, and Landlock, whose rules are a
   new descriptor, both come before this limit. Then the seccomp
   filter (section 36.3), whose installation opens no descriptor. Landlock
   and seccomp cover each other: where Landlock is present, an error in the
   list of seccomp opens no file, no network and no signal.
4. **Only now is the decoder opened**, and it creates its threads, which
   are born inside the filter and inside the domain of Landlock. The child
   sends LAYERS (section 36.5). It reads no byte of the stream before.
5. **End of the child:** besides `PR_SET_PDEATHSIG`, the child ends at the
   end of file on the socket.

### 36.3 The seccomp filter

**Before any other rule:** if `seccomp_data.arch` is not the native
architecture (`AUDIT_ARCH_X86_64`, or `AUDIT_ARCH_AARCH64`),
`SECCOMP_RET_KILL_PROCESS`; then, on x86_64, every call number with the bit
of x32 (`__X32_SYSCALL_BIT`, 0x40000000), `SECCOMP_RET_KILL_PROCESS`.
Without these two checks the same number is another call in another ABI:
`int 0x80` runs the i386 table, where the number of `munmap` (11), which the
list allows, is `execve`; and a call of x32 passes a list written for
x86_64.

Then the list of the allowed calls. Everything else is
`SECCOMP_RET_KILL_PROCESS`, with one exception: `clone3` answers `ENOSYS`,
never KILL (seccomp cannot read the flags of `clone3`, which are in a
structure in memory; with ENOSYS the libc falls back on `clone`, which can
be filtered; any other answer would prevent the creation of threads).

**The list is not written by hand:** the CI derives it with `strace -f` on
the real child decoding the test streams, reviews it entry by entry and
fixes it in the implementation; every new entry goes through a review.
Until then the table below is the ceiling:
the derived list may only be narrower (fewer calls, or tighter conditions),
and a call outside these rows is a change of this document.

| Calls | Condition on the arguments |
| --- | --- |
| `read`, `write`; and only if the libc in use issues them, `readv`, `writev`, `sendto`, `recvfrom` | descriptor 0 or 1 only; `sendto` and `recvfrom` with a null address; never a call that carries descriptors |
| `mmap` | the protections never with `PROT_EXEC` (an executable anonymous `mmap` is worth an `mprotect`); anonymous (`MAP_ANONYMOUS`, descriptor -1) or on a descriptor that the child received, that is 1 (a descriptor opened by a library before the restrictions would otherwise stay mappable for writing, because Landlock checks the rights at the opening) |
| `mprotect` | the protections never with `PROT_EXEC` |
| `munmap`, `mremap`, `madvise`, `brk` | none |
| `futex` | none |
| the clocks (for example `clock_gettime`, `clock_nanosleep`, `nanosleep`) | none |
| `exit`, `exit_group` | none |
| `rt_sigaction`, `rt_sigprocmask`, `rt_sigreturn`, `sigaltstack` | none |
| `tgkill` | the first argument is the PID of the child (the filter knows it when it is installed) |
| `clone` | exactly the set of flags that the creation of a thread by the libc in use passes |
| `clone3` | answers `ENOSYS` |
| the other calls that the real child makes, for example `rseq`, `set_robust_list`, `getrandom`, the reading of the affinity of the CPUs (`sched_getaffinity`) | as the review of the CI fixes them |

**Excluded in particular**, whatever strace shows: `personality`, `socket`,
`connect`, `sendmsg`, `sendmmsg`, `recvmsg` and `recvmmsg` (`sendmsg` carries descriptors, `SCM_RIGHTS`, up to 253 per message, and
descriptors in flight on Unix sockets are a known way of the kernel out of
a sandbox), `open` and `openat`, `execve` and `execveat`, `ptrace`,
`process_vm_readv` and `process_vm_writev`, `io_uring_*`, `bpf`,
`memfd_create`, `ftruncate`, `pkey_mprotect` and the other `pkey_*` calls,
`kill`, `tkill` and `rt_sigqueueinfo` (so that a compromised child sends no
signal to another process of the user).

### 36.4 Mandatory and optional layers

Seccomp is mandatory: without the seccomp filter the desktop does not
decode, and says so. Landlock and the namespaces are declared improvements:
the settings say which layers are active at that moment (from LAYERS,
section 36.5). On Ubuntu 24.04 and later, unprivileged user namespaces are
restricted by AppArmor and `unshare` may succeed halfway (a namespace
without capabilities): the child treats it as "namespace not available".

### 36.5 The local protocol

The main process sends only access units already decrypted that passed the
checks of section 24.5, Opus frames, and the values of the session that the
decoder needs: never keys, counters, indices or headers. Everything the
child sends is hostile input to the main process: it checks every message
as a datagram of the network, reads from the zone only pixels and samples
of sizes it already knows, and copies them once into the texture or the
output buffer, without interpreting them and without reading them again.

**Arguments.** Exactly three: the path the executable was started with,
`--wfss-decoder` (or `--wfss-encoder`, section 37), and the PID of the main
process in decimal, without sign or leading zeros. The executable looks at
the mode before it initialises anything else; in a child mode, arguments of
another shape make it exit, as every check of the start does (section
36.1).

**Messages.** Every message, in both directions, is exactly 32 bytes, one
datagram of the `SOCK_SEQPACKET` pair; integers are big-endian (section 1):

| Offset | Bytes | Field |
| --- | --- | --- |
| 0 | 1 | type |
| 1 | 3 | reserved, zero |
| 4 | 4 | number of the message in its direction, from 0, one more each time |
| 8 | 24 | the fields of the type, then zero bytes |

A message of another length (the main process reads with `recvmsg` into a
buffer of 33 bytes, so a longer one shows itself), with `MSG_TRUNC` or
`MSG_CTRUNC`, of an unknown type, with a reserved or padding byte not zero,
with a number other than the next, or with a field out of its range, is
out of format. The main process reads with `recvmsg` without a control
buffer, and never turns on `SO_PASSCRED` or `SO_PASSPIDFD` on its end: a
descriptor that arrived anyway is closed in the kernel and never enters its
table (where the kernel offers `SO_PASSRIGHTS`, Linux 6.16 and
later, a sending with descriptors already fails with EPERM).

From the main process to the decoder (fields from offset 8):

| Type | Name | Fields |
| --- | --- | --- |
| `01` | START | codec u8 (1 H.264, 2 H.265); width u16 and height u16, the maxima of the Init of R; D u16, the largest video datagram of the session (section 24.1); threads u8 (1 to 8, section 36.7); channels u8 (1 or 2) and duration u8 (10 or 20, ms) of the audio in force, 0 and 0 without audio |
| `02` | CONFIG | codec u8; width u16, height u16: a CONFIG of the session, with the codec of START and within its maxima |
| `03` | VIDEO | length u32 of the access unit, which the main process wrote at offset 0 of the input slot; it is at most the size of the slot |
| `04` | OPUS | slot u8 (0 to 7) of the ring of the Opus frames; length u16 (1 to 1275) |
| `05` | AUDIO | channels u8 (1 or 2), duration u8 (10 or 20, ms): the parameters of a new epoch (section 19.5) |

From the decoder to the main process:

| Type | Name | Fields |
| --- | --- | --- |
| `81` | LAYERS | seccomp u8 (always 1); Landlock u8, the ABI version in force, 0 for none; namespaces u8 (0 or 1). Once, after step 4, before any other message |
| `82` | FRAME | buffer u8 (0 or 1): the answer to a VIDEO, with a frame of the CONFIG in force ready in that buffer |
| `83` | NO_FRAME | none: the answer to a VIDEO, without a frame |
| `84` | PCM | slot u8 (0 to 7): the answer to the OPUS of that slot, its samples ready in the PCM slot with the same number |
| `85` | ERROR | code u8: 1 a layer offered that failed, 2 the decoder cannot be opened, 3 an error of decoding, 4 out of memory |

**The rules of the exchange:**

- the main process sends a VIDEO only after the answer (FRAME or NO_FRAME)
  to the previous one: the input slot is then free, because the child
  hands the bytes to the decoder as a packet without a reference-counted
  buffer, which libavcodec copies before it returns. An OPUS goes only into
  a slot whose previous OPUS has its PCM;
- it accepts at most one FRAME or NO_FRAME for each VIDEO sent and not yet
  answered, and at most one PCM for each OPUS; with frame threads a FRAME
  may carry an older frame than the access unit it answers, which is
  allowed: the count is what binds. Any other message is out of format;
- it copies into the texture at most once per refresh of the screen, the
  most recent frame ready, and into the output buffer at most what the
  clock of the audio asks for;
- after a CONFIG the next FRAME carries the sizes of that CONFIG: the main
  process reads the bytes of one NV12 frame of those sizes from the buffer
  (section 36.6);
- a VIDEO without its answer for 3 s means that the child is slow (section
  36.9).

**A child that ends before its LAYERS** (or sends ERROR 1 or 2 before it)
has read no byte of the stream: it is not a fault of the stream, nor a
reason to blame T. The main process does not start another for that
session, closes it with BYE 0, and says that the decoder could not start
on this computer, and why (a kernel older than 5.9, a seccomp filter that
cannot be installed, a layer offered that failed).

### 36.6 The shared zone

One memfd per child, sealed before the start, of a size that START fixes:
four regions, each at an offset that is a multiple of 4096 bytes, in this
order, every region rounded up to a multiple of 4096 bytes:

| Region | Size | Written by | Read by |
| --- | --- | --- | --- |
| input of the video | 8192 x (D - 58) bytes, the L_max of the session (section 24.1) | main | child |
| two output buffers of the video | each W' x H' x 3 / 2 bytes, W' and H' the maxima of START rounded up to even | child | main |
| ring of the Opus frames | 8 slots of 1280 bytes (an Opus frame is at most 1275 bytes, RFC 6716) | main | child |
| ring of the PCM | 8 slots of 3840 bytes (20 ms of stereo at 48 kHz, signed 16 bits, the largest allowed) | child | main |

- **Video:** NV12, rows without padding, from offset 0 of the buffer: the
  `width x height` bytes of Y, then `2 x ceil(width / 2) x ceil(height /
  2)` bytes of interleaved U and V; width and height those of the CONFIG
  in force (even from an honest T, section 26; an odd side rounds the
  chroma up, and still fits in the buffer). For 3840 x 2160 the two
  buffers are about 24 MB, even when the frame is smaller: R declares the
  maxima it really needs.
- **Audio:** a PCM slot holds one audio frame of the epoch in
  force: 48 samples per ms per channel, signed 16 bits in the byte order of
  the machine (it never leaves the machine), channels interleaved. The
  main process copies it into the output buffer without interpreting it; a
  hostile PCM is only noise, as a hostile picture is only pixels.
- A compromised child can write anywhere in the zone, and it can change a
  buffer while the main process copies it: the main process reads no
  structure from the zone, only bytes at offsets and sizes it fixed, so the
  worst is pixels or samples that are wrong, which T could send anyway.

### 36.7 Threads, stacks and RLIMIT_AS

- **Threads:** the main process gives in START the number of the threads
  of the decoder, N = the number of CPUs it may use (`sched_getaffinity`)
  but at most 8, at least 1; the child sets it on libavcodec (frame and
  slice threads) and libavcodec never chooses it.
- **Stacks:** the child sets the stack of every new thread to S = 8 MiB
  with `pthread_setattr_default_np` before the decoder is opened, whatever
  `RLIMIT_STACK` says; each has a guard page.
- **The ceiling:**

  RLIMIT_AS = B + N x (S + G) + M(W', H') + Z + A

  with B the address space of the child after step 2 without the decoder
  (executable, libraries, the stack of the main thread, the heap so far),
  G the guard of a stack (one page), M the memory of the decoder for the
  maxima, Z the size of the zone (section 36.6) and A = 64 MiB, the
  reservation of one `malloc` arena of glibc on 64 bits, counted even
  though `M_ARENA_MAX` 1 leaves only the main arena. M(W', H') =
  (16 + N + 2) x P + K, with P the bytes of one frame of the decoder for
  W' x H' with its padding, 16 the largest picture buffer of H.264 and
  H.265, N frames in flight in the threads, 2 output frames, and K the
  fixed part of the decoder.
- **Measured, not guessed:** B, K and the padding of P are measured by the
  CI on the release build of each architecture, with a margin of 25%, and
  written as constants of the child; until they are, no build of the
  desktop decodes. The CI proves that the ceiling holds the largest CONFIG
  of section 19.4 with N = 8 on a machine with at least 8 CPUs, and that a
  child that passes it fails as a fault, never as an execution outside the
  ceiling.

### 36.8 A new CONFIG, a new codec

The zone is sized for the maxima of the Init of R, which R always declares
(never 0), and for the ring of 20 ms of stereo, the largest allowed; it is
sealed, so it does not grow. **Every CONFIG with the same codec stays in
the same child**, because every frame allowed fits in the zone
and every audio frame in the ring: the main process sends it CONFIG, the
child closes and opens the decoder again without threads beyond the number
fixed, and the keyframe goes to it. So the lowering of the scale, which T
does when the band drops, costs neither a new process nor a gap in the
video. **Only another codec starts a new child**, and ends the old one; the
keyframe that comes with the CONFIG goes to the new child. It is a wanted
restart and does not count among the faults, but it has a ceiling: the 7th
change of codec in 60 s of a session closes with BYE 4 (`CODEC_CHANGES_MAX`,
section 19.4), because an honest T changes codec at most twice in 60 s
(section 26). **The bucket of the CONFIGs** binds every CONFIG, new
child or not (section 19.4): a CONFIG that fits in the zone cannot make the
decoder close and open again without a ceiling.

### 36.9 Faults

The main process tells three cases apart, and accuses no one for a slow
computer:

- **The child dies, or sends a message out of format:** a fault. The main
  process ends it with SIGKILL, starts a new one and asks for a keyframe
  with RECOVER reason 2. At most 3 faults in 60 s per session; beyond, the
  session closes with BYE 4 and the message of section 40.3 ("the decoder
  stopped several times on this stream...").
- **The child is slow:** a frame in decoding for more than 3 s (a VIDEO
  without its answer). The main process ends it and starts a new one as
  above, but counts it apart: at the third in 60 s it closes with BYE 4
  and the neutral message of section 40.3 ("the decoder cannot keep up
  with this stream..."), without a word about malicious streams. A
  decoder that stays under 3 s but cannot keep up is handled with dropped
  frames and with PREFS, not with restarts.
- **Wanted restarts** (a new codec, the end of the session, the main
  process closing): neither faults nor slowness.

### 36.10 What a compromised decoder gets

Provided that the tests of the CI below pass: the video and the audio of
that session, which its sender had already sent; the means to show false
pixels in the window of that session, which T had already; memory within
`RLIMIT_AS`; CPU without a ceiling, because there is none (only the check
of slowness at 3 s per frame; `RLIMIT_NPROC` is no help, it counts every
process of the user). It gets no key, no chain, no network, no file, not
the video of other sessions, and not the Unix sockets with a path of the
session (bus, keystore, portals), because `socket` and `connect` are
excluded. The surface of the kernel reachable through the allowed calls
remains (section 39).

### 36.11 Tests of the CI

- After the opening of the decoder the CI lists the threads of the child
  from `/proc/PID/task` and checks in `status` `Seccomp: 2` and
  `NoNewPrivs: 1` for each.
- A probe that tries `int 0x80` with number 11 (`execve` in the i386
  table), a call with the bit of x32, `personality`, `socket`, `openat`,
  `execve`, `mprotect` with `PROT_EXEC`, an anonymous `mmap` with
  `PROT_EXEC`, `pkey_mprotect`, `sendmsg` with `SCM_RIGHTS`, `kill`
  towards the main process and `tgkill` towards another process MUST die
  by seccomp, from the main thread of the child and from a worker thread of
  the decoder.
- **Landlock alone:** in the production child `openat` is excluded
  by seccomp, so a probe that opens a file dies by seccomp and says nothing
  of Landlock. So the CI also builds a test child with the same start and
  the same domain of Landlock, but with a seccomp filter that allows
  `openat`, `socket`, `connect` and `kill`: there reading
  `/proc/self/environ` and any file, connecting to a local TCP port (ABI 4
  and later) and to an abstract Unix socket, and a signal to the main
  process (ABI 6 and later) MUST fail by Landlock, from both kinds of
  thread. The test child does not exist in the distributed build.
- `clone3` returns ENOSYS, and the creation of threads works under the
  filter.
- In the child, after the restrictions, `dup(0)` fails with EMFILE and the
  two descriptors are 0 and 1; the check of the threads and Landlock
  succeed before the limit, and on a kernel that offers Landlock the
  production child has it active: an `open` of a file fails with EACCES.
- A child started with `READ_IMPLIES_EXEC` in its personality exits before
  it opens the decoder, and the binary has no executable stack
  (`PT_GNU_STACK` without `X`).
- The ceiling of `RLIMIT_AS` holds the largest CONFIG with the number of
  threads fixed, on a machine with many CPUs (section 36.7).
- A CONFIG of any size allowed stays in the same child; another codec
  starts a new child without counting a fault, and the 7th change of codec
  in 60 s closes; a frame that costs more than 3 s leads to the
  message of slowness, not to that of the malicious stream.
- A test child that sends FRAME without stopping, or more than one per
  VIDEO, counts a fault at the first message too many, and meanwhile the
  main process serves the records of the other sessions at their turns.
- **Descriptors:** the test child of Landlock, with its wide
  filter, sends `SCM_RIGHTS` with `sendmsg`: where `SO_PASSRIGHTS` exists it
  gets EPERM, and where it does not the main process sees `MSG_CTRUNC`,
  counts a fault and has no descriptor more in its table; messages without
  descriptors pass.
- The same battery runs on a kernel without Landlock, on one with an ABI of
  Landlock below 4 and below 6, on one without user namespaces, and on
  Ubuntu with the restriction of AppArmor.
- The fuzzing of the decoder runs inside the real child, with the
  restrictions active.
- **The start without the app:** the binary started in each
  child mode from a shell with the right arguments but no socket, with a
  socket whose peer is not its parent, with a socket of another type, with
  a zone not sealed or sealed otherwise, with a variable in its
  environment, or without START within 1 s, exits at once, decodes nothing
  and writes nothing; started by the app, it starts.
- **The local protocol:** a test child that sends each kind
  of message out of format (31 and 33 bytes, a reserved byte, a wrong
  number, an unknown type, a buffer 2, a FRAME before LAYERS) counts a
  fault each time, and a child that exits before LAYERS closes the session
  with BYE 0 and the message of the start, never with that of the
  malicious stream.

## 37. The isolated encoder

### 37.1 Rule

No third-party encoder runs in the process that holds keys, chains and
sockets. The video encoder and the Opus encoder of T are third-party C code
(with a hardware encoder also the user-space driver of the GPU), and they
read the screen and the audio of T, which can show content chosen by others
(a web page, a document, a video): a bug that such content, or a value,
reaches MUST find itself in a process without keys, without network and
without files. The encoder also receives only values chosen by T (section
26).

**Android.** MediaCodec, in the media process of the system, as the
decoder.

**Desktop: one encoder process per stream**, started and restricted as the
decoder (section 36.2, steps 1 to 5): the same native binary of the app in
encoder mode (`--wfss-encoder`), which cannot be started without the app
and makes the checks of the start of section 36.1 (its zone of output on
descriptor 1), one thread before the restrictions, `close_range`,
`PR_SET_PDEATHSIG`, `RLIMIT_AS` at a ceiling computed as in section 36.7
with the constants of the encoder measured by the CI, Landlock without
rules, seccomp with the same exclusions and the same check of the
architecture, and towards the main process only `read` and `write` on the
descriptors it received, with `SO_PASSRIGHTS` at 0 on the end of the main
process. The differences follow.

### 37.2 What the child receives

The capture stays in the main process (portal and PipeWire). The main
process passes to the child, with the file actions of `posix_spawn`, only
memory that carries no structure read by others:

- **audio:** a ring of fixed slots that the main process creates with
  `memfd_create`, into which it copies the PCM of each period from the
  buffer of PipeWire. The main process maps it, then seals it with
  `F_SEAL_SHRINK`, `F_SEAL_GROW`, `F_SEAL_FUTURE_WRITE` where the kernel
  offers it (Linux 5.1 and later) and last `F_SEAL_SEAL`, because after
  `F_SEAL_SEAL` no seal can be added, and passes it to the
  child opened again read-only from `/proc/self/fd`;
- **video:** the descriptors of the capture buffers that PipeWire
  negotiated for that stream only if they hold only the pixels of that
  buffer, that is a dma-buf, or a memfd of the producer with only the plane
  of that buffer, opened again read-only; **never the block that PipeWire
  allocates between two processes** (`PW_BUFFERS_FLAG_SHARED`), which also
  holds the metadata and the chunks of all the buffers, read by libpipewire
  in the main process, by the daemon and by the producer. If the producer
  gives no buffers of its own, the main process copies each frame into a
  zone of its own, sealed and read-only as the ring;
- with a hardware encoder also the render node of the GPU, opened by the
  main process; the child opens nothing, and `RLIMIT_NOFILE` is one more
  than the highest number of those descriptors.

Then the main process tells it only which buffer is ready. A change of the
buffers (new geometry, new format) starts a new child, together with the
new CONFIG and the keyframe that such a change already asks for.

**Seccomp:** with a hardware encoder, or with dma-buf buffers, also
`ioctl`, only on those descriptors; `mmap` only anonymous or on the
descriptors received, as in the decoder.

### 37.3 The local protocol of the encoder

The messages are those of section 36.5: 32 bytes, the same header, the same
checks. The zone of the output is a memfd of the main process, sealed as in
section 36.2: two slots of the video, each of the L_max of the widest path
(section 24.1), and a ring of 8 slots of 1280 bytes for the Opus frames.
The inputs are the descriptors of section 37.2, numbered from 2 in the
order START lists them.

From the main process to the encoder:

| Type | Name | Fields |
| --- | --- | --- |
| `11` | START | codec u8; width u16, height u16; fps u16; bitrate u32 (bit/s); the number of input buffers u8; channels u8 and duration u8 of the audio, 0 and 0 without |
| `12` | FRAME | buffer u8, the input buffer ready; capture u64, the instant of capture (us) |
| `13` | PCM | slot u8 (0 to 7) of the ring of the audio |
| `14` | KEYFRAME | none: the next frame is a keyframe |
| `15` | RATE | fps u16 and bitrate u32, from the lists of T |

From the encoder to the main process:

| Type | Name | Fields |
| --- | --- | --- |
| `81` | LAYERS | as in section 36.5 |
| `91` | UNIT | slot u8 (0 or 1); length u32; keyframe u8 (0 or 1): the access unit of the last FRAME |
| `92` | NO_UNIT | none: the answer to a FRAME without an access unit |
| `93` | OPUS | slot u8; length u16 (1 to 1275): the Opus frame of the PCM of that slot |
| `85` | ERROR | as in section 36.5 |

**The main process treats everything as hostile input:** lengths within
the slot and within L_max, at most one access unit (UNIT or NO_UNIT) for
each FRAME given to the child and one Opus frame for each period of audio,
and the checks of section 24.5 on every access unit, so that a compromised
encoder sends to the viewers nothing that a hostile T could not send: a legal stream within the profiles allowed may still exploit a bug
of their decoders, and those checks cannot exclude it (section 24.5); for
the decoders of the viewers, whoever compromises the encoder of an honest
T is a hostile T, and the isolated decoder contains it.

**Faults:** as for the decoder: a child that dies or sends a message out of
format is ended and started again, with a keyframe for all; beyond 3 faults
in 60 s the sharing stops and the app says so. **Cost:** for each frame two
messages on the socket and the copy of the access unit, not of the frame:
less than a millisecond of latency.

### 37.4 The hardware encoder

The user-space driver of the GPU is loaded with `dlopen`, and at its
initialisation it may read configuration files, write a cache and create
threads. In the child the library of the driver is loaded by its exact path
before the check of the threads and before the restrictions, with one
thread, and its initialisation comes afterwards, inside the restrictions: a
driver that still opens files there, or that created threads before, is
not used. **Descriptors of the driver:** right after the loading,
still before the restrictions, the child checks that its descriptors are
only those it received, as it checks the threads; one more descriptor,
opened by the constructors of the driver, makes the child exit, and T moves
to the software encoder without counting a fault. Landlock checks the
rights at the opening, so a file opened before the restrictions would stay
writable inside them.

A hardware encoder is offered only for the drivers on which the CI proves
this start; otherwise the encoder is software, and a child with the
hardware encoder that dies before its first frame (for example by seccomp,
if the driver opens a file) makes T move to the software encoder for that
stream, without counting a fault: before its first frame the child has
read nothing of the screen. **What remains:** with a hardware encoder the
child reaches the driver of the GPU in the kernel through the render node,
with all its `ioctl`; a dma-buf passes with the rights its producer gives
it, and a compromised child that writes in it changes only pixels of that
buffer; the settings say which encoder is in use and allow choosing the
software encoder only. The software encoder is OpenH264, built from its
sources, for H.264 only.

### 37.5 Tests of the CI

Those of the decoder (section 36.11) on the child of the encoder, and:

- an `open` that dies by seccomp with a hardware encoder active;
- a test child that sends access units beyond the slot, or more than one
  per FRAME, counts a fault;
- a test child that writes into the ring of the audio and into the
  buffers it received without changing anything that the main process or
  PipeWire reads; a test driver that opens a file in its constructor and is
  not used; a `mmap` for writing on a descriptor not received, which dies
  by seccomp.

## 38. Supported desktops and synchronised folders

Part 7 starts here: what the application promises on each desktop, what
this specification does not promise, the texts that ask for consent, and
the test vectors.

### 38.1 What "supported" means

Only Wayland on the desktop: capture and commands only through the portals
ScreenCast and RemoteDesktop; on X11 the app refuses to start. A
**supported desktop** is a desktop (a compositor with the backend of its
portal, in the versions proved) on which four things have been proved in
the laboratory:

1. the indicator of the system for the capture and for the remote input;
2. the signal of the screen lock (`LockedHint` of logind, or the
   ScreenSaver interface of the desktop), with the lock program in use:
   that it exists and that it updates;
3. the geometry of the monitors (section 31.3: the streams of the video
   and those of the RemoteDesktop session, one per monitor, with the same
   logical position and size);
4. the presence of RemoteDesktop in the backend of the portal.

Where one of the four is missing, the function that depends on it is not
offered, and the app says why: without 2, 3 or 4 no control is offered
(conditions 3 and 4 of section 31.1, and section 34), and without 4 the
Resp never grants bit 2 ("this desktop does not offer remote control",
section 40.3); without 1 the app and its documentation do not count on the
indicator of the system (section 32.2), and the app indicator stays the
only one promised. The laboratory also proves, on each supported desktop,
that with a window of pairing or a question of approval of WFAS v3 open no
viewer receives a new frame (section 24.4).

On these desktops the window of the system appears at every grant (section
32.4), so control without confirmation (section 28.1) still needs a person
on T for that window: it removes only the question and its code, and an
application may leave the switch out of its settings, saying why.

### 38.2 The table

No desktop has been proved yet: the laboratory tests are a condition of
release, and **until a row says "proved", that desktop is not supported**.
The rows below are the candidates, with what is known before the
laboratory; the application identifies a desktop by its compositor
(`XDG_CURRENT_DESKTOP`) and by the backend of the portal that answers, and a
version outside the range proved for its row is not supported.

| Desktop | Backend of the portal | Lock program | 1 indicator | 2 lock signal | 3 geometry | 4 RemoteDesktop | State |
| --- | --- | --- | --- | --- | --- | --- | --- |
| GNOME (Mutter) | `xdg-desktop-portal-gnome` | GNOME Shell | to prove | to prove | to prove | to prove | not supported yet |
| KDE Plasma (KWin) | `xdg-desktop-portal-kde` | KScreenLocker | to prove | to prove | to prove | to prove | not supported yet |
| wlroots compositors (for example Sway) | `xdg-desktop-portal-wlr` | the one in use | to prove | to prove | to prove | absent (the backend implements Screenshot and ScreenCast only) | screen sharing only; never control |

A row changes only with the record of its laboratory test (the versions,
the test, the result). Screen sharing does not depend on the four things above: it works
on every Wayland desktop whose portal offers ScreenCast, with the app
indicator only.

### 38.3 Synchronised folders

Section 6.1 refuses an archive on NFS, SMB/CIFS or FUSE (which covers the
clients that mount a remote drive through FUSE). On the desktop the app
also tells the person, without refusing, when the real path of the
directory of the archive (after `realpath`) is inside one of these folders
of the home directory, the default folders of known synchronisation
clients:

| Folder | Client |
| --- | --- |
| `~/Dropbox` | Dropbox |
| `~/Nextcloud` | Nextcloud |
| `~/ownCloud` | ownCloud |
| `~/Sync` | Syncthing (its default folder) |
| `~/OneDrive` | the `onedrive` client |

The app reads no file of other programs to learn their folders: the check
looks at names only. The default directory of the archive
(`$XDG_DATA_HOME`) is in none of them. The list is data of the app; adding
a folder is no change of the protocol.

## 39. What this specification does not promise

These leaks and risks remain; they are accepted and declared, in this
document and in the settings of the app where they concern the person. No
text of the app or of the documentation may promise
the contrary. So every row must be exact: neither narrower nor wider than
what the rest of the specification holds.

**Statement on the traffic of the video:** an observer on the path of
the network can infer the cadence of typing and the activity of the screen
from the times and the sizes of the encrypted video. Encryption does not
close this leak, and no one solves it well.

| Leak or risk | Who exploits it, and what they get | Why it remains | What limits it |
| --- | --- | --- | --- |
| Times and sizes of the video | an observer on the path: how much the screen changes at each frame, from the number of datagrams, and so when a change larger than one datagram happens. The frames go at the same instants even with the screen still, and a change that fits in one datagram, as the echo of a key usually does, cannot be told from a still frame: the cadence of typing shows only when the echo exceeds one datagram | datagrams of fixed size per direction hide the content, not the number of datagrams of each frame | control records of fixed rate and size hide when one commands; the fixed instants hide the small changes and their instant, not those larger than one datagram; classes of size would hide the amount too, at up to twice the band, and are rejected |
| Rate of the records | an observer on the path: that control is possible in this session (records of R every 10 ms instead of every 100 ms), that is that the control permission of the pair is not 0 | the rate is fixed at the start of the session, so as not to reveal when one commands | it reveals neither whether nor when one commands |
| Video not wanted | an observer on the path: when a viewer does not want the video (VIDEO_WANTED 0, view closed or reduced: T stops sending it the video and, in the sessions with bit 2, the frame every 100 ms), and so that at that moment it does not command | not sending the video to whoever does not watch it is the purpose of VIDEO_WANTED, and saves band and airtime | it says neither what is watched nor whether one commands while the video is there; the rate of the records does not change (row "Rate of the records") |
| Visible Refuse | a passive observer: that a pair has its chain out of step (32 bytes instead of 1236) | the Refuse serves rule 4 of the chain | it reveals the mismatch, neither the psks nor the pair; only whoever has a valid tag over the whole Init, that is the secrets of the pair, provokes it |
| Visible outcome | an observer on the path: after a Resp, whether records follow (outcome 0 or 4), a close by T (outcomes 1, 2, 3 and 5) or by R, or a single record and then the close (outcome 6, or BYE 6); and from the time between the Init and the Resp, whether T wrote the chain with an fsync (outcomes 0 to 4 and a first outcome 5) or not (outcome 6, and outcome 5 on a chain already blocked), and whether a read-only handshake waited for a handshake in progress. It follows that two handshakes of the same pair were at the same time, and so that the two connections are of the same pair, and that a pair is already in alarm | writing the chain before the Resp is rule 3; a fixed time up to the Resp would cost every session the worst case of an fsync | only whoever has the secrets of the pair provokes it: an outcome 5 or 6 comes only after the tag of the Init, and an honest R receives an outcome 6 only after an attempt of its own that T finished late; it says neither the pair nor the psks |
| Presence | whoever probes the port: that something is on TCP 14114. Whoever recorded a Hello more than 64 Hellos before its chain: that T is there, with one challenge of the lane at most every 2 s per chain and per source (on IPv6 a source is an address, and a device has as many as it wants: only the ceiling of the slow search limits it, about 580 challenges a second), even on another network and months later, as long as the entry key of T does not change. Whoever is in the middle and holds back a Hello before it reaches T: can use it once (one challenge and one place for 2 s). Whoever takes the old address of T: only when the verified probes stay silent for 300 ms, that is under a flood, at most 8 Hellos of R in a row, which count as Hellos held in flight and then as recorded Hellos, and, if it bridges to T, the place on the path of a single session, because R sees from the Resp that T received the connection on another address and does not remember it; by the same rule, with a real destination NAT between R and T, R does not remember the address of T and, under a flood of the probes, does not reach it by the direct way. Whoever keeps the openings full from several addresses: when another connection receives a Challenge or ends its handshake, not whose. Everyone: the name of the device, from the operating system | the lane of the old counters lets the true R reach the alarm after a copy of its keys, and an old Hello and the true R left behind are the same until the Init arrives; the name is spread by the system | a Hello among the last 64 of its chain gets nothing, except the twin in the 2 s after the Hello accepted; the challenge of the lane gives neither the chain nor a fixed place; the closes of steps 1 to 4 all come 100 ms after the message, and every Challenge 10 ms after the Hello; an epoch of time in the MAC of the Hello would close this too, but would bind the discovery of a copy to the clocks, which whoever is in the middle can move; the app tells about the name of the system |
| Blocking the traffic | whoever is in the middle: prevents every session, by dropping or closing | no protocol prevents it | it provokes neither the alarm nor a new pairing: losses, crashes and dropped Resps do not trigger it, nor do copies of Hellos, closes at the challenge and Inits held back by whoever lacks the keys, nor connections reset after every Init with a slow archive on T |
| Limits of the alarm | whoever copied the keys of one side (R or T): uses them in sessions that the other side never confirms (no first record of the copy reached the other) without leaving a trace, unless it keeps the chain busy while the true R tries to enter (two outcomes 6 without a session between, and the alarm). An outcome 6 after an attempt whose outcome R did not see does not count, so whoever, besides the copy, evicts with a flood every second attempt of the true R right after its Init keeps the copy hidden while it floods. With a slow archive on T the read-only handshakes of the true R alone do not count on T, and a copy that keeps the chain busy makes only R raise the alarm, which tells T with BYE 6; slow means a write of the chain over 0.15 s or a handshake over 0.8 s on T, and the writes of others and the stores of WFAS v3 that the handshake waits for do not make it slow, but whoever has the keys can really slow a weak disk by keeping the writer busy. Whoever, besides the copy, makes read-only handshakes from several addresses so as to close the wait for that BYE 6, at most three per chain, makes T raise the alarm with the fourth. Whoever rolls back an archive by a single session, the last, that the other side had not confirmed: no alarm, if nothing is lost afterwards and neither side stops; beyond sessions never confirmed, otherwise, the alarm of the rollback may come | that rollback cannot be told from a crash before the write, which the chain heals; zero is always accepted, for new pairs | after a complete session with the keys elsewhere, the first handshake of the other device fails with the alarm before it writes the chain, whatever sessions were interrupted in between; a chain kept busy brings the true R to steps 5 to 7 read-only, and the alarm reaches both sides |
| Archive and keystore | whoever acts as the user of T, that is a local process of the same user, or R during a grant: asks the keystore of the session for the key of the archive and reads the keys and chains of every pair, those of WFAS v3 included | on the desktop the keystore of the session does not tell the processes of the user apart | no defence against whoever acts as the user; the alarm of the chain detects the use of copied keys (row above), not the copying |
| Stolen pair keys | whoever copied the record of one side: passes the entry of WFSS for that pair (mac1 and tag), answers its probes and can provoke Refuses and alarms, until the pair is replaced; completes sessions only with the psk of the moment; with the record of R of a pair without confirmation on T (section 28.1), controls T without anybody's yes in those sessions; if the session of the true R ends while its screen question is shown, it can take the yes of the person with the next session, if it finishes the handshake before R, but only with the flows that the question showed | K_fix does not change for the whole life of the pair, in WFSS as in WFAS v3 (16.3) | the chain: the psks move on with ML-KEM, and the copy is discovered at the first handshake between the true devices after a confirmed session of the copy; replacement with `replaces` (WFAS v3 13.5) |
| Stolen keys and a quantum computer (KCI) | whoever copied the record of A and can break X25519: completes a WFSS session presenting itself to A as B | the KK pattern allows it to whoever has the key of one side, and the psk is symmetric (WFAS v3 16.5) | it already needs the theft of the keys of A, which alone lets it present itself to B as A; the chain discovers it as every copy |
| Label and a quantum computer | whoever photographed the label of a device without a screen, can break X25519 and is on the network during two windows: gets in the middle of a later pairing | the label and its pairing key are permanent (WFAS v3 16.6) | for WFSS T always has a screen, so it pairs with the one-time code or the PIN; the case concerns the audio devices without a screen |
| "Always" (screen only) | whoever holds a compromised R: watches without questions | it is the function itself: a delegation of trust to the peer device | default "ask", 0 for the pairs born before WFSS, an explicit gesture on an honest R; the indicator of the app for every session, that of the system only on the supported desktops (section 38). For control, what comes nearest is control without confirmation (section 28.1), with its own row. Removing the viewer starts the pause of 60 s even with "always", and at the second in 10 minutes the app proposes to lower the permission |
| Grant of control | a hostile R: everything the user of T can do, for the duration of the grant; and what it does can remain after the end: keys and chains of every pair (row "Archive and keystore"), files, settings, programs started at login; and, when the person on T also watches the screen of R, a compromised R can show the code of the request in its video, or say it in its audio, before it sends the request: while the question is open T covers that view and mutes its audio, but a code shown before stays readable | it is what remote control is | the human model (section 28): a question and a window of the system at every grant, both with 30 s to answer, the question with the code that R shows and at most 3 in 10 minutes per pair, at most the limit of the pair (30 minutes unless the person on T chose another or none); without confirmation, the row below; the lock and "Stop and revoke" stop the control in progress, they do not undo its effects; the filters are only defence in depth; the detectors make only the simple cases noisy |
| Switches | a hostile R during the grant: changes the lock shortcut, the action of the power key or the automatic lock, or stops the program that locks | they are settings of the user, and R acts as the user | in the instant R can neither cover them nor intercept them; the detector of the lock settings ends the grant if they change, where the desktop lets them be read |
| Expiry of 10 minutes | an R that sends a command at intervals shorter than 10 minutes: keeps control up to the limit of its pair (30 minutes by default; none at all if the person on T chose so) | the expiry is hygiene against whoever forgets | the limit of the pair; the person on T, if present; the lock stops the control in progress |
| Control without confirmation | whoever holds R, or a copy of the keys of its pair (row "Stolen pair keys"), for a pair at 2 on a T with the switch on: everything the user of T can do, as in the row "Grant of control", without anybody on T saying yes and, with bit 0 of byte 791, even while somebody uses T; with a copy of the keys, until the chain discovers it (section 11.6), and then T lowers the pair to 1; for as long as the limit of the pair, again and again; R and its keys become as sensitive as T itself | it is the function itself: the person on T delegates to that device the consent of every grant | off by default and in two places (the switch of the device and the pair), raised only by a gesture on T with the texts of section 40.3, never during a grant and never by a peer; by default only while T is not in use; the conditions of section 31.1 but 8, the window of the system where the desktop has one, the pause after a no, the limit of the pair, the lock, "Stop and revoke" and the indicator of the app hold as for every grant; a lowering, or the switch off, ends at once what had no confirmation; the alarm of the chain lowers the pair to 1 |
| Latency during control | no one exploits it: it is a limit for an honest R. Beyond 150 ms of round trip of the control channel control is not granted, and with an echo older than 500 ms (a round trip beyond about 390 ms) it is suspended | the commands of an honest R must not reach a screen that R no longer sees | the echo measures the true latency of the control, constant or variable, with any clock; for the video, which goes another way, R pauses the commands when it falls behind; a change of geometry always goes through 6 and a new epoch |
| Entry under a flood | whoever sends Hellos from more TCP sources than the TCP part of the ceiling of the mac1 serves in one second: half the ceiling for an R with the current entry key, half the ceiling divided by 1 + k for one with an old or guest key (k old or guest keys in use), the whole ceiling when no datagram of WFAS v3 asks for the UDP part. On an IPv4 LAN the TCP sources are at most the addresses that answer on the link, 253 in a /24 and 8,190 in a /19, so it can be done only on an IPv4 LAN larger than a /19 or on IPv6 (counting the addresses of every prefix that T has on the link; a peer in 169.254/16 enters only towards a local 169.254 address), where a device has as many addresses as it wants. Whoever sends datagrams of WFAS v3 with mac1, which cost nothing because on UDP the source address is forged: from any number of false addresses takes at most the UDP part, half the ceiling, and takes nothing from the Hellos, but takes from WFAS v3 the answers to the probes of an honest peer, which then tries the last address of T, and the new pairings, whose PairBeacon is in the same part. Whoever has the entry key or recorded Hellos: consumes the ceiling of the slow search, which an R needs only after more than 256 lost attempts or in the lane; the connection of an R in the lane can be evicted up to the tag of the Init, so a flood can close it before. After a copy has pushed the maximum forward the true R goes through the slow search, and whoever floods it from many addresses, even with recorded Hellos only, keeps it away from the alarm while it floods. Paired devices that renew new Hellos without ever an Init (8, or 4 in the same /64) keep the openings full at most 500 ms at a time, then for 2 s their Hellos can be evicted (pause of the opening), and an honest R enters at least 4 times out of 5. An R with a round trip beyond about 490 ms can be evicted before its Init. Under a load that makes the outcome of the checks arrive more than 10 ms after the Hello, the Challenge leaves late, and the time says something again. On a device with one core the scheduler can make the thread of the entry wait a little while a check runs. On UDP the source address is forged, so whoever is in the LAN can consume the UDP part of the mac1, even that of an address of others, with datagrams of WFAS v3, as already the part of the tags in WFAS v3 (7.2), without being in the middle: whoever can do that can also get in the middle and block (row "Blocking the traffic"), and the Hellos of WFSS, on TCP, are in the other part and do not suffer it | every Hello costs at least one HMAC to learn whether it comes from a paired device; an old Hello and a repeated one are the same until the Init | an honest R with the current entry key costs two HMACs from any address; whoever floods holds no place that an R with a new Hello cannot take; the descriptors of the places of the entry really exist, and with the places full the arrival of a connection frees the place that arrived first; the instants come from the kernel and the checks run outside the thread of the entry, so no visible moment tells which check failed or how long it took, not even through another connection; the UDP sources, which cost nothing, are in a part of their own of the ceiling of the mac1, and a flood from false addresses does not dilute the Hellos |
| Theft of the Hello in a race | whoever hears the Hello of R in the air and makes it reach T before the original, from two different sources and together with a flood: the twin of R is then the second, evictable, and the flood can close it before the Init; R tries again | the Hello is not bound to the connection, so as not to shut out an R behind a NAT inside the LAN | the original of R beaten in the race is a twin: it receives its challenge, and the chain goes to the first valid Init, that is to R |
| Control question and stall | no one exploits it: it is a cost for an honest R. If the session ends by silence or by a lost connection while the control question is shown, it counts as a no: 60 s of pause before asking for control again, and the new session starts without | the grant is bound to the session: a control question that survived would give control to a session for which the person did not say yes | the screen question, instead, stays its 30 s and passes to the new session of the same chain |
| Writes of the archive caused by a peer | a paired device: at most one write of the chain per handshake (one every 2 s per chain), one of the counter of the Hellos alone every 2 s for the whole archive, one of the confirmation per session (rule 6) and one of ENTRY_KEY per session; besides, with the same pair, the writes that WFAS v3 asks for (the values seen alone at most once a minute, 7.3, and at most one new entry key per session, 9.4); the disk can write continuously while the peers ask | the chain, the confirmation and the entry key are written before answering or announcing, because a lost write would shut out or give a false alarm | a peer that abuses is removed; one writer writes them, one after the other, with the last image: the writes asked by the peers delay those of others by at most one write, and every change is on the disk within two writes, whatever they ask |
| Slow or failing disk | no one exploits it: it is a limit. With writes of the chain over 30 s, on T or on R, no session opens; with a disk that fails the handshakes stop; with a write of the chain over 0.15 s, or a handshake of T over 0.8 s, the read-only handshakes of the true R alone do not count in the alarm of T (row "Limits of the alarm"), and on a weak disk whoever has the keys can lengthen every write by keeping the writer busy; a session dead right after the Resp keeps its place up to 30 s; with a connection dead without RST R waits 30 s instead of 5 before the next attempt; with slow writes the handshakes that wait for their write, up to two writes, stay in the openings and cannot be evicted, so 16 handshakes of true pairs fill them for that time; while a write asked by WFAS v3 waits, the audio of WFAS v3 waits with it, up to two writes, and after a failed write until its stores are on the disk; the steps 6 of the handshakes of WFSS do not wait; after a restart with the disk that failed, the Hellos burned after the last successful write come back new, once, instead of only those of the last 2 s | the chain is written before answering (rule 3), and a write that the disk does not confirm is not taken as done: after an error Linux may mark clean data that is not on the disk | R waits for the Resp, and T for the first record of R, up to 30 s; one writer and one process; a failed write is not repeated with a second `fsync`, and what restricts holds anyway, alarm included; the app on T says that the archive is slow, and every app that the disk does not write |
| DSCP marks | an observer on the path: which packets are audio or control (EF) and which video (AF41) | the WMM queues of Wi-Fi give lower latency only to marked traffic | the same was already visible from ports and sizes; the option is turned off in the settings |
| Software decoding only on the desktop | no one exploits it: it is a cost for R. On weak machines a high stream (for example H.265 4K at 60 fps) cannot keep up | the child without files does not open `/dev/dri`, and a driver of the GPU in the child would be a much wider surface of the kernel | the app proposes a lower resolution or frame rate (PREFS and the maxima of the Init); Android uses MediaCodec, with the hardware |
| Guests | whoever sees the secret of an open guest window (a projection, a camera, another app that shares the screen): pairs as a guest, and watches if the person on T says yes to a label that the guest chose | the secret proves that whoever uses it knows it, not who they are | a one-shot window of WFAS v3 (one pairing, 120 s), the question of approval for every guest with the name "declared, not verified" and the source address (WFAS v3 13.4) and the 30 s of the questions of WFSS, one WFSS session per guest; whoever pairs first with a stolen code shows, because the owner finds the window already used (WFAS v3 13.2); the guest receives at most the flows that its question named, and never control |
| Leaving the group | whoever leaves the multicast group by its choice and keeps listening: at most 2 s more of media | the old key stays valid 2 s so as not to leave gaps to the others | after a revocation it stops at once; whoever enters decrypts nothing encrypted before its entry; one enters only with the media admitted and with all the flows that the group carries, so the key of the group never opens a flow not granted; when the new epoch cannot be made the group ends, it does not keep the old key |
| Other viewers | an admitted viewer, even a guest: when another viewer is admitted (a keyframe and a CONFIG for all, perhaps the move to H.264, new AUDIO_PARAMS), and in the multicast group every entry, exit or revocation (a GROUP with a new epoch for each), the smallest D of the members (Dg) and the values that the others lower; whoever stays long can so estimate how many enter and leave | one encoder for all and a new key of the group at every entry and every exit are what makes the group secure | it says neither who the others are nor what they ask; the place of one's own tag, drawn at random among the free ones, does not say how many members there are; until the yes a viewer waiting learns nothing of the others |
| Compromised decoder, desktop | a hostile T that finds a bug in the decoder, or whoever compromises the encoder of an honest T with content shown on its screen: execution in the decoder process, in any of its threads | the bugs of a decoder within the profiles allowed cannot be excluded by checks | a separate process without keys, network and files, with the restrictions installed before any thread and proved by the CI on every thread (section 36); the surface of the kernel reachable through the calls that seccomp allows remains; where Landlock or the namespaces are missing only seccomp remains, and the settings say which layers are active; the work that the child asks of the main process is bounded: one answer per access unit and one copy per refresh of the screen; the child passes no descriptor to the main process: no `sendmsg` in its filter, and in the main process `SO_PASSRIGHTS` at 0 and `recvmsg` without a control buffer |
| Compromised decoder, Android | as above, in the media process of the system | it is the process of the platform | the isolation of Android; the patches of the system |
| Compromised encoder, desktop | whoever shows on the screen of T, or plays on T, content that exploits a bug of the encoder or of the driver of the GPU: execution in the encoder process, and from there, with a legal stream of its choice, the decoder of every viewer, as a hostile T | encoders read content that can come from anyone | a separate process as the decoder, without keys, network and files; values of the encoder only from the lists of T; its access units checked as those that R receives; with a hardware encoder the driver of the GPU in the kernel remains, reachable through the render node, and the settings allow the software encoder only; the child receives only memory of the main process or with pixels only, never the block of PipeWire with metadata and chunks, a driver that opens descriptors of its own is not used, and `mmap` only anonymous or on the descriptors received; a dma-buf passes with the rights its producer gives it, and written by the child it changes only pixels of that buffer; what the encoder sends is contained by the isolated decoder of the viewers (section 37) |
| Memory of the main process | code compromised in the main process: reads the keys | `mlock`, `PR_SET_DUMPABLE`, `MADV_DONTDUMP` protect only from capture from outside | no third-party C in the process but the primitives that WFAS v3 includes (section 0.2); memory-safe code outside the boundary with WFAS v3; the keys, and the activity of the control, erased as soon as they are not needed |
| Hibernation | whoever reads the disk: the RAM copied, keys included | the system writes it, not the app | only the encryption of the disk; the app says so |
| False screens of R | a hostile T during a grant: draws in the video the lock screen of R, or a window of the system of R, and the person on R who does not watch the band types there the password of R, which goes to T | the video is pixels of T, and in state 1 the keys in the view go to T: it is what control is | in state 1 R always keeps visible its band "you are controlling the screen of <name>", even in full screen; the true lock of R covers the band and takes the focus, with RELEASE_ALL; the shortcuts of the system of R never go to T; R never asks anything inside the video, and the documentation says so |
| Questions on the shared screen | whoever watches the screen of T: sees the consent questions of others while they appear, that is the name given to the pair and its code and, for a guest, the declared name and the source address, and a person who types the code of a request of control | the question appears on the screen that T shares, and on Wayland an app cannot remove a window of its own from the capture | it says neither the keys nor the secrets; the code of a request is valid only in the session that asked for it, and whoever sees it cannot use it; the windows of pairing and the questions of approval of WFAS v3 do not pass in the video: with one of them open no viewer receives new frames |

## 40. Consent questions and texts

### 40.1 The rules of every question

They hold for the screen, for control and for guests; sections 19.6, 30.8,
31.2 and 31.4 add the rules of each kind:

- the buttons work only after 1 s, the focus is on No, Enter does not
  answer by itself; no answer in 30 s counts as a no;
- after a no, or after the expiry, the same request from that pair has an
  automatic no for 60 s; after 3 noes in 10 minutes, counted per pair,
  apart for the screen and for control, whatever the number of sessions, for the 10 minutes after the third; at the sixth no of control
  of the same pair in one hour the app proposes to lower its control
  permission to 0, as at the second BYE 7;
- a button "accept the requests of <name> again", where the app says that
  the requests of <name> are paused and until when, removes every
  automatic no of that pair and resets the count of the 10 minutes, not
  that of the hour; it does not open while a grant of control is active
  (section 32.3);
- a question withdrawn counts as a no: for the screen a BYE
  0 of R, or an end wanted by the person on T; for control a
  CONTROL_RELEASE or the end of the session, whatever its cause. In the
  queue there is at most one question per pair;
- T shows the name that the person on T gave the pair, never the name the
  other side declares at that moment, and the code of the pair (section
  6.5); for a guest the declared name, marked "declared, not verified",
  and the source address.

### 40.2 The language of the texts

The texts of section 40.3 are the wording that the application shows. Every
other language translates them with the same content: nothing added,
nothing left out, no softer verb; a translation that cannot keep a sentence
whole keeps its meaning in more sentences, never in fewer. `<name>` is the
name given to the pair on the side that shows the text, `<digits>` the
three digits of the code of the request (section 31.2), `<address>` the
source address of a guest, `<declared name>` the name a guest declared,
`<limit>` the limit of the pair in words ("30 minutes", "one hour", "four
hours", "eight hours"; section 32.1).

### 40.3 The texts

| Where, when | Text |
| --- | --- |
| T, the screen that sets the screen permission to "always" | "<name> will be able to watch without asking you, as long as that device is in the right hands. You will always see the indicator of the app." |
| T, the screen question of a pair | "<name> (code of the pair <pair code>) wants to watch this screen" and, with the audio, "...and hear the audio of this computer"; buttons No and Yes |
| T, the question of approval of a guest (the question of WFAS v3 13.4) | "<declared name>, declared, not verified, from <address> will be able to watch this screen for one session"; with the audio "<declared name>, declared, not verified, from <address> will be able to watch this screen and hear the audio of this computer for one session" |
| T, the control question (condition 8 of section 31.1) | "For the duration of the control, <name> can do everything you can do on this computer, and what it does can remain even after you have stopped it (files, keys, settings). To stop it, lock the screen or press Stop and revoke."; with the field of the code and "type the code only if you asked for this control yourself, or someone you know did" |
| T, the screen that turns on the switch of control without confirmation (section 28.1) | "The paired devices you choose will be able to control this computer without asking you: nobody needs to be here. Whoever has one of those devices, or a copy of its keys, can do everything you can do on this computer, also while you are away, and what it does can remain even after you have stopped it (files, keys, settings). You will always see the indicator of the app; Stop and revoke stops it." |
| T, the screen that sets the control permission of a pair to without confirmation | "<name> will be able to control this computer without asking you, for at most <limit> each time, as long as that device and its keys are in the right hands. Whoever uses it can do everything you can do on this computer, and what it does can remain even after you have stopped it (files, keys, settings). You will always see the indicator of the app; Stop and revoke stops it and sets the permission to never."; without a limit "...without asking you, with no limit of time, as long as..."; and, when bit 0 of byte 791 is set, "...even while someone is using this computer." |
| T, the screen that sets the limit of a grant above 30 minutes, or none | "Once you or the device you allow have said yes, <name> will be able to control this computer for <limit> before it has to ask again." (without a limit: "...with no limit of time; it stops when the device leaves, after 10 minutes without commands, at the lock of the screen or with Stop and revoke.") |
| T, the indicator during a grant without confirmation | "<name> controls this computer without confirmation" |
| T, the permission lowered by an alarm (section 28.1) | "the keys of <name> may have been copied: its control without confirmation is off" |
| T, the control question while T watches the screen of R | "you are watching the screen of <name>: the code appears there too; type it only if you asked for control yourself, or someone you know did" |
| T, over the view of the screen of R while the control question is open | "hidden while you answer the request of <name>" |
| R, in its frame, while its request of control waits | "code for the control: <digits>" |
| R, the frame around the video | "screen of <name>", and the state: "only watching" or "you are controlling" |
| R, the band always visible in state 1 | "you are controlling the screen of <name>" |
| R, in the frame, when the video is behind | "video late: commands paused" |
| Documentation of R | "WFSS never asks you for a password inside the remote screen"; "if you see the band, you are typing on the computer of <name>" |
| T, where the requests of a pair are paused | "accept the requests of <name> again" |
| T, the indicator of the app while a window of pairing or a question of approval is open | "video stopped: pairing window open" |
| T, on a desktop whose portal has no RemoteDesktop | "this desktop does not offer remote control" |
| R, a session closed after 3 faults of the decoder in 60 s | "the decoder stopped several times on this stream: the stream may be damaged or malicious" |
| R, a session closed after 3 slow decodings in 60 s | "the decoder cannot keep up with this stream; try a lower resolution or frame rate" |
| R, a decoder child that could not start | "the decoder could not start on this computer: <reason>", the reason one of "the kernel is older than Linux 5.9", "the system filter (seccomp) cannot be installed", "a protection offered by the kernel (Landlock) failed" |

## 41. Test vectors

### 41.1 The file

The vectors are the file `WFSS_VECTORS.txt`, published with this document.
SHA-256 of `WFSS_VECTORS.txt`: `b316f65f87d13050ddf28bf8b4e2fb94a293ba3d060fe0586fe37e5726149918`

**Format.** ASCII. Lines `name = value` inside sections `[name]`; a line
starting with `#` is a comment. A value is lower-case hex (the bytes in
their order on the wire), a decimal integer, or an ASCII text between
double quotes. A hex value longer than 24 bytes starts on the next line and
goes on in lines of 32 bytes indented by 4 spaces; the value is their
concatenation; an empty value has nothing after the `=`.

**Random bytes.** Each side draws from its own deterministic stream, for
the tests only, never in an application: block i is SHA-256(SHA-256(label)
|| u64 i), i from 0, and each draw takes the next bytes of the
concatenated blocks. Every draw is also written out, with a name, in the
order in which it is taken, so an implementation can either reproduce the
streams or take the values.

**The values of the library of WFAS v3.** K_fix, the static keys and the
entry keys of the two devices of the vectors are given, although in an
application they never leave the library: every key that WFSS derives
through the library (sections 4.1 and 4.2) can so be derived again with
KDF3, and the file gives the derived values too.

### 41.2 What it holds

| Section | Content | Sections of this document |
| --- | --- | --- |
| `pair` | the inputs of one pair (A opens, R; B answers, T); K_tag hello, K_tag i, K_hint, K_hctr, K_mac r; psk0 of both chains; K_mac1 of both directions; the code of the pair | 4.1, 4.2, 6.5 |
| `hints` | hint(1), hint(2), hint(2^62) | 13.3 |
| `hello` | the Hello of the handshake (counter 1) and another (counter 4242) | 8.3 |
| `handshake` | the challenge and its message, the prologue, the draws of R and T (the request, the ephemeral keys, the 64 bytes of ML-KEM-768 key generation, d \|\| z of FIPS 203 ML-KEM.KeyGen_internal, and the 32 bytes m of ML-KEM.Encaps_internal), both payloads in clear, the Init, the Resp, the eight keys of the session, and the Refuse that T would send instead | 8.4 to 8.8, 9, 10 |
| `records` | the first record of each direction in clear and sealed (PING, GROUP, CONFIG, CLOCK from T; PONG, GROUP_ACK and six commands from R), and the second record of T | 18, 19 |
| `commands` | the type and content of ten commands; the code of three requests of control | 31.2, 33.1 |
| `text` | a text before and after the filter of TEXT, and its cost | 33.7, 33.9 |
| `rekey` | rekey number 1 of that session: the draws, the prologue, the two messages, the five new keys | 22 |
| `unicast` | a VIDEO (D = 576), an AUDIO (A = 376) from T and a REPORT from R, in clear and sealed | 23 to 25 |
| `group` | the GROUP of the record above, its two keys, and a datagram of the group (Dg = 576) with the draws of the 15 free slots | 27 |
| `archive` | the WFSS record of the pair, the settings, an image, the archive file of that image, the name of a temporary file; the same record without confirmation and the settings with its switch | 6.3 to 6.7 |

### 41.3 Conformance

An implementation reproduces every value of the file from its inputs. The
vectors come from the reference implementation; their reproduction by a
second implementation written from this document alone is a condition of
release (section 0.3). A difference is a fault of this document or of an
implementation, and is resolved in this document first. A change of the
file is a change of the protocol.

## Appendix A. Frozen text of the hfs draft

The protocol name enters the initial hash, and the message that announced
the draft warned that token names might change. The text below is copied
byte for byte from the draft, which is in the public domain (its section 7,
"IPR": "This document is hereby placed in the public domain.").

- Title: "KEM-based Hybrid Forward Secrecy for Noise"; author: Trevor Perrin;
  revision 1; status "unofficial/unstable"; date 2018-11-17.
- Address: https://github.com/noiseprotocol/noise_hfs_spec, file
  `noise_hfs.md`, read on 26 November 2026 from the `master` branch;
  SHA-256 of the file:
  746c930e1b8d09edf955f9c36a2565d24472209b5ee717fcb19ae1ba052cdd29.

Its sections 4 and 5, as written there:

```
# 4. KEM tokens

Two new tokens are introduced by this document:

 * **`"e1"`** = This token directs the sender to call `GENERATE_KEM_KEYPAIR()`.
   The resulting KEM public key is transferred to the recipient as if it was a
   static DH public key (i.e. using `EncryptAndHash()` if a key is available).

 * **`"ekem1"`** = This token directs the sender to call
   `GENERATE_KEM_CIPHERTEXT()` using a previously received KEM public key.  The
   resulting KEM ciphertext is transferred to the recipient as if it was
   a static DH public key (i.e. using `EncryptAndHash()` if a key is available).  On
   receiving this token, the recipient will call `KEM(key_pair, ciphertext)` to
   derive the same `kem_output` as the sender possesses.  On sending or
   receiving this token, the parties call `MixKey(kem_output)`.

# 5. The `"hfs"` modifier

The `"hfs"` pattern modifier adds an `"e1"` token directly following the first
occurrence of `"e"`, unless there is a DH operation in this same message, in
which case the `"hfs"` token is placed directly after this DH (so that the
public key will be encrypted).

The `"hfs"` modifier also adds an `"ekem1"` token directly following the
first occurrence of `"ee"`.

When the `"hfs"` modifier is used, the DH name section must contain a KEM
algorithm name directly following the DH algorithm name, separated by a plus sign.
```

The two rows of its table of patterns that WFSS uses:

```
+--------------------------------+--------------------------------------+
|     NN:                        |     NNhfs:                           |
|       -> e                     |       -> e, e1                       |
|       <- e, ee                 |       <- e, ee, ekem1                |
+--------------------------------+--------------------------------------+
|     KK:                        |       KKhfs:                         |
|       -> s                     |         -> s                         |
|       <- s                     |         <- s                         |
|       ...                      |         ...                          |
|       -> e, es, ss             |         -> e, e1, es, ss             |
|       <- e, ee, se             |         <- e, ee, ekem1, se          |
+--------------------------------+--------------------------------------+
```

For KK the rule of section 5 gives `-> e, es, e1, ss`, the table `-> e, e1,
es, ss`; WFSS uses the table, with `psk` first (`psk0`) (section 9.1).

## Appendix B. Sizes of part 1

| Item | Bytes |
| --- | --- |
| Hello | 68 |
| Challenge | 36 |
| Prologue | 69 |
| Init (payload 64 in clear, 80 encrypted) | 1364 |
| Resp (payload 64 in clear, 80 encrypted) | 1236 |
| Refuse | 32 |
| Prologue of a rekey | 14 |
| Chain record | 362 |
| WFSS pair record | 792 |
| WFAS v3 pair record | 420 |
| WFAS v3 device record | 40 |
| Settings | 136 |
| Image | 177 + 1212 p, p pairs (at most 77,745) |
| File `archive` | 68 + image |
| File `archive.key` (Android) | 68 |

## Appendix C. Constants of part 2

The identifiers are names for the implementations; times are in
milliseconds.

| Identifier | Value | Meaning | Section |
| --- | --- | --- | --- |
| `OPENINGS_TOTAL` | 16 | openings in all | 12.3 |
| `OPENINGS_PER_SOURCE` | 2 | openings per source | 12.3 |
| `OPENINGS_PER_PREFIX` | 8 | openings per IPv6 /64 prefix | 12.3 |
| `NONEVICT_MS` | 500 | a new Hello and its first twin cannot be evicted, from the Challenge | 12.3 |
| `FD_RESERVE` | 512 | descriptors kept apart from the slots | 12.4 |
| `SLOTS_MAX` | 4096 | most slots | 12.4 |
| `SLOTS_MIN` | 256 | fewest slots with which T opens its port | 12.4 |
| `NONEVICT_IN_RESERVE` | 208 | most connections that live in the reserve after losing their slot | 12.4 |
| `HELLO_DEADLINE_MS` | 2000 | from the connection to the Hello | 12.5 |
| `CHALLENGE_DELAY_MS` | 10 | from the Hello to the Challenge | 12.5 |
| `INIT_DEADLINE_MS` | 2000 | from the Challenge to the Init | 12.5 |
| `CLOSE_DELAY_MS` | 100 | from a message to its closure without an answer | 12.5 |
| `ANSWER_DEADLINE_MS` | 2000 | from the Init to taking the chain or answering read-only | 12.5 |
| `COUNTER_LIMIT` | 9223372036854775808 | 2^63: every Hello counter is below it | 13.1 |
| `R_BLOCK` | 32 | counters written ahead by R | 13.1 |
| `R_SILENT_ATTEMPTS` | 3 | attempts without a Challenge before the skip | 13.1 |
| `R_SKIP` | 64 | counters skipped after them | 13.1 |
| `T_MAX_LIMIT` | 4611686018427387904 | 2^62: the largest maximum of T in a Resp | 13.1 |
| `T_MAX_WRITE_MS` | 2000 | at most one write of the maxima alone in this time | 13.2 |
| `HINTS_FORWARD` | 256 | forward hints per chain | 13.3 |
| `HINTS_BACK` | 64 | backward hints per chain | 13.3 |
| `SLOW_SEARCH_MAX` | 64 | most tags of a slow search | 13.3 |
| `RECENT` | 64 | n > m - 64 and n <= m is recent (or a twin) | 13.4 |
| `THRESHOLD` | 16777216 | 2^24: n > m + 2^24 is beyond the threshold | 13.4 |
| `TWIN_MS` | 2000 | the twin window of a burned counter | 13.4 |
| `BUSY_MS` | 2000 | a chain stays busy after a handshake finished | 13.5 |
| `PAUSE_MS` | 2000 | the opening pause | 13.5 |
| `LANE_MS` | 2000 | one Challenge of the lane per chain and per source | 13.6 |
| `TWINS_PER_SOURCE` | 1 | twins per source and per chain in a twin window | 13.6 |
| `CAP_QUEUE_MS` | 1000 | a request of a cap not served within this time is dropped | 15.1 |
| `RO_PER_SOURCE_MS` | 2000 | one read-only handshake per chain and per source | 16.1 |
| `SIX_WAIT_MS` | 2000 | T waits for the first record of R after an outcome 6 | 16.2 |
| `SIX_WAITING_MAX` | 3 | connections per chain waiting after an outcome 6 | 16.2 |
| `ALARM_WINDOW_MS` | 60000 | the windows of the alarm of T | 16.3 |
| `ALARM_REFUSES` | 2 | Refuse in a window that raise the alarm | 16.3 |
| `ALARM_READ_ONLY` | 4 | counted read-only handshakes in a window that raise the alarm | 16.3 |
| `ERRORS_ALARM` | 2 | errors of the chain record that raise the alarm | 16.3 |
| `SLOW_HANDSHAKE_MS` | 800 | a holder slower than this does not count | 16.3 |
| `SLOW_WRITE_MS` | 150 | a chain write slower than this does not count | 16.3 |
| `R_RETRY_MS` | 120000 | retries belong to the gesture for this time | 17.1 |
| `R_CHALLENGE_DEADLINE_MS` | 5000 | from the Hello to the Challenge, on R | 17.2 |
| `R_ANSWER_DEADLINE_MS` | 30000 | from the Init to the Resp or the Refuse, on R | 17.2 |
| `R_SIX_ALARM` | 2 | counted outcomes 6 that raise the alarm on R | 17.3 |
| `R_WAIT_BASE_MS` | 2100 | the first wait between attempts | 17.4 |
| `R_WAIT_MAX_MS` | 30000 | the longest wait between attempts | 17.4 |
| `R_WAIT_RANDOM_MS` | 1000 | the random delay is below this | 17.4 |
| `R_UNSEEN_WAIT_MS` | 5000 | from the Challenge of an unseen attempt to the next Hello | 17.4 |
| `R_PROBE_MS` | 300 | R waits this for the probes before the remembered address | 17.5 |
| `R_OLD_ADDRESS_HELLOS` | 8 | Hellos in a row towards the remembered address without a Resp | 17.5 |

## Appendix D. Constants of part 3

The identifiers are names for the implementations; times are in
milliseconds.

| Identifier | Value | Meaning | Section |
| --- | --- | --- | --- |
| `RECORD_LEN` | 256 | bytes of a record | 18.1 |
| `RECORD_PLAIN_LEN` | 240 | bytes in clear of a record | 18.1 |
| `RECORD_LIMIT` | 1152921504606846976 | 2^60 records in a direction close the session | 18.1 |
| `T_RECORD_MS` | 100 | the period of the records of T | 18.1 |
| `R_RECORD_FAST_MS` | 10 | the period of the records of R with bit 2 granted | 18.1 |
| `R_RECORD_SLOW_MS` | 100 | the period of the records of R without bit 2 | 18.1 |
| `SILENCE_MS` | 3000 | no valid record for this long closes with BYE 5 | 18.1 |
| `FIRST_RECORD_WAIT_MS` | 30000 | T waits for the first record of R from the Resp | 18.1 |
| `RESERVE_FAST` | 350 | records of the reserve at the period of 10 ms | 18.1 |
| `RESERVE_SLOW` | 35 | records of the reserve at the period of 100 ms | 18.1 |
| `RESERVE_REFILL_PERCENT` | 102 | the refill of a reserve, in percent of the rate (102 records per second at 10 ms) | 18.1 |
| `NOTSENT_LOWAT` | 512 | `TCP_NOTSENT_LOWAT` of the control socket, bytes | 18.2 |
| `SIDE_MIN` | 16 | smallest width or height of CONFIG | 19.4 |
| `SIDE_MAX` | 8192 | largest width or height of CONFIG | 19.4 |
| `PIXELS_MAX` | 36000000 | most pixels of CONFIG | 19.4 |
| `CONFIG_MIN_MS` | 2000 | T sends a CONFIG at most this often, but for geometry and codec | 19.4 |
| `CONFIG_WAIT_MS` | 500 | R keeps the frames of an unseen configuration | 19.4 |
| `CONFIG_TOKENS_R` | 20 | the bucket of the CONFIGs of T on R, tokens | 19.4 |
| `CONFIG_REFILL_R` | 2 | tokens back each second in the bucket on R | 19.4 |
| `CONFIG_TOKENS_T` | 10 | the bucket of T for its own CONFIGs, tokens | 19.4 |
| `CONFIG_REFILL_T` | 1 | tokens back each second in the bucket on T | 19.4 |
| `CODEC_CHANGES_MAX` | 6 | changes of codec on R in 60 s; one more closes with BYE 4 | 19.4, 36.8 |
| `CODEC_CHANGES_MS` | 60000 | the window of `CODEC_CHANGES_MAX` | 19.4, 36.8 |
| `A_OVERHEAD` | 56 | A = bitrate x duration / 8000 + this | 19.5 |
| `A_GROUP_OVERHEAD` | 188 | A multicast = bitrate x duration / 8000 + this | 19.5 |
| `AUDIO_SWITCH_MS` | 2000 | T moves to a new audio epoch after this at most | 19.5 |
| `CONSENT_MS` | 30000 | no answer of the person within this counts as a refusal | 19.6 |
| `PREFS_MIN_MS` | 500 | T applies PREFS at most this often | 19.8 |
| `PINGS_UNANSWERED_MAX` | 31 | most PINGs without an answer | 20 |
| `ECHO_MAX_MS` | 3000 | an echo older than this closes with BYE 5 | 20 |
| `REKEY_AFTER_MS` | 120000 | R starts a rekey this long after the end of the previous | 22 |
| `REKEY_PHASE_MS` | 30000 | plus a random phase below this, per session | 22 |
| `REKEY_MIN_MS` | 90000 | a rekey started earlier closes with BYE 4 | 22 |
| `REKEY_MAX_MS` | 210000 | without a rekey ended by then T closes with BYE 1 | 22 |
| `REKEY_FAIL_MS` | 20000 | a rekey not ended within this of its first piece closes with BYE 1 | 22 |
| `REKEY_PIECE` | 220 | bytes of a piece of the rekey, but the last | 22 |
| `REKEY_PIECES` | 6 | pieces of each message of the rekey | 22 |
| `REKEY_R_LEN` | 1264 | bytes of the message of R | 22 |
| `REKEY_T_LEN` | 1168 | bytes of the message of T | 22 |
| `MEDIA_OLD_INDEX_MS` | 2000 | the old media index is accepted this long after the switch | 22 |

## Appendix E. Constants of part 4

The identifiers are names for the implementations; times are in
milliseconds, rates in bit/s.

| Identifier | Value | Meaning | Section |
| --- | --- | --- | --- |
| `MEDIA_PORT` | 14115 | the UDP port of the media, unicast and group | 23.1 |
| `UNICAST_HEADER_LEN` | 16 | bytes of the unicast header in clear | 23.3 |
| `MEDIA_COMMON_LEN` | 6 | common bytes at the head of the encrypted part | 23.4 |
| `VIDEO_BODY_LEN` | 20 | bytes of the body of VIDEO before the fragment | 24.1 |
| `AUDIO_BODY_LEN` | 18 | bytes of the body of AUDIO before the Opus frame | 25.1 |
| `R_DATAGRAM_LEN` | 256 | bytes of every datagram towards T | 23.4 |
| `VIDEO_OVERHEAD` | 58 | F = D - this in unicast | 24.1 |
| `GROUP_VIDEO_OVERHEAD` | 190 | Fg = Dg - this in the group | 27.6 |
| `GROUP_HEADER_LEN` | 20 | bytes of the header of a datagram of the group | 27.5 |
| `GROUP_TAGS` | 16 | slots of the tags of the group | 27.5 |
| `GROUP_TAG_LEN` | 8 | bytes of the tag of a slot | 27.5 |
| `REPLAY_WINDOW` | 4096 | counters of the anti-replay window | 23.6 |
| `MEDIA_LIMIT` | 1152921504606846976 | 2^60 datagrams in a direction close the session | 23.3 |
| `FRAGMENTS_MAX` | 8192 | fragments of a frame at most | 24.1 |
| `NACK_ENTRIES_MAX` | 27 | entries of a NACK at most | 25.3 |
| `PUNCH_MS` | 100 | R sends a PUNCH this often | 23.2 |
| `PUNCH_MAX_MS` | 12000 | R sends PUNCH for at most this long | 23.2 |
| `MEDIA_CONSENT_MS` | 2000 | T sends media only after a valid datagram of R within this | 23.2 |
| `REPORT_MS` | 50 | R sends a REPORT this often | 23.2 |
| `NACK_LOST_MS` | 5 | a piece counts as lost this long after the last arrival | 25.3 |
| `NACK_LOST_DATAGRAMS` | 3 | or this many datagrams later | 25.3 |
| `NACK_TRIES` | 2 | a piece is asked for at most this many times | 25.3 |
| `NACK_MARGIN_MS` | 5 | a piece is asked again after a round trip plus this | 25.3 |
| `RECOVER_FIRST_MS` | 400 | RECOVER 3 not before this | 25.4 |
| `T_HOLD_MS` | 500 | T keeps the frames this long for retransmissions | 25.5 |
| `RETX_MIN_BPS` | 500000 | the budget of a viewer is at least this, bit/s | 25.5 |
| `RETX_EXTRA_BPS` | 500000 | the common budget is the encoder plus this, bit/s | 25.5 |
| `REPORTS_PER_100MS` | 8 | REPORTs of a viewer read per 100 ms at most | 25.5 |
| `NACK_ENTRIES_KEPT` | 1024 | NACK entries of a viewer kept at most | 25.5 |
| `R_INCOMPLETE_FRAMES` | 256 | incomplete frames kept by R at most | 25.5 |
| `R_INCOMPLETE_BYTES` | 64000000 | bytes of incomplete frames on R at most (MB = 10^6 bytes) | 25.5 |
| `R_WAITING_FRAMES` | 180 | frames waiting for the decoder on R at most | 25.5 |
| `R_WAITING_BYTES` | 64000000 | bytes waiting for the decoder on R at most | 25.5 |
| `VIEWERS_MAX` | 16 | viewers at most | 26 |
| `VIEWERS_DEFAULT` | 4 | viewers by default | 26 |
| `CODEC_BACK_MS` | 60000 | back to H.265, and values up again, after this | 26 |
| `GROUP_LOSS_PERCENT` | 2 | losses on the group above this percent | 27.1 |
| `GROUP_LOSS_MS` | 5000 | for this long send the viewer to unicast | 27.1 |
| `GROUP_KEY_MS` | 600000 | a new key of the group at least this often | 27.7 |
| `GROUP_SWITCH_MS` | 2000 | T moves to a new key of the group after this at most | 27.7 |
| `GROUP_OLD_KEY_MS` | 2000 | the old key stays valid this long after a normal exit | 27.7 |
| `RECOVERS_MAX` | 10 | recoveries of a viewer before it is marked | 26 |
| `RECOVERS_WINDOW_MS` | 60000 | in this window | 26 |
| `RECOVER_SLOW_MS` | 5000 | then at most one recovery this often | 26 |
| `MIN_FRAME_MS` | 100 | with bit 2, a frame at least this often | 24.3 |
| `FPS_MAX` | 144 | fps of the encoder at most | 26 |
| `BITRATE_STEP_BPS` | 50000 | steps of the video bitrate, bit/s | 26 |
| `BITRATE_MIN_BPS` | 100000 | lowest video bitrate, bit/s | 26 |
| `SCALE_MIN_PERCENT` | 10 | smallest scale step | 26 |
| `SCALE_STEP_PERCENT` | 5 | scale steps every this percent | 26 |
| `SIDE_ALIGN` | 16 | sides of the encoder are multiples of this | 26 |

## Appendix F. Constants of part 5

The identifiers are names for the implementations; times are in
milliseconds.

| Identifier | Value | Meaning | Section |
| --- | --- | --- | --- |
| `CONTROL_EPOCH_MAX` | 65535 | the epoch at which the session closes | 30.1 |
| `CONTROL_SILENCE_MS` | 500 | in state 1, no valid record of R for this long: 6 | 30.4 |
| `CONTROL_ECHO_MAX_MS` | 500 | in state 1, an age of the echo above this: 6 | 30.4 |
| `CONTROL_RESUME_RTT_MS` | 150 | from 6, resume on a PONG with a round trip up to this | 30.4 |
| `CONTROL_SUSPEND_MAX_MS` | 30000 | in 6 for this long: 9 | 30.4 |
| `CONTROL_REQUEST_GAP_MS` | 2000 | T ignores a request within this of its last answer | 30.6 |
| `CONTROL_REQUEST_GAP_R_MS` | 2100 | R asks again at least this long after the answer | 30.6 |
| `CONTROL_QUESTION_MS` | 30000 | a question without an answer for this long is a no | 31.1 |
| `CONTROL_WINDOW_MS` | 30000 | the window of the system accepted within this of the yes | 31.1 |
| `CONTROL_YES_DELAY_MS` | 1000 | Yes works only this long after the question appears | 31.2 |
| `CONTROL_CODE_TRIES` | 3 | wrong codes that count as a no | 31.2 |
| `CONTROL_CODE_MOD` | 1000 | the code of the request is modulo this | 31.2 |
| `CONTROL_PAUSE_MS` | 60000 | the automatic no after a no | 31.4 |
| `CONTROL_NOS` | 3 | noes of control of a pair that give the longer pause | 31.4 |
| `CONTROL_NOS_WINDOW_MS` | 600000 | within this | 31.4 |
| `CONTROL_NOS_PAUSE_MS` | 600000 | the automatic no after the third | 31.4 |
| `CONTROL_NOS_HOUR` | 6 | at this no in one hour, the proposal to lower the permission | 31.4 |
| `CONTROL_IDLE_MS` | 600000 | a grant without commands for this long: 4 | 32.1 |
| `CONTROL_MAX_MS` | 1800000 | a grant ends this long after its start: 4, with the limit of the pair at its default (byte 790 at 0) | 32.1 |
| `CONTROL_LIMIT_1_MS` | 3600000 | the limit of byte 790 at 1 | 32.1 |
| `CONTROL_LIMIT_2_MS` | 14400000 | the limit of byte 790 at 2 | 32.1 |
| `CONTROL_LIMIT_3_MS` | 28800000 | the limit of byte 790 at 3; at 4 there is none | 32.1 |
| `CONTROL_IN_USE_MS` | 300000 | the device is in use while its last physical input is younger than this | 28.1 |
| `MOUSE_REL_MAX` | 4096 | the largest step of MOUSE_REL, either sign | 33.1 |
| `SCROLL_MAX` | 1920 | the largest SCROLL, either sign | 33.1 |
| `BUTTON_MAX` | 5 | the highest button | 33.1 |
| `KEYS_DOWN_MAX` | 16 | keys pressed together at most | 33.5 |
| `TEXT_MAX` | 4096 | bytes of a whole text at most | 33.6 |
| `TEXT_BYTES_PER_TOKEN` | 4 | a text costs ceil(L / this) tokens | 33.9 |
| `T_TOKENS` | 2048 | the bucket of T | 33.9 |
| `T_TOKENS_PER_RECORD` | 10 | added at every valid record of R | 33.9 |
| `R_TOKENS` | 1024 | the bucket of R | 33.9 |
| `R_TOKENS_PER_RECORD` | 8 | added at every record that R sends | 33.9 |
| `VIDEO_BEHIND_MS` | 300 | in state 1, a frame shown this much older than the newest: RECOVER 1 | 35 |
| `VIDEO_BEHIND_PAUSE_MS` | 500 | behind by more than this: commands paused | 35 |
| `VIDEO_STALL_MS` | 500 | no complete frame for this long: commands paused | 35 |
