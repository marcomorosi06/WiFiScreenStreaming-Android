// Constants of the protocol core: the labels and names of part 1 of the
// specification and every constant of its part 2 (Appendix C). The
// identifiers of part 2 are those of Appendix C, and tools/spec_consts_check.py
// checks that each value here equals the value written there. Times are in
// milliseconds.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Labels, protocol names and the constants of Appendix C.

// ---------------------------------------------------------------------
// Part 1: names and labels (sections 4, 6, 9 and 10).

/// Protocol name of the handshake (section 9.1).
pub const NAME_KK: &[u8] = b"Noise_KKhfs+psk0_25519+MLKEM768_ChaChaPoly_SHA256";
/// Protocol name of the rekey (section 9.1).
pub const NAME_NN: &[u8] = b"Noise_NNhfs+psk0_25519+MLKEM768_ChaChaPoly_SHA256";

/// Label of `K_tagH`, the tag of the Hello (section 4.1).
pub const LABEL_TAG_HELLO: &[u8] = b"wfss1 tag hello";
/// Label of `K_tag`, the tag of the Init.
pub const LABEL_TAG_INIT: &[u8] = b"wfss1 tag i";
/// Label of `K_hint`, the hint of the Hello.
pub const LABEL_HINT: &[u8] = b"wfss1 hint";
/// Label of `K_hctr`, the mask of the Hello counter.
pub const LABEL_HCTR: &[u8] = b"wfss1 hctr";
/// Label of `K_mac`, the MAC of T on Resp and Refuse.
pub const LABEL_MAC_R: &[u8] = b"wfss1 mac r";
/// Label of psk0, with the context `s_i || s_r`.
pub const LABEL_PSK: &[u8] = b"wfss1 psk";

/// Label of `K_w`, the key of one write of the archive, with the salt of
/// its header (section 6.3).
pub const LABEL_ARCHIVE: &[u8] = b"wfss1 archive";
/// Label of the pair code shown with the local name (section 6.5).
pub const LABEL_PAIR_CODE: &[u8] = b"wfss1 pair code";

/// Session keys from the final chaining key (section 10).
pub const INFO_CTL_R2T: &[u8] = b"wfss1 ctl r2t";
/// Records T -> R.
pub const INFO_CTL_T2R: &[u8] = b"wfss1 ctl t2r";
/// Unicast datagrams R -> T.
pub const INFO_MED_R2T: &[u8] = b"wfss1 med r2t";
/// Unicast datagrams T -> R.
pub const INFO_MED_T2R: &[u8] = b"wfss1 med t2r";
/// psk of the first rekey.
pub const INFO_REKEY: &[u8] = b"wfss1 rekey";
/// cand of the chain after this session.
pub const INFO_PSK_NEXT: &[u8] = b"wfss1 psk next";
/// Fingerprint of the session (16 bytes).
pub const INFO_LAST: &[u8] = b"wfss1 last";
/// `K_code`, for the code of the control requests.
pub const INFO_CODE: &[u8] = b"wfss1 code";

/// The TCP and UDP port of WFSS (section 7.2).
pub const PORT: u16 = 14114;

// ---------------------------------------------------------------------
// Part 2: Appendix C.

