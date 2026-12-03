// Comparison of the Rust mirrors of the WFAS v3 structures and constants
// with the tables that csrc/wfss_sys_layout.c computes from wfas.h. The
// order of the entries is the order of the C file.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

use alloc::vec::Vec;
use core::mem::{align_of, offset_of, size_of};

use crate::consts as c;
use crate::ffi::{
    wfas3_addr, wfas3_beacon, wfas3_config, wfas3_ext_info, wfas3_info, wfas3_out, wfas3_pair_req,
    wfas3_policy, wfas3_window_req,
};

macro_rules! s {
    ($t:ty) => {
        [size_of::<$t>(), align_of::<$t>()]
    };
}

#[allow(clippy::too_many_lines)]
fn rust_layout() -> Vec<usize> {
    let parts: [&[usize]; 18] = [
        &s!(wfas3_addr),
        &[offset_of!(wfas3_addr, ip), offset_of!(wfas3_addr, port)],
        &s!(wfas3_config),
        &[
            offset_of!(wfas3_config, flags),
            offset_of!(wfas3_config, codec),
            offset_of!(wfas3_config, channels),
            offset_of!(wfas3_config, bits),
            offset_of!(wfas3_config, sample_rate),
            offset_of!(wfas3_config, frame_samples),
            offset_of!(wfas3_config, payload_bytes),
            offset_of!(wfas3_config, latency_ms),
        ],
        &s!(wfas3_policy),
        &[
            offset_of!(wfas3_policy, busy),
            offset_of!(wfas3_policy, codec_mask),
            offset_of!(wfas3_policy, max_channels),
            offset_of!(wfas3_policy, suggest),
        ],
        &s!(wfas3_beacon),
        &[
            offset_of!(wfas3_beacon, addr),
            offset_of!(wfas3_beacon, used),
            offset_of!(wfas3_beacon, nonce),
            offset_of!(wfas3_beacon, name),
        ],
        &s!(wfas3_window_req),
        &[
            offset_of!(wfas3_window_req, kind),
            offset_of!(wfas3_window_req, name),
            offset_of!(wfas3_window_req, ask),
            offset_of!(wfas3_window_req, perms),
        ],
        &s!(wfas3_pair_req),
        &[
            offset_of!(wfas3_pair_req, kind),
            offset_of!(wfas3_pair_req, code),
            offset_of!(wfas3_pair_req, pin),
            offset_of!(wfas3_pair_req, beacon),
            offset_of!(wfas3_pair_req, name),
            offset_of!(wfas3_pair_req, flags),
            offset_of!(wfas3_pair_req, perms),
            offset_of!(wfas3_pair_req, replace),
        ],
        &s!(wfas3_out),
        &[
            offset_of!(wfas3_out, dgram),
            offset_of!(wfas3_out, len),
            offset_of!(wfas3_out, to),
            offset_of!(wfas3_out, broadcast),
            offset_of!(wfas3_out, events),
            offset_of!(wfas3_out, pair),
            offset_of!(wfas3_out, session),
            offset_of!(wfas3_out, status),
            offset_of!(wfas3_out, config),
            offset_of!(wfas3_out, stream_on),
            offset_of!(wfas3_out, addr),
            offset_of!(wfas3_out, stream),
            offset_of!(wfas3_out, epoch),
            offset_of!(wfas3_out, sample_pos),
            offset_of!(wfas3_out, capture_us),
            offset_of!(wfas3_out, playout_us),
            offset_of!(wfas3_out, audio_len),
            offset_of!(wfas3_out, audio),
            offset_of!(wfas3_out, code),
            offset_of!(wfas3_out, ask),
            offset_of!(wfas3_out, pflags),
            offset_of!(wfas3_out, name),
            offset_of!(wfas3_out, beacon),
            offset_of!(wfas3_out, held),
        ],
        &s!(wfas3_ext_info),
        &[
            offset_of!(wfas3_ext_info, s_pub),
            offset_of!(wfas3_ext_info, peer_pub),
            offset_of!(wfas3_ext_info, guest),
            offset_of!(wfas3_ext_info, suspect),
            offset_of!(wfas3_ext_info, perms),
        ],
        &s!(wfas3_info),
        &[
            offset_of!(wfas3_info, state),
            offset_of!(wfas3_info, pair),
            offset_of!(wfas3_info, initiator),
            offset_of!(wfas3_info, source),
            offset_of!(wfas3_info, microphone),
            offset_of!(wfas3_info, synchronised),
            offset_of!(wfas3_info, addr),
            offset_of!(wfas3_info, tx_exists),
            offset_of!(wfas3_info, tx_on),
            offset_of!(wfas3_info, tx_started),
            offset_of!(wfas3_info, tx_epoch),
            offset_of!(wfas3_info, tx_config),
            offset_of!(wfas3_info, peer_received),
            offset_of!(wfas3_info, peer_lost),
            offset_of!(wfas3_info, peer_jitter_us),
            offset_of!(wfas3_info, peer_buffer_ms),
            offset_of!(wfas3_info, rx_exists),
            offset_of!(wfas3_info, rx_on),
            offset_of!(wfas3_info, rx_wanted),
            offset_of!(wfas3_info, rx_epoch),
            offset_of!(wfas3_info, rx_config),
            offset_of!(wfas3_info, rx_received),
            offset_of!(wfas3_info, rx_lost),
            offset_of!(wfas3_info, rx_jitter_us),
            offset_of!(wfas3_info, time_valid),
            offset_of!(wfas3_info, offset_us),
            offset_of!(wfas3_info, delay_ms),
            offset_of!(wfas3_info, rekeys),
            offset_of!(wfas3_info, rekeying),
            offset_of!(wfas3_info, path_check),
            offset_of!(wfas3_info, silent),
            offset_of!(wfas3_info, silence_ms),
        ],
    ];
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn z(x: usize) -> u64 {
    u64::try_from(x).unwrap_or(u64::MAX)
}

fn rust_consts() -> [u64; 64] {
    [
        u64::from(c::PROTOCOL_VERSION),
        z(c::MAX_DATAGRAM),
        z(c::MAX_AUDIO_PAYLOAD),
        u64::from(c::MAX_PAIRS),
        u64::from(c::MAX_SESSIONS),
        u64::from(c::NONE),
        z(c::SEED_LEN),
        z(c::ENTROPY_LEN),
        z(c::DEVICE_RECORD_LEN),
        z(c::PAIR_RECORD_LEN),
        z(c::LABEL_RECORD_LEN),
        z(c::CODE_LEN),
        z(c::CODE_TEXT_LEN),
        z(c::CODE_QR_LEN),
        z(c::PIN_LEN),
        z(c::NAME_LEN),
        z(c::NAME_TEXT_LEN),
        u64::from(c::OK),
        u64::from(c::E_ARG),
        u64::from(c::E_DROP),
        u64::from(c::E_AUTH),
        u64::from(c::E_ENTROPY),
        u64::from(c::E_SELFTEST),
        u64::from(c::E_STATE),
        u64::from(c::E_FULL),
        u64::from(c::E_PERM),
        u64::from(c::EV_STORE_PAIR),
        u64::from(c::EV_STORE_DEVICE),
        u64::from(c::EV_SESSION_UP),
        u64::from(c::EV_SESSION_DOWN),
        u64::from(c::EV_SUSPECT),
        u64::from(c::EV_ATTEMPT_FAILED),
        u64::from(c::EV_REFUSED),
        u64::from(c::EV_ATTEMPT_YIELDED),
        u64::from(c::EV_AUDIO),
        u64::from(c::EV_STREAM_START),
        u64::from(c::EV_STREAM_STOP),
        u64::from(c::EV_STREAM_PARAMS),
        u64::from(c::EV_PEER_SILENT),
        u64::from(c::EV_PEER_BACK),
        u64::from(c::EV_PAIR_ERASED),
        u64::from(c::EV_FORGET_ASKED),
        u64::from(c::EV_REKEYED),
        u64::from(c::EV_PATH_CHANGED),
        u64::from(c::EV_FOUND),
        u64::from(c::EV_NOT_FOUND),
        u64::from(c::EV_BEACON),
        u64::from(c::EV_PAIR_ASK),
        u64::from(c::EV_PAIR_CODE),
        u64::from(c::EV_PAIRED),
        u64::from(c::EV_PAIR_FAILED),
        u64::from(c::EV_PAIR_RACE),
        u64::from(c::EV_WINDOW_CLOSED),
        u64::from(c::EV_GROUP_JOIN),
        u64::from(c::EV_GROUP_LEAVE),
        u64::from(c::EV_ENTRY_KEYS),
        u64::from(c::PERM_RECEIVE),
        u64::from(c::PERM_MICROPHONE),
        u64::from(c::EXT_HANDSHAKE),
        u64::from(c::EXT_OPEN),
        u64::from(c::EXT_CLOSED),
        z(c::MLKEM_PK),
        z(c::MLKEM_SK),
        z(c::MLKEM_CT),
    ]
}

/// The C side of the comparison, read from the tables of the C file.
pub(crate) struct CTables<'a> {
    pub(crate) layout: &'a [usize],
    pub(crate) consts: &'a [u64],
    pub(crate) device_size: usize,
    pub(crate) device_align: usize,
}

/// True if every size, alignment, offset and constant mirrored in Rust is
/// the one of the C header, and the device fits the alignment `Device`
/// reserves.
pub(crate) fn matches(t: &CTables<'_>) -> bool {
    let rl = rust_layout();
    let rc = rust_consts();
    let device_ok = t.device_size > 0
        && t.device_align > 0
        && t.device_align <= crate::device::DEVICE_ALIGN
        && t.device_size.is_multiple_of(t.device_align);
    t.layout == rl.as_slice() && t.consts == rc.as_slice() && device_ok
}
