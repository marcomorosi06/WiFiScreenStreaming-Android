/* -----------------------------------------------------------------------------
 * wfas3-sys - layout of the WFAS v3 structures that the Rust side mirrors.
 *
 * No code: only tables of sizes, alignments, offsets and constants, read by
 * the Rust side at start (wfas3_sys::selftest) and compared with its own.
 * A difference makes the self-test fail, so the library is not used with a
 * header it does not match. The order of the entries is the order of
 * src/layout.rs.
 *
 * SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).
 * ------------------------------------------------------------------------- */
#include <stddef.h>
#include <stdint.h>
#include "wfas.h"
#include "wfas_tp.h"

extern const size_t wfss_sys_layout[];
extern const size_t wfss_sys_layout_len;
extern const uint64_t wfss_sys_consts[];
extern const size_t wfss_sys_consts_len;
extern const size_t wfss_sys_device_size;
extern const size_t wfss_sys_device_align;

#define S(t) sizeof(t), _Alignof(t)
#define O(t, f) offsetof(t, f)

const size_t wfss_sys_layout[] = {
    S(wfas3_addr), O(wfas3_addr, ip), O(wfas3_addr, port),
    S(wfas3_config), O(wfas3_config, flags), O(wfas3_config, codec), O(wfas3_config, channels),
    O(wfas3_config, bits), O(wfas3_config, sample_rate), O(wfas3_config, frame_samples),
    O(wfas3_config, payload_bytes), O(wfas3_config, latency_ms),
    S(wfas3_policy), O(wfas3_policy, busy), O(wfas3_policy, codec_mask),
    O(wfas3_policy, max_channels), O(wfas3_policy, suggest),
    S(wfas3_beacon), O(wfas3_beacon, addr), O(wfas3_beacon, used), O(wfas3_beacon, nonce),
    O(wfas3_beacon, name),
    S(wfas3_window_req), O(wfas3_window_req, kind), O(wfas3_window_req, name),
    O(wfas3_window_req, ask), O(wfas3_window_req, perms),
    S(wfas3_pair_req), O(wfas3_pair_req, kind), O(wfas3_pair_req, code), O(wfas3_pair_req, pin),
    O(wfas3_pair_req, beacon), O(wfas3_pair_req, name), O(wfas3_pair_req, flags),
    O(wfas3_pair_req, perms), O(wfas3_pair_req, replace),
    S(wfas3_out), O(wfas3_out, dgram), O(wfas3_out, len), O(wfas3_out, to),
    O(wfas3_out, broadcast), O(wfas3_out, events), O(wfas3_out, pair), O(wfas3_out, session),
    O(wfas3_out, status), O(wfas3_out, config), O(wfas3_out, stream_on), O(wfas3_out, addr),
    O(wfas3_out, stream), O(wfas3_out, epoch), O(wfas3_out, sample_pos),
    O(wfas3_out, capture_us), O(wfas3_out, playout_us), O(wfas3_out, audio_len),
    O(wfas3_out, audio), O(wfas3_out, code), O(wfas3_out, ask), O(wfas3_out, pflags),
    O(wfas3_out, name), O(wfas3_out, beacon), O(wfas3_out, held),
    S(wfas3_ext_info), O(wfas3_ext_info, s_pub), O(wfas3_ext_info, peer_pub),
    O(wfas3_ext_info, guest), O(wfas3_ext_info, suspect), O(wfas3_ext_info, perms),
    S(wfas3_info), O(wfas3_info, state), O(wfas3_info, pair), O(wfas3_info, initiator),
    O(wfas3_info, source), O(wfas3_info, microphone), O(wfas3_info, synchronised),
    O(wfas3_info, addr), O(wfas3_info, tx_exists), O(wfas3_info, tx_on),
    O(wfas3_info, tx_started), O(wfas3_info, tx_epoch), O(wfas3_info, tx_config),
    O(wfas3_info, peer_received), O(wfas3_info, peer_lost), O(wfas3_info, peer_jitter_us),
    O(wfas3_info, peer_buffer_ms), O(wfas3_info, rx_exists), O(wfas3_info, rx_on),
    O(wfas3_info, rx_wanted), O(wfas3_info, rx_epoch), O(wfas3_info, rx_config),
    O(wfas3_info, rx_received), O(wfas3_info, rx_lost), O(wfas3_info, rx_jitter_us),
    O(wfas3_info, time_valid), O(wfas3_info, offset_us), O(wfas3_info, delay_ms),
    O(wfas3_info, rekeys), O(wfas3_info, rekeying), O(wfas3_info, path_check),
    O(wfas3_info, silent), O(wfas3_info, silence_ms),
};
const size_t wfss_sys_layout_len = sizeof(wfss_sys_layout) / sizeof(wfss_sys_layout[0]);

