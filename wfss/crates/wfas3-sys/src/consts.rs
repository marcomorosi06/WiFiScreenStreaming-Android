// Constants of wfas.h and wfas_tp.h (WFAS v3 draft 8), checked against the C
// header at run time by layout.rs.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Constants of the WFAS v3 C library.

/// Protocol version of WFAS v3.
pub const PROTOCOL_VERSION: u32 = 3;
/// Largest UDP payload of WFAS v3.
pub const MAX_DATAGRAM: usize = 1400;
/// Largest audio payload of a WFAS v3 packet.
pub const MAX_AUDIO_PAYLOAD: usize = 1344;
/// Most pairs a device holds.
pub const MAX_PAIRS: u32 = 64;
/// Most WFAS v3 sessions at a time.
pub const MAX_SESSIONS: u32 = 8;
/// "No pair" or "no session".
pub const NONE: u32 = 0xFFFF_FFFF;
/// Seed of `wfas3_device_init`.
pub const SEED_LEN: usize = 48;
/// Entropy of `wfas3_add_entropy`.
pub const ENTROPY_LEN: usize = 32;
/// Stored device record.
pub const DEVICE_RECORD_LEN: usize = 40;
/// Stored pair record.
pub const PAIR_RECORD_LEN: usize = 420;
/// Label record of a headless device.
pub const LABEL_RECORD_LEN: usize = 48;
/// Pairing code.
pub const CODE_LEN: usize = 32;
/// Pairing code as text, with its NUL.
pub const CODE_TEXT_LEN: usize = 65;
/// Pairing code for a QR code, with its NUL.
pub const CODE_QR_LEN: usize = 59;
/// PIN digits.
pub const PIN_LEN: usize = 8;
/// Declared name.
pub const NAME_LEN: usize = 32;
/// Cleaned name with its NUL.
pub const NAME_TEXT_LEN: usize = 33;

/// Status: success.
pub const OK: u32 = 0;
/// Status: invalid argument.
pub const E_ARG: u32 = 1;
/// Status: datagram dropped.
pub const E_DROP: u32 = 2;
/// Status: authentication failed.
pub const E_AUTH: u32 = 3;
/// Status: fresh entropy needed.
pub const E_ENTROPY: u32 = 4;
/// Status: a primitive gives a wrong answer.
pub const E_SELFTEST: u32 = 5;
/// Status: not allowed in the current state.
pub const E_STATE: u32 = 6;
/// Status: no free slot.
pub const E_FULL: u32 = 7;
/// Status: not allowed by the permissions of the pair.
pub const E_PERM: u32 = 8;

/// Event: store the record of `out.pair`.
pub const EV_STORE_PAIR: u32 = 0x0001;
/// Event: store the device record.
pub const EV_STORE_DEVICE: u32 = 0x0002;
/// Event: a session is up.
pub const EV_SESSION_UP: u32 = 0x0004;
/// Event: a session was closed.
pub const EV_SESSION_DOWN: u32 = 0x0008;
/// Event: the keys of the pair were used elsewhere.
pub const EV_SUSPECT: u32 = 0x0010;
/// Event: the attempt ended.
pub const EV_ATTEMPT_FAILED: u32 = 0x0020;
/// Event: the peer refused.
pub const EV_REFUSED: u32 = 0x0040;
/// Event: the attempt yielded.
pub const EV_ATTEMPT_YIELDED: u32 = 0x0080;
/// Event: audio to play.
pub const EV_AUDIO: u32 = 0x0100;
/// Event: the stream may start.
pub const EV_STREAM_START: u32 = 0x0200;
/// Event: stop sending.
pub const EV_STREAM_STOP: u32 = 0x0400;
/// Event: new stream parameters.
pub const EV_STREAM_PARAMS: u32 = 0x0800;
/// Event: nothing from the peer for 1 s.
pub const EV_PEER_SILENT: u32 = 0x1000;
/// Event: the peer is heard again.
pub const EV_PEER_BACK: u32 = 0x2000;
/// Event: erase the stored record of the pair.
pub const EV_PAIR_ERASED: u32 = 0x4000;
/// Event: the peer removed this pair.
pub const EV_FORGET_ASKED: u32 = 0x8000;
/// Event: the session has new keys.
pub const EV_REKEYED: u32 = 0x1_0000;
/// Event: the session address changed.
pub const EV_PATH_CHANGED: u32 = 0x2_0000;
/// Event: the peer answered a search.
pub const EV_FOUND: u32 = 0x4_0000;
/// Event: the search ended without an answer.
pub const EV_NOT_FOUND: u32 = 0x8_0000;
/// Event: a PIN-mode beacon.
pub const EV_BEACON: u32 = 0x10_0000;
/// Event: ask the user about a pairing.
pub const EV_PAIR_ASK: u32 = 0x20_0000;
/// Event: show the 6-digit code.
pub const EV_PAIR_CODE: u32 = 0x40_0000;
/// Event: a new pair.
pub const EV_PAIRED: u32 = 0x80_0000;
/// Event: the pairing ended without a pair.
pub const EV_PAIR_FAILED: u32 = 0x100_0000;
/// Event: a pairing race.
pub const EV_PAIR_RACE: u32 = 0x200_0000;
/// Event: the pairing window closed.
pub const EV_WINDOW_CLOSED: u32 = 0x400_0000;
/// Event: join the multicast group.
pub const EV_GROUP_JOIN: u32 = 0x800_0000;
/// Event: leave the multicast group.
pub const EV_GROUP_LEAVE: u32 = 0x1000_0000;
/// Event: the keys of `wfas3_ext_mac1_in` and `wfas3_ext_mac1_out` changed.
pub const EV_ENTRY_KEYS: u32 = 0x2000_0000;

/// Permission: the peer may receive our audio.
pub const PERM_RECEIVE: u32 = 0x01;
/// Permission: the microphone.
pub const PERM_MICROPHONE: u32 = 0x02;

/// `wfas3_ext_session`: a session handshake completed.
pub const EXT_HANDSHAKE: u32 = 1;
/// `wfas3_ext_session`: a session is open.
pub const EXT_OPEN: u32 = 2;
/// `wfas3_ext_session`: a session open before has ended.
pub const EXT_CLOSED: u32 = 3;

/// ML-KEM-768 encapsulation key.
pub const MLKEM_PK: usize = 1184;
/// ML-KEM-768 decapsulation key.
pub const MLKEM_SK: usize = 2400;
/// ML-KEM-768 ciphertext.
pub const MLKEM_CT: usize = 1088;