/// Openings in all (12.3).
pub const OPENINGS_TOTAL: usize = 16;
/// Openings per source (12.3).
pub const OPENINGS_PER_SOURCE: usize = 2;
/// Openings per IPv6 /64 prefix (12.3).
pub const OPENINGS_PER_PREFIX: usize = 8;
/// A new Hello and its first twin cannot be evicted, from the Challenge (12.3).
pub const NONEVICT_MS: u64 = 500;
/// Descriptors kept apart from the slots (12.4).
pub const FD_RESERVE: usize = 512;
/// Most slots (12.4).
pub const SLOTS_MAX: usize = 4096;
/// Fewest slots with which T opens its port (12.4).
pub const SLOTS_MIN: usize = 256;
/// Most connections that live in the reserve after losing their slot (12.4).
pub const NONEVICT_IN_RESERVE: usize = 208;
/// From the connection to the Hello (12.5).
pub const HELLO_DEADLINE_MS: u64 = 2000;
/// From the Hello to the Challenge (12.5).
pub const CHALLENGE_DELAY_MS: u64 = 10;
/// From the Challenge to the Init (12.5).
pub const INIT_DEADLINE_MS: u64 = 2000;
/// From a message to its closure without an answer (12.5).
pub const CLOSE_DELAY_MS: u64 = 100;
/// From the Init to taking the chain or answering read-only (12.5).
pub const ANSWER_DEADLINE_MS: u64 = 2000;
/// 2^63: every Hello counter is below it (13.1).
pub const COUNTER_LIMIT: u64 = 9_223_372_036_854_775_808;
/// Counters written ahead by R (13.1).
pub const R_BLOCK: u64 = 32;
/// Attempts without a Challenge before the skip (13.1).
pub const R_SILENT_ATTEMPTS: u32 = 3;
/// Counters skipped after them (13.1).
pub const R_SKIP: u64 = 64;
/// 2^62: the largest maximum of T in a Resp (13.1).
pub const T_MAX_LIMIT: u64 = 4_611_686_018_427_387_904;
/// At most one write of the maxima alone in this time (13.2).
pub const T_MAX_WRITE_MS: u64 = 2000;
/// Forward hints per chain (13.3).
pub const HINTS_FORWARD: u64 = 256;
/// Backward hints per chain (13.3).
pub const HINTS_BACK: u64 = 64;
/// Most tags of a slow search (13.3).
pub const SLOW_SEARCH_MAX: usize = 64;
/// n > m - 64 and n <= m is recent, or a twin (13.4).
pub const RECENT: u64 = 64;
/// 2^24: n > m + 2^24 is beyond the threshold (13.4).
pub const THRESHOLD: u64 = 16_777_216;
/// The twin window of a burned counter (13.4).
pub const TWIN_MS: u64 = 2000;
/// A chain stays busy after a handshake finished (13.5).
pub const BUSY_MS: u64 = 2000;
/// The opening pause (13.5).
pub const PAUSE_MS: u64 = 2000;
/// One Challenge of the lane per chain and per source (13.6).
pub const LANE_MS: u64 = 2000;
/// Twins per source and per chain in a twin window (section 13.6).
pub const TWINS_PER_SOURCE: usize = 1;
/// A request of a cap not served within this time is dropped (section 15.1).
pub const CAP_QUEUE_MS: u64 = 1000;
/// One read-only handshake per chain and per source (16.1).
pub const RO_PER_SOURCE_MS: u64 = 2000;
/// T waits for the first record of R after an outcome 6 (16.2).
pub const SIX_WAIT_MS: u64 = 2000;
/// Connections per chain waiting after an outcome 6 (16.2).
pub const SIX_WAITING_MAX: usize = 3;
/// The windows of the alarm of T (16.3).
pub const ALARM_WINDOW_MS: u64 = 60_000;
/// Refuse in a window that raise the alarm (16.3).
pub const ALARM_REFUSES: usize = 2;
/// Counted read-only handshakes in a window that raise the alarm (16.3).
pub const ALARM_READ_ONLY: usize = 4;
/// Errors of the chain record that raise the alarm (16.3).
pub const ERRORS_ALARM: u8 = 2;
/// A holder slower than this does not count (16.3).
pub const SLOW_HANDSHAKE_MS: u64 = 800;
/// A chain write slower than this does not count (16.3).
pub const SLOW_WRITE_MS: u64 = 150;
/// Retries belong to the gesture for this time (17.1).
pub const R_RETRY_MS: u64 = 120_000;
/// From the Hello to the Challenge, on R (17.2).
pub const R_CHALLENGE_DEADLINE_MS: u64 = 5000;
/// From the Init to the Resp or the Refuse, on R (17.2).
pub const R_ANSWER_DEADLINE_MS: u64 = 30_000;
/// Counted outcomes 6 that raise the alarm on R (17.3).
pub const R_SIX_ALARM: u8 = 2;
/// The first wait between attempts (17.4).
pub const R_WAIT_BASE_MS: u64 = 2100;
/// The longest wait between attempts (17.4).
pub const R_WAIT_MAX_MS: u64 = 30_000;
/// The random delay is below this (17.4).
pub const R_WAIT_RANDOM_MS: u64 = 1000;
/// From the Challenge of an unseen attempt to the next Hello (17.4).
pub const R_UNSEEN_WAIT_MS: u64 = 5000;
/// R waits this for the probes before the remembered address (17.5).
pub const R_PROBE_MS: u64 = 300;
/// Hellos in a row towards the remembered address without a Resp (17.5).
pub const R_OLD_ADDRESS_HELLOS: u32 = 8;

