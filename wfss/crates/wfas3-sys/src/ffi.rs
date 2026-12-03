// Raw declarations of the WFAS v3 C library (draft 8, wfas.h and wfas_tp.h)
// and of the layout tables of csrc/wfss_sys_layout.c. Nothing here is safe to
// call directly: the safe wrappers are in lib.rs, tp.rs and device.rs.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(non_camel_case_types)]
#![allow(missing_docs)]
#![allow(unreachable_pub)]

/// The status every C function returns (`wfas3_status`, a C enum: an `int`
/// with the values 0 to 8).
pub type wfas3_status = u32;

/// Opaque device of the C library. Only a pointer to it crosses the
/// boundary; its memory is reserved by `Device` with the size and alignment
/// that the C side exports.
#[repr(C)]
pub struct wfas3_device {
    _private: [u8; 0],
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct wfas3_addr {
    pub ip: [u8; 16],
    pub port: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct wfas3_config {
    pub flags: u8,
    pub codec: u8,
    pub channels: u8,
    pub bits: u8,
    pub sample_rate: u32,
    pub frame_samples: u16,
    pub payload_bytes: u16,
    pub latency_ms: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct wfas3_policy {
    pub busy: u32,
    pub codec_mask: u32,
    pub max_channels: u32,
    pub suggest: wfas3_config,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct wfas3_beacon {
    pub addr: wfas3_addr,
    pub used: u32,
    pub nonce: [u8; 16],
    pub name: [u8; 32],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct wfas3_window_req {
    pub kind: u32,
    pub name: [u8; 32],
    pub ask: u32,
    pub perms: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct wfas3_pair_req {
    pub kind: u32,
    pub code: [u8; 32],
    pub pin: [u8; 8],
    pub beacon: wfas3_beacon,
    pub name: [u8; 32],
    pub flags: u32,
    pub perms: u32,
    pub replace: u32,
}

#[repr(C)]
pub struct wfas3_out {
    pub dgram: [u8; 1400],
    pub len: usize,
    pub to: wfas3_addr,
    pub broadcast: u32,
    pub events: u32,
    pub pair: u32,
    pub session: u32,
    pub status: u32,
    pub config: wfas3_config,
    pub stream_on: u32,
    pub addr: wfas3_addr,
    pub stream: u32,
    pub epoch: u32,
    pub sample_pos: u64,
    pub capture_us: u64,
    pub playout_us: u64,
    pub audio_len: usize,
    pub audio: [u8; 1344],
    pub code: u32,
    pub ask: u32,
    pub pflags: u32,
    pub name: [u8; 32],
    pub beacon: wfas3_beacon,
    pub held: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct wfas3_ext_info {
    pub s_pub: [u8; 32],
    pub peer_pub: [u8; 32],
    pub guest: u32,
    pub suspect: u32,
    pub perms: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct wfas3_info {
    pub state: u32,
    pub pair: u32,
    pub initiator: u32,
    pub source: u32,
    pub microphone: u32,
    pub synchronised: u32,
    pub addr: wfas3_addr,
    pub tx_exists: u32,
    pub tx_on: u32,
    pub tx_started: u32,
    pub tx_epoch: u32,
    pub tx_config: wfas3_config,
    pub peer_received: u32,
    pub peer_lost: u32,
    pub peer_jitter_us: u32,
    pub peer_buffer_ms: u32,
    pub rx_exists: u32,
    pub rx_on: u32,
    pub rx_wanted: u32,
    pub rx_epoch: u32,
    pub rx_config: wfas3_config,
    pub rx_received: u32,
    pub rx_lost: u32,
    pub rx_jitter_us: u32,
    pub time_valid: u32,
    pub offset_us: i64,
    pub delay_ms: u32,
    pub rekeys: u32,
    pub rekeying: u32,
    pub path_check: u32,
    pub silent: u32,
    pub silence_ms: u64,
}

// SAFETY (of the whole block): these are the declarations of wfas.h and
// wfas_tp.h of WFAS v3 draft 8 and of csrc/wfss_sys_layout.c, with the C
// types mapped as uint8_t -> u8, uint16_t -> u16, uint32_t -> u32,
// uint64_t -> u64, size_t -> usize, int64_t -> i64, the enum -> u32 (an int
// of 4 bytes with values 0 to 8 on every supported target) and pointers to
// pointers. The structures are checked against the C layout at run time
// (layout.rs) before the library is used.
unsafe extern "C" {
    pub static wfss_sys_layout: [usize; 0];
    pub static wfss_sys_layout_len: usize;
    pub static wfss_sys_consts: [u64; 0];
    pub static wfss_sys_consts_len: usize;
    pub static wfss_sys_device_size: usize;
    pub static wfss_sys_device_align: usize;

    // wfas_tp.h
    pub fn wfas_tp_sha256(out: *mut u8, input: *const u8, len: u32);
    pub fn wfas_tp_hmac_sha256(
        out: *mut u8,
        key: *const u8,
        key_len: u32,
        msg: *const u8,
        msg_len: u32,
    );
    pub fn wfas_tp_hkdf_extract(
        prk: *mut u8,
        salt: *const u8,
        salt_len: u32,
        ikm: *const u8,
        ikm_len: u32,
    );
    pub fn wfas_tp_hkdf_expand(
        okm: *mut u8,
        okm_len: u32,
        prk: *const u8,
        info: *const u8,
        info_len: u32,
    );
    pub fn wfas_tp_x25519_public(public: *mut u8, private: *const u8);
    pub fn wfas_tp_x25519(out: *mut u8, private: *const u8, public: *const u8) -> u32;
    pub fn wfas_tp_aead_seal(
        ct: *mut u8,
        tag: *mut u8,
        pt: *const u8,
        len: u32,
        ad: *const u8,
        ad_len: u32,
        key: *const u8,
        nonce: *const u8,
    );
    pub fn wfas_tp_aead_open(
        pt: *mut u8,
        ct: *const u8,
        len: u32,
        ad: *const u8,
        ad_len: u32,
        key: *const u8,
        nonce: *const u8,
        tag: *const u8,
    ) -> u32;
    pub fn wfas_tp_mlkem768_keygen(pk: *mut u8, sk: *mut u8, rnd: *const u8);
    pub fn wfas_tp_mlkem768_check_pk(pk: *const u8) -> u32;
    pub fn wfas_tp_mlkem768_encaps(ct: *mut u8, ss: *mut u8, pk: *const u8, rnd: *const u8);
    pub fn wfas_tp_mlkem768_decaps(ss: *mut u8, ct: *const u8, sk: *const u8);

    // wfas.h
    pub fn wfas3_classify(dgram: *const u8, len: usize, kind: *mut u8) -> wfas3_status;
    pub fn wfas3_selftest() -> wfas3_status;
    pub fn wfas3_device_init(
        dev: *mut wfas3_device,
        seed: *const u8,
        record: *mut u8,
        record_valid: u32,
        now_us: u64,
    ) -> wfas3_status;
    pub fn wfas3_device_export(dev: *const wfas3_device, record: *mut u8) -> wfas3_status;
    pub fn wfas3_add_entropy(dev: *mut wfas3_device, entropy: *const u8) -> wfas3_status;
    pub fn wfas3_set_time(dev: *mut wfas3_device, now_us: u64) -> wfas3_status;
    pub fn wfas3_next_deadline(dev: *const wfas3_device) -> u64;
    pub fn wfas3_set_policy(dev: *mut wfas3_device, policy: *const wfas3_policy) -> wfas3_status;
    pub fn wfas3_pair_import(dev: *mut wfas3_device, pair: u32, record: *const u8) -> wfas3_status;
    pub fn wfas3_pair_export(dev: *const wfas3_device, pair: u32, record: *mut u8) -> wfas3_status;
    pub fn wfas3_pair_remove(
        dev: *mut wfas3_device,
        pair: u32,
        out: *mut wfas3_out,
    ) -> wfas3_status;
    pub fn wfas3_find(
        dev: *mut wfas3_device,
        pair: u32,
        on: u32,
        out: *mut wfas3_out,
    ) -> wfas3_status;
    pub fn wfas3_connect(
        dev: *mut wfas3_device,
        pair: u32,
        to: *const wfas3_addr,
        config: *const wfas3_config,
        out: *mut wfas3_out,
    ) -> wfas3_status;
    pub fn wfas3_poll(dev: *mut wfas3_device, out: *mut wfas3_out) -> wfas3_status;
    pub fn wfas3_receive(
        dev: *mut wfas3_device,
        dgram: *const u8,
        len: usize,
        from: *const wfas3_addr,
        out: *mut wfas3_out,
    ) -> wfas3_status;
    pub fn wfas3_send_audio(
        dev: *mut wfas3_device,
        session: u32,
        sample_pos: u64,
        capture_us: u64,
        data: *const u8,
        len: usize,
        out: *mut wfas3_out,
    ) -> wfas3_status;
    pub fn wfas3_stream_want(dev: *mut wfas3_device, session: u32, want: u32) -> wfas3_status;
    pub fn wfas3_stream_params(
        dev: *mut wfas3_device,
        session: u32,
        config: *const wfas3_config,
    ) -> wfas3_status;
    pub fn wfas3_mic_off(dev: *mut wfas3_device, session: u32) -> wfas3_status;
    pub fn wfas3_audio_late(dev: *mut wfas3_device, session: u32, late_us: u64) -> wfas3_status;
    pub fn wfas3_set_buffer_ms(dev: *mut wfas3_device, session: u32, ms: u32) -> wfas3_status;
    pub fn wfas3_session_close(
        dev: *mut wfas3_device,
        session: u32,
        reason: u32,
        out: *mut wfas3_out,
    ) -> wfas3_status;
    pub fn wfas3_session_info(
        dev: *const wfas3_device,
        session: u32,
        info: *mut wfas3_info,
    ) -> wfas3_status;
    pub fn wfas3_code_format(code: *const u8, qr: u32, text: *mut u8, cap: usize) -> wfas3_status;
    pub fn wfas3_code_parse(text: *const u8, len: usize, code: *mut u8) -> wfas3_status;
    pub fn wfas3_name_clean(name: *const u8, text: *mut u8);
    pub fn wfas3_label_create(dev: *mut wfas3_device, record: *mut u8) -> wfas3_status;
    pub fn wfas3_label_load(dev: *mut wfas3_device, record: *const u8) -> wfas3_status;
    pub fn wfas3_label_code(dev: *const wfas3_device, code: *mut u8) -> wfas3_status;
    pub fn wfas3_window_open(
        dev: *mut wfas3_device,
        req: *const wfas3_window_req,
        code: *mut u8,
        out: *mut wfas3_out,
    ) -> wfas3_status;
    pub fn wfas3_window_close(dev: *mut wfas3_device, out: *mut wfas3_out) -> wfas3_status;
    pub fn wfas3_pair_answer(
        dev: *mut wfas3_device,
        ask: u32,
        yes: u32,
        perms: u32,
        guest: u32,
        out: *mut wfas3_out,
    ) -> wfas3_status;
    pub fn wfas3_window_failed(dev: *const wfas3_device) -> u32;
    pub fn wfas3_beacons(dev: *mut wfas3_device, on: u32) -> wfas3_status;
    pub fn wfas3_pair_start(
        dev: *mut wfas3_device,
        req: *const wfas3_pair_req,
        out: *mut wfas3_out,
    ) -> wfas3_status;
    pub fn wfas3_pair_confirm(
        dev: *mut wfas3_device,
        yes: u32,
        out: *mut wfas3_out,
    ) -> wfas3_status;
    pub fn wfas3_pair_cancel(dev: *mut wfas3_device) -> wfas3_status;
    pub fn wfas3_group_open(
        dev: *mut wfas3_device,
        config: *const wfas3_config,
        group: *const wfas3_addr,
    ) -> wfas3_status;
    pub fn wfas3_group_close(dev: *mut wfas3_device) -> wfas3_status;
    pub fn wfas3_group_send(
        dev: *mut wfas3_device,
        sample_pos: u64,
        capture_us: u64,
        data: *const u8,
        len: usize,
        out: *mut wfas3_out,
    ) -> wfas3_status;
    pub fn wfas3_group_members(dev: *const wfas3_device) -> u32;
    pub fn wfas3_store_async(dev: *mut wfas3_device, on: u32) -> wfas3_status;
    pub fn wfas3_store_done(dev: *mut wfas3_device, ok: u32, out: *mut wfas3_out) -> wfas3_status;
    pub fn wfas3_ext_derive(
        dev: *const wfas3_device,
        pair: u32,
        label: *const u8,
        label_len: usize,
        ctx: *const u8,
        ctx_len: usize,
        key: *mut u8,
    ) -> wfas3_status;
    pub fn wfas3_ext_dh(
        dev: *const wfas3_device,
        pair: u32,
        point: *const u8,
        point2: *const u8,
        out: *mut u8,
        out2: *mut u8,
    ) -> wfas3_status;
    pub fn wfas3_ext_pair_info(
        dev: *const wfas3_device,
        pair: u32,
        info: *mut wfas3_ext_info,
    ) -> wfas3_status;
    pub fn wfas3_ext_mac1_in(
        dev: *const wfas3_device,
        index: u32,
        key: *mut u8,
        pairs: *mut u64,
    ) -> wfas3_status;
    pub fn wfas3_ext_mac1_out(dev: *const wfas3_device, pair: u32, key: *mut u8) -> wfas3_status;
    pub fn wfas3_ext_suspect(
        dev: *mut wfas3_device,
        pair: u32,
        out: *mut wfas3_out,
    ) -> wfas3_status;
    pub fn wfas3_ext_session(
        dev: *mut wfas3_device,
        pair: u32,
        what: u32,
        out: *mut wfas3_out,
    ) -> wfas3_status;
    pub fn wfas3_ext_entry_key_in(
        dev: *mut wfas3_device,
        pair: u32,
        key: *const u8,
        out: *mut wfas3_out,
    ) -> wfas3_status;
    pub fn wfas3_ext_entry_ack_in(
        dev: *mut wfas3_device,
        pair: u32,
        hash: *const u8,
        out: *mut wfas3_out,
    ) -> wfas3_status;
    pub fn wfas3_ext_forget_in(
        dev: *mut wfas3_device,
        pair: u32,
        out: *mut wfas3_out,
    ) -> wfas3_status;
    pub fn wfas3_ext_entry_key_out(
        dev: *const wfas3_device,
        pair: u32,
        key: *mut u8,
        hash: *mut u8,
        due: *mut u32,
    ) -> wfas3_status;
}