const uint64_t wfss_sys_consts[] = {
    WFAS3_PROTOCOL_VERSION, WFAS3_MAX_DATAGRAM, WFAS3_MAX_AUDIO_PAYLOAD, WFAS3_MAX_PAIRS,
    WFAS3_MAX_SESSIONS, WFAS3_NONE, WFAS3_SEED_LEN, WFAS3_ENTROPY_LEN,
    WFAS3_DEVICE_RECORD_LEN, WFAS3_PAIR_RECORD_LEN, WFAS3_LABEL_RECORD_LEN, WFAS3_CODE_LEN,
    WFAS3_CODE_TEXT_LEN, WFAS3_CODE_QR_LEN, WFAS3_PIN_LEN, WFAS3_NAME_LEN,
    WFAS3_NAME_TEXT_LEN,
    WFAS3_OK, WFAS3_E_ARG, WFAS3_E_DROP, WFAS3_E_AUTH, WFAS3_E_ENTROPY, WFAS3_E_SELFTEST,
    WFAS3_E_STATE, WFAS3_E_FULL, WFAS3_E_PERM,
    WFAS3_EV_STORE_PAIR, WFAS3_EV_STORE_DEVICE, WFAS3_EV_SESSION_UP, WFAS3_EV_SESSION_DOWN,
    WFAS3_EV_SUSPECT, WFAS3_EV_ATTEMPT_FAILED, WFAS3_EV_REFUSED, WFAS3_EV_ATTEMPT_YIELDED,
    WFAS3_EV_AUDIO, WFAS3_EV_STREAM_START, WFAS3_EV_STREAM_STOP, WFAS3_EV_STREAM_PARAMS,
    WFAS3_EV_PEER_SILENT, WFAS3_EV_PEER_BACK, WFAS3_EV_PAIR_ERASED, WFAS3_EV_FORGET_ASKED,
    WFAS3_EV_REKEYED, WFAS3_EV_PATH_CHANGED, WFAS3_EV_FOUND, WFAS3_EV_NOT_FOUND,
    WFAS3_EV_BEACON, WFAS3_EV_PAIR_ASK, WFAS3_EV_PAIR_CODE, WFAS3_EV_PAIRED,
    WFAS3_EV_PAIR_FAILED, WFAS3_EV_PAIR_RACE, WFAS3_EV_WINDOW_CLOSED, WFAS3_EV_GROUP_JOIN,
    WFAS3_EV_GROUP_LEAVE, WFAS3_EV_ENTRY_KEYS,
    WFAS3_PERM_RECEIVE, WFAS3_PERM_MICROPHONE,
    WFAS3_EXT_HANDSHAKE, WFAS3_EXT_OPEN, WFAS3_EXT_CLOSED,
    WFAS_TP_MLKEM_PK, WFAS_TP_MLKEM_SK, WFAS_TP_MLKEM_CT,
};
const size_t wfss_sys_consts_len = sizeof(wfss_sys_consts) / sizeof(wfss_sys_consts[0]);

const size_t wfss_sys_device_size = sizeof(wfas3_device);
const size_t wfss_sys_device_align = _Alignof(wfas3_device);