// The formats crate checks the same two limits; they must agree.
const _: () = assert!(COUNTER_LIMIT == wfss_wire::hs::COUNTER_LIMIT);
const _: () = assert!(T_MAX_LIMIT == wfss_wire::hs::T_MAX_LIMIT);
const _: () = assert!(COUNTER_LIMIT == 1 << 63 && T_MAX_LIMIT == 1 << 62 && THRESHOLD == 1 << 24);

// ---------------------------------------------------------------------
// Part 3: Appendix D.

/// Bytes of a record (section 18.1).
pub const RECORD_LEN: usize = 256;
/// Bytes in clear of a record.
pub const RECORD_PLAIN_LEN: usize = 240;
/// 2^60 records in a direction close the session.
pub const RECORD_LIMIT: u64 = 1_152_921_504_606_846_976;
/// The period of the records of T, ms.
pub const T_RECORD_MS: u64 = 100;
/// The period of the records of R with bit 2 granted, ms.
pub const R_RECORD_FAST_MS: u64 = 10;
/// The period of the records of R without bit 2, ms.
pub const R_RECORD_SLOW_MS: u64 = 100;
/// No valid record for this long closes with BYE 5, ms.
pub const SILENCE_MS: u64 = 3000;
/// T waits for the first record of R from the Resp, ms.
pub const FIRST_RECORD_WAIT_MS: u64 = 30_000;
/// Records of the reserve at the period of 10 ms.
pub const RESERVE_FAST: u64 = 350;
/// Records of the reserve at the period of 100 ms.
pub const RESERVE_SLOW: u64 = 35;
/// The refill of a reserve, in percent of the rate.
pub const RESERVE_REFILL_PERCENT: u64 = 102;
/// `TCP_NOTSENT_LOWAT` of the control socket, bytes (section 18.2).
pub const NOTSENT_LOWAT: u32 = 512;
/// Smallest width or height of CONFIG (section 19.4).
pub const SIDE_MIN: u16 = 16;
/// Largest width or height of CONFIG.
pub const SIDE_MAX: u16 = 8192;
/// Most pixels of CONFIG.
pub const PIXELS_MAX: u32 = 36_000_000;
/// T sends a CONFIG at most this often, but for geometry and codec, ms.
pub const CONFIG_MIN_MS: u64 = 2000;
/// R keeps the frames of an unseen configuration, ms.
pub const CONFIG_WAIT_MS: u64 = 500;
/// The bucket of the CONFIGs of T on R, tokens, full at the start.
pub const CONFIG_TOKENS_R: u64 = 20;
/// Tokens back in the bucket on R each second, on its raw clock.
pub const CONFIG_REFILL_R: u64 = 2;
/// The bucket that T keeps for its own CONFIGs, tokens.
pub const CONFIG_TOKENS_T: u64 = 10;
/// Tokens back in the bucket on T each second.
pub const CONFIG_REFILL_T: u64 = 1;
/// Most changes of codec in CONFIG, each a new decoder child on R,
/// in `CODEC_CHANGES_MS`: one more closes with BYE 4.
pub const CODEC_CHANGES_MAX: usize = 6;
/// The window of `CODEC_CHANGES_MAX`, ms.
pub const CODEC_CHANGES_MS: u64 = 60_000;
/// A = bitrate x duration / 8000 + this (section 19.5).
pub const A_OVERHEAD: u32 = 56;
/// A multicast = bitrate x duration / 8000 + this.
pub const A_GROUP_OVERHEAD: u32 = 188;
/// T moves to a new audio epoch after this at most, ms.
pub const AUDIO_SWITCH_MS: u64 = 2000;
/// No answer of the person within this counts as a refusal, ms (19.6).
pub const CONSENT_MS: u64 = 30_000;
/// T applies PREFS at most this often, ms (section 19.8).
pub const PREFS_MIN_MS: u64 = 500;
/// Most PINGs without an answer (section 20).
pub const PINGS_UNANSWERED_MAX: usize = 31;
/// An echo older than this closes with BYE 5, ms.
pub const ECHO_MAX_MS: u64 = 3000;
/// R starts a rekey this long after the end of the previous, ms (22).
pub const REKEY_AFTER_MS: u64 = 120_000;
/// Plus a random phase below this, per session, ms.
pub const REKEY_PHASE_MS: u64 = 30_000;
/// A rekey started earlier than this after the previous closes, ms.
pub const REKEY_MIN_MS: u64 = 90_000;
/// Without a rekey ended by then T closes with BYE 1, ms.
pub const REKEY_MAX_MS: u64 = 210_000;
/// A rekey not ended within this of its first piece closes, ms.
pub const REKEY_FAIL_MS: u64 = 20_000;
/// Bytes of a piece of the rekey, but the last.
pub const REKEY_PIECE: usize = 220;
/// Pieces of each message of the rekey.
pub const REKEY_PIECES: usize = 6;
/// Bytes of the message of R in a rekey.
pub const REKEY_R_LEN: usize = 1264;
/// Bytes of the message of T in a rekey.
pub const REKEY_T_LEN: usize = 1168;
/// The old media index is accepted this long after the switch, ms.
pub const MEDIA_OLD_INDEX_MS: u64 = 2000;

// Part 4: Appendix E.

/// The UDP port of the media, unicast and group (section 23.1).
pub const MEDIA_PORT: u16 = 14_115;
/// Bytes of the unicast header in clear (section 23.3).
pub const UNICAST_HEADER_LEN: usize = 16;
/// Common bytes at the head of the encrypted part (section 23.4).
pub const MEDIA_COMMON_LEN: usize = 6;
/// Bytes of the body of VIDEO before the fragment (section 24.1).
pub const VIDEO_BODY_LEN: usize = 20;
/// Bytes of the body of AUDIO before the Opus frame (section 25.1).
pub const AUDIO_BODY_LEN: usize = 18;
/// Bytes of every datagram towards T (section 23.4).
pub const R_DATAGRAM_LEN: usize = 256;
/// F = D - this in unicast (section 24.1).
pub const VIDEO_OVERHEAD: usize = 58;
/// Fg = Dg - this in the group (section 27.6).
pub const GROUP_VIDEO_OVERHEAD: usize = 190;
/// Bytes of the header of a datagram of the group (section 27.5).
pub const GROUP_HEADER_LEN: usize = 20;
/// Slots of the tags of the group (section 27.5).
pub const GROUP_TAGS: usize = 16;
/// Bytes of the tag of a slot (section 27.5).
pub const GROUP_TAG_LEN: usize = 8;
/// Counters of the anti-replay window (section 23.6).
pub const REPLAY_WINDOW: u64 = 4096;
/// 2^60 datagrams in a direction close the session (section 23.3).
pub const MEDIA_LIMIT: u64 = 1_152_921_504_606_846_976;
/// Fragments of a frame at most (section 24.1).
pub const FRAGMENTS_MAX: usize = 8192;
/// Entries of a NACK at most (section 25.3).
pub const NACK_ENTRIES_MAX: usize = 27;
/// R sends a PUNCH this often (section 23.2).
pub const PUNCH_MS: u64 = 100;
/// R sends PUNCH for at most this long (section 23.2).
pub const PUNCH_MAX_MS: u64 = 12_000;
/// T sends media only after a valid datagram of R within this (section 23.2).
pub const MEDIA_CONSENT_MS: u64 = 2000;
/// R sends a REPORT this often (section 23.2).
pub const REPORT_MS: u64 = 50;
/// A piece counts as lost this long after the last arrival (section 25.3).
pub const NACK_LOST_MS: u64 = 5;
/// Or this many datagrams later (section 25.3).
pub const NACK_LOST_DATAGRAMS: usize = 3;
/// A piece is asked for at most this many times (section 25.3).
pub const NACK_TRIES: usize = 2;
/// A piece is asked again after a round trip plus this (section 25.3).
pub const NACK_MARGIN_MS: u64 = 5;
/// RECOVER 3 not before this (section 25.4).
pub const RECOVER_FIRST_MS: u64 = 400;
/// T keeps the frames this long for retransmissions (section 25.5).
pub const T_HOLD_MS: u64 = 500;
/// The budget of a viewer is at least this, bit/s (section 25.5).
pub const RETX_MIN_BPS: u64 = 500_000;
/// The common budget is the encoder plus this, bit/s (section 25.5).
pub const RETX_EXTRA_BPS: u64 = 500_000;
/// REPORTs of a viewer read per 100 ms at most (section 25.5).
pub const REPORTS_PER_100MS: usize = 8;
/// NACK entries of a viewer kept at most (section 25.5).
pub const NACK_ENTRIES_KEPT: usize = 1024;
/// Incomplete frames kept by R at most (section 25.5).
pub const R_INCOMPLETE_FRAMES: usize = 256;
/// Bytes of incomplete frames on R at most (MB = 10^6 bytes, section 25.5).
pub const R_INCOMPLETE_BYTES: usize = 64_000_000;
/// Frames waiting for the decoder on R at most (section 25.5).
pub const R_WAITING_FRAMES: usize = 180;
/// Bytes waiting for the decoder on R at most (section 25.5).
pub const R_WAITING_BYTES: usize = 64_000_000;
/// Viewers at most (section 26).
pub const VIEWERS_MAX: usize = 16;
/// Viewers by default (section 26).
pub const VIEWERS_DEFAULT: usize = 4;
/// Back to H.265, and values up again, after this (section 26).
pub const CODEC_BACK_MS: u64 = 60_000;
/// Losses on the group above this percent (section 27.1).
pub const GROUP_LOSS_PERCENT: u32 = 2;
/// For this long send the viewer to unicast (section 27.1).
pub const GROUP_LOSS_MS: u64 = 5000;
/// A new key of the group at least this often (section 27.7).
pub const GROUP_KEY_MS: u64 = 600_000;
/// T moves to a new key of the group after this at most (section 27.7).
pub const GROUP_SWITCH_MS: u64 = 2000;
/// The old key stays valid this long after a normal exit (section 27.7).
pub const GROUP_OLD_KEY_MS: u64 = 2000;
/// Recoveries of a viewer before it is marked (section 26).
pub const RECOVERS_MAX: usize = 10;
/// In this window (section 26).
pub const RECOVERS_WINDOW_MS: u64 = 60_000;
/// Then at most one recovery this often (section 26).
pub const RECOVER_SLOW_MS: u64 = 5000;
/// With bit 2, a frame at least this often (section 24.3).
pub const MIN_FRAME_MS: u64 = 100;
/// Fps of the encoder at most (section 26).
pub const FPS_MAX: u16 = 144;
/// Steps of the video bitrate, bit/s (section 26).
pub const BITRATE_STEP_BPS: u64 = 50_000;
/// Lowest video bitrate, bit/s (section 26).
pub const BITRATE_MIN_BPS: u64 = 100_000;
/// Smallest scale step (section 26).
pub const SCALE_MIN_PERCENT: u32 = 10;
/// Scale steps every this percent (section 26).
pub const SCALE_STEP_PERCENT: u32 = 5;
/// Sides of the encoder are multiples of this (section 26).
pub const SIDE_ALIGN: u16 = 16;

// Part 5: Appendix F.

/// T never sends this epoch: the session closes (section 30.1).
pub const CONTROL_EPOCH_MAX: u16 = 65_535;
/// In state 1, no valid record of R for this long: 6 (section 30.4).
pub const CONTROL_SILENCE_MS: u64 = 500;
/// In state 1, an age of the echo above this: 6 (section 30.4).
pub const CONTROL_ECHO_MAX_MS: u64 = 500;
/// From 6, resume on a PONG with a round trip up to this (section 30.4).
pub const CONTROL_RESUME_RTT_MS: u64 = 150;
/// In 6 for this long: 9 (section 30.4, boot clock).
pub const CONTROL_SUSPEND_MAX_MS: u64 = 30_000;
/// T ignores a request within this of its last answer (section 30.6).
pub const CONTROL_REQUEST_GAP_MS: u64 = 2000;
/// R asks again at least this long after the answer (section 30.6).
pub const CONTROL_REQUEST_GAP_R_MS: u64 = 2100;
/// A question without an answer for this long is a no (section 31.1).
pub const CONTROL_QUESTION_MS: u64 = 30_000;
/// The window of the system accepted within this of the yes (section 31.1).
pub const CONTROL_WINDOW_MS: u64 = 30_000;
/// Yes works only this long after the question appears (section 31.2).
pub const CONTROL_YES_DELAY_MS: u64 = 1000;
/// Wrong codes that count as a no (section 31.2).
pub const CONTROL_CODE_TRIES: u8 = 3;
/// The code of the request is modulo this (section 31.2).
pub const CONTROL_CODE_MOD: u32 = 1000;
/// The automatic no after a no (section 31.4).
pub const CONTROL_PAUSE_MS: u64 = 60_000;
/// Noes of control of a pair that give the longer pause (section 31.4).
pub const CONTROL_NOS: usize = 3;
/// Within this (section 31.4).
pub const CONTROL_NOS_WINDOW_MS: u64 = 600_000;
/// The automatic no after the third (section 31.4).
pub const CONTROL_NOS_PAUSE_MS: u64 = 600_000;
/// At this no in one hour, the proposal to lower the permission (section 31.4).
pub const CONTROL_NOS_HOUR: usize = 6;
/// A grant without commands for this long: 4 (section 32.1).
pub const CONTROL_IDLE_MS: u64 = 600_000;
/// A grant ends this long after the yes: 4 (section 32.1), with the limit
/// of the pair at its default (byte 790 at 0, section 6.5).
pub const CONTROL_MAX_MS: u64 = 1_800_000;
/// The limit of byte 790 at 1, ms (section 32.1).
pub const CONTROL_LIMIT_1_MS: u64 = 3_600_000;
/// The limit of byte 790 at 2, ms (section 32.1).
pub const CONTROL_LIMIT_2_MS: u64 = 14_400_000;
/// The limit of byte 790 at 3, ms (section 32.1); at 4 there is none.
pub const CONTROL_LIMIT_3_MS: u64 = 28_800_000;
/// The limits of byte 790 from 0 to 3, ms.
pub const CONTROL_LIMIT_MS: [u64; 4] = [
    CONTROL_MAX_MS,
    CONTROL_LIMIT_1_MS,
    CONTROL_LIMIT_2_MS,
    CONTROL_LIMIT_3_MS,
];
/// The device is in use while its last physical input is younger than this
/// (section 28.1).
pub const CONTROL_IN_USE_MS: u64 = 300_000;
/// The largest step of `MOUSE_REL`, either sign (section 33.1).
pub const MOUSE_REL_MAX: i16 = 4096;
/// The largest SCROLL, either sign (section 33.1).
pub const SCROLL_MAX: i16 = 1920;
/// The highest button (section 33.1).
pub const BUTTON_MAX: u8 = 5;
/// Keys pressed together at most (section 33.5).
pub const KEYS_DOWN_MAX: usize = 16;
/// Bytes of a whole text at most (section 33.6).
pub const TEXT_MAX: usize = 4096;
/// A text costs ceil(L / this) tokens (section 33.9).
pub const TEXT_BYTES_PER_TOKEN: usize = 4;
/// The bucket of T (section 33.9).
pub const T_TOKENS: u16 = 2048;
/// Added at every valid record of R (section 33.9).
pub const T_TOKENS_PER_RECORD: u16 = 10;
/// The bucket of R (section 33.9).
pub const R_TOKENS: u16 = 1024;
/// Added at every record that R sends (section 33.9).
pub const R_TOKENS_PER_RECORD: u16 = 8;
/// In state 1, a frame shown this much older than the newest: RECOVER 1
/// (section 35).
pub const VIDEO_BEHIND_MS: u64 = 300;
/// Behind by more than this: commands paused (section 35).
pub const VIDEO_BEHIND_PAUSE_MS: u64 = 500;
/// No complete frame for this long: commands paused (section 35).
pub const VIDEO_STALL_MS: u64 = 500;
