// Safe wrappers of the device functions of WFAS v3 (wfas.h): the memory of
// the device, the output structure, and one method per C function with
// fixed-size arrays and checked lengths. No logic: what to call when is the
// caller's (WFSS, and the platform layer for the WFAS v3 sessions).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The WFAS v3 device and its calls.

use alloc::boxed::Box;
use alloc::vec;
use core::cell::Cell;
use core::marker::PhantomData;
use core::ptr;

use zeroize::Zeroize;

use crate::consts::{
    CODE_LEN, CODE_QR_LEN, CODE_TEXT_LEN, DEVICE_RECORD_LEN, ENTROPY_LEN, LABEL_RECORD_LEN,
    MAX_AUDIO_PAYLOAD, MAX_DATAGRAM, NAME_LEN, NAME_TEXT_LEN, PAIR_RECORD_LEN, PIN_LEN, SEED_LEN,
};
use crate::ffi;
use crate::{Error, check, selftest_passed};

/// Alignment of the memory reserved for a device; the self-test refuses a
/// C device that needs more.
pub const DEVICE_ALIGN: usize = 16;

/// An address: IPv6, or IPv4-mapped (`::ffff:a.b.c.d`), and a port.
pub type Addr = ffi::wfas3_addr;
/// An audio configuration of WFAS v3.
pub type Config = ffi::wfas3_config;
/// What the device accepts when it answers a WFAS v3 handshake.
pub type Policy = ffi::wfas3_policy;
/// A PIN-mode pairing beacon.
pub type Beacon = ffi::wfas3_beacon;
/// A pairing window request.
pub type WindowReq = ffi::wfas3_window_req;
/// What another protocol may read of a pair (section 19 of WFAS v3).
pub type ExtInfo = ffi::wfas3_ext_info;
/// State of a WFAS v3 session, for display.
pub type Info = ffi::wfas3_info;

#[repr(C, align(16))]
#[derive(Clone)]
struct Chunk([u8; 16]);

/// A WFAS v3 device. Its memory holds the private keys of every pair: it is
/// erased when the device is dropped. The library is not thread safe: a
/// device may move between threads but is never shared (`!Sync`).
pub struct Device {
    mem: Box<[Chunk]>,
    _not_sync: PhantomData<Cell<()>>,
}

/// A pairing request of a client. It holds the code or the PIN: it is
/// erased when dropped.
pub struct PairReq(pub ffi::wfas3_pair_req);

impl Drop for PairReq {
    fn drop(&mut self) {
        self.0.code.zeroize();
        self.0.pin.zeroize();
        self.0.name.zeroize();
    }
}

/// The output of a call: a datagram to send, events and their data. It may
/// hold decrypted audio and keys in transit: it is erased when dropped and
/// by `clear`.
pub struct Out(ffi::wfas3_out);

impl Default for Out {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for Out {
    fn drop(&mut self) {
        self.clear();
    }
}

impl Out {
    /// An empty output.
    #[must_use]
    pub fn new() -> Self {
        let beacon = ffi::wfas3_beacon {
            addr: Addr::default(),
            used: 0,
            nonce: [0; 16],
            name: [0; 32],
        };
        Self(ffi::wfas3_out {
            dgram: [0; MAX_DATAGRAM],
            len: 0,
            to: Addr::default(),
            broadcast: 0,
            events: 0,
            pair: 0,
            session: 0,
            status: 0,
            config: Config::default(),
            stream_on: 0,
            addr: Addr::default(),
            stream: 0,
            epoch: 0,
            sample_pos: 0,
            capture_us: 0,
            playout_us: 0,
            audio_len: 0,
            audio: [0; MAX_AUDIO_PAYLOAD],
            code: 0,
            ask: 0,
            pflags: 0,
            name: [0; 32],
            beacon,
            held: 0,
        })
    }

    /// Erase every field.
    pub fn clear(&mut self) {
        let o = &mut self.0;
        o.dgram.zeroize();
        o.len.zeroize();
        o.to.ip.zeroize();
        o.to.port.zeroize();
        o.broadcast.zeroize();
        o.events.zeroize();
        o.pair.zeroize();
        o.session.zeroize();
        o.status.zeroize();
        o.config = Config::default();
        o.stream_on.zeroize();
        o.addr.ip.zeroize();
        o.addr.port.zeroize();
        o.stream.zeroize();
        o.epoch.zeroize();
        o.sample_pos.zeroize();
        o.capture_us.zeroize();
        o.playout_us.zeroize();
        o.audio_len.zeroize();
        o.audio.zeroize();
        o.code.zeroize();
        o.ask.zeroize();
        o.pflags.zeroize();
        o.name.zeroize();
        o.beacon.addr.ip.zeroize();
        o.beacon.addr.port.zeroize();
        o.beacon.used.zeroize();
        o.beacon.nonce.zeroize();
        o.beacon.name.zeroize();
        o.held.zeroize();
    }

    fn raw(&mut self) -> *mut ffi::wfas3_out {
        ptr::from_mut(&mut self.0)
    }

    /// The datagram to send (empty: none).
    #[must_use]
    pub fn datagram(&self) -> &[u8] {
        self.0.dgram.get(..self.0.len).unwrap_or(&[])
    }
    /// Where the datagram goes.
    #[must_use]
    pub fn to(&self) -> Addr {
        self.0.to
    }
    /// The datagram goes to the local broadcast address.
    #[must_use]
    pub fn broadcast(&self) -> bool {
        self.0.broadcast != 0
    }
    /// The events (`EV_*`).
    #[must_use]
    pub fn events(&self) -> u32 {
        self.0.events
    }
    /// The pair the events refer to, or `NONE`.
    #[must_use]
    pub fn pair(&self) -> u32 {
        self.0.pair
    }
    /// The session the events refer to, or `NONE`.
    #[must_use]
    pub fn session(&self) -> u32 {
        self.0.session
    }
    /// The status of `EV_REFUSED` or `EV_SESSION_DOWN`.
    #[must_use]
    pub fn status(&self) -> u32 {
        self.0.status
    }
    /// The configuration of `EV_SESSION_UP`, `EV_REFUSED`, `EV_STREAM_PARAMS`.
    #[must_use]
    pub fn config(&self) -> Config {
        self.0.config
    }
    /// With `EV_STREAM_PARAMS`: the stream is on.
    #[must_use]
    pub fn stream_on(&self) -> bool {
        self.0.stream_on != 0
    }
    /// The address of `EV_FOUND`, `EV_PAIRED`, `EV_PAIR_ASK`, `EV_GROUP_*`.
    #[must_use]
    pub fn addr(&self) -> Addr {
        self.0.addr
    }
    /// With `EV_AUDIO`: the stream, epoch and positions.
    #[must_use]
    pub fn audio_meta(&self) -> (u32, u32, u64, u64, u64) {
        (
            self.0.stream,
            self.0.epoch,
            self.0.sample_pos,
            self.0.capture_us,
            self.0.playout_us,
        )
    }
    /// With `EV_AUDIO`: the audio to play.
    #[must_use]
    pub fn audio(&self) -> &[u8] {
        self.0.audio.get(..self.0.audio_len).unwrap_or(&[])
    }
    /// With `EV_PAIR_ASK` and `EV_PAIR_CODE`: the 6-digit code.
    #[must_use]
    pub fn code(&self) -> u32 {
        self.0.code
    }
    /// With `EV_PAIR_ASK`: the question to answer.
    #[must_use]
    pub fn ask(&self) -> u32 {
        self.0.ask
    }
    /// With `EV_PAIR_ASK` and `EV_PAIRED`: `PAIR_*` flags.
    #[must_use]
    pub fn pflags(&self) -> u32 {
        self.0.pflags
    }
    /// With `EV_PAIR_ASK` and `EV_PAIRED`: the declared name, raw.
    #[must_use]
    pub fn name(&self) -> &[u8; NAME_LEN] {
        &self.0.name
    }
    /// With `EV_BEACON`: the beacon.
    #[must_use]
    pub fn beacon(&self) -> Beacon {
        self.0.beacon
    }
    /// The datagram of this output waits in the core for `store_done`.
    #[must_use]
    pub fn held(&self) -> bool {
        self.0.held != 0
    }
}

/// `wfas3_classify`: the type of a received datagram, or `Error::Drop`.
pub fn classify(dgram: &[u8]) -> Result<u8, Error> {
    let mut t = 0u8;
    // SAFETY: dgram is readable for its length; t is one writable byte.
    check(unsafe { ffi::wfas3_classify(dgram.as_ptr(), dgram.len(), &raw mut t) })?;
    Ok(t)
}

/// `wfas3_code_format`: the pairing code as text (`qr` false, 64 characters
/// and a NUL) or for a QR code (`qr` true, 58 and a NUL). Returns the length
/// without the NUL.
pub fn code_format(
    code: &[u8; CODE_LEN],
    qr: bool,
    text: &mut [u8; CODE_TEXT_LEN],
) -> Result<usize, Error> {
    let cap = if qr { CODE_QR_LEN } else { CODE_TEXT_LEN };
    // SAFETY: code is 32 bytes; text has at least cap writable bytes.
    check(unsafe { ffi::wfas3_code_format(code.as_ptr(), u32::from(qr), text.as_mut_ptr(), cap) })?;
    Ok(text.iter().position(|&b| b == 0).unwrap_or(0))
}

/// `wfas3_code_parse`.
pub fn code_parse(text: &[u8], code: &mut [u8; CODE_LEN]) -> Result<(), Error> {
    // SAFETY: text is readable for its length; code is 32 writable bytes.
    check(unsafe { ffi::wfas3_code_parse(text.as_ptr(), text.len(), code.as_mut_ptr()) })
}

/// `wfas3_name_clean`: the declared name for display, NUL-terminated.
pub fn name_clean(name: &[u8; NAME_LEN], text: &mut [u8; NAME_TEXT_LEN]) {
    // SAFETY: name is 32 bytes; text is 33 writable bytes.
    unsafe { ffi::wfas3_name_clean(name.as_ptr(), text.as_mut_ptr()) };
}

fn opt32(p: Option<&[u8; 32]>) -> *const u8 {
    p.map_or(ptr::null(), |a| a.as_ptr())
}

impl Drop for Device {
    fn drop(&mut self) {
        for c in &mut *self.mem {
            c.0.zeroize();
        }
    }
}

impl Device {
    /// Reserve a device. `selftest` must have returned `Ok` before.
    pub fn new() -> Result<Self, Error> {
        if !selftest_passed() {
            return Err(Error::Selftest);
        }
        // SAFETY: plain constants of the C file.
        let size = unsafe { ffi::wfss_sys_device_size };
        let n = size.div_ceil(DEVICE_ALIGN);
        Ok(Self {
            mem: vec![Chunk([0; 16]); n].into_boxed_slice(),
            _not_sync: PhantomData,
        })
    }

    fn p(&self) -> *const ffi::wfas3_device {
        self.mem.as_ptr().cast()
    }

    fn pm(&mut self) -> *mut ffi::wfas3_device {
        self.mem.as_mut_ptr().cast()
    }

    /// `wfas3_device_init`. `record` is the stored device record if
    /// `record_valid`, otherwise any buffer; on return it holds the record to
    /// store before any other call.
    pub fn init(
        &mut self,
        seed: &[u8; SEED_LEN],
        record: &mut [u8; DEVICE_RECORD_LEN],
        record_valid: bool,
        now_us: u64,
    ) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: d is the reserved device (size and alignment checked by the
        // self-test); seed 48 and record 40 bytes as wfas.h says.
        check(unsafe {
            ffi::wfas3_device_init(
                d,
                seed.as_ptr(),
                record.as_mut_ptr(),
                u32::from(record_valid),
                now_us,
            )
        })
    }

    /// `wfas3_device_export`.
    pub fn export(&self, record: &mut [u8; DEVICE_RECORD_LEN]) -> Result<(), Error> {
        // SAFETY: the device; record 40 bytes.
        check(unsafe { ffi::wfas3_device_export(self.p(), record.as_mut_ptr()) })
    }

    /// `wfas3_add_entropy`.
    pub fn add_entropy(&mut self, entropy: &[u8; ENTROPY_LEN]) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; entropy 32 bytes.
        check(unsafe { ffi::wfas3_add_entropy(d, entropy.as_ptr()) })
    }

    /// `wfas3_set_time`, in microseconds of `CLOCK_BOOTTIME`.
    pub fn set_time(&mut self, now_us: u64) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device.
        check(unsafe { ffi::wfas3_set_time(d, now_us) })
    }

    /// `wfas3_next_deadline`.
    #[must_use]
    pub fn next_deadline(&self) -> u64 {
        // SAFETY: the device.
        unsafe { ffi::wfas3_next_deadline(self.p()) }
    }

    /// `wfas3_set_policy`.
    pub fn set_policy(&mut self, policy: &Policy) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; policy is a valid structure.
        check(unsafe { ffi::wfas3_set_policy(d, ptr::from_ref(policy)) })
    }

    /// `wfas3_pair_import`.
    pub fn pair_import(&mut self, pair: u32, record: &[u8; PAIR_RECORD_LEN]) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; record 420 bytes.
        check(unsafe { ffi::wfas3_pair_import(d, pair, record.as_ptr()) })
    }

    /// `wfas3_pair_export`.
    pub fn pair_export(&self, pair: u32, record: &mut [u8; PAIR_RECORD_LEN]) -> Result<(), Error> {
        // SAFETY: the device; record 420 bytes.
        check(unsafe { ffi::wfas3_pair_export(self.p(), pair, record.as_mut_ptr()) })
    }

    /// `wfas3_pair_remove`.
    pub fn pair_remove(&mut self, pair: u32, out: &mut Out) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; out is a valid output structure.
        check(unsafe { ffi::wfas3_pair_remove(d, pair, out.raw()) })
    }

    /// `wfas3_find`.
    pub fn find(&mut self, pair: u32, on: bool, out: &mut Out) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; out valid.
        check(unsafe { ffi::wfas3_find(d, pair, u32::from(on), out.raw()) })
    }

    /// `wfas3_connect`.
    pub fn connect(
        &mut self,
        pair: u32,
        to: &Addr,
        config: &Config,
        out: &mut Out,
    ) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; to, config and out valid.
        check(unsafe {
            ffi::wfas3_connect(d, pair, ptr::from_ref(to), ptr::from_ref(config), out.raw())
        })
    }

    /// `wfas3_poll`.
    pub fn poll(&mut self, out: &mut Out) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; out valid.
        check(unsafe { ffi::wfas3_poll(d, out.raw()) })
    }

    /// `wfas3_receive`.
    pub fn receive(&mut self, dgram: &[u8], from: &Addr, out: &mut Out) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; dgram readable for its length; from, out valid.
        check(unsafe {
            ffi::wfas3_receive(
                d,
                dgram.as_ptr(),
                dgram.len(),
                ptr::from_ref(from),
                out.raw(),
            )
        })
    }

    /// `wfas3_send_audio`.
    pub fn send_audio(
        &mut self,
        session: u32,
        sample_pos: u64,
        capture_us: u64,
        data: &[u8],
        out: &mut Out,
    ) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; data readable for its length; out valid.
        check(unsafe {
            ffi::wfas3_send_audio(
                d,
                session,
                sample_pos,
                capture_us,
                data.as_ptr(),
                data.len(),
                out.raw(),
            )
        })
    }

    /// `wfas3_stream_want`.
    pub fn stream_want(&mut self, session: u32, want: bool) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device.
        check(unsafe { ffi::wfas3_stream_want(d, session, u32::from(want)) })
    }

    /// `wfas3_stream_params`.
    pub fn stream_params(&mut self, session: u32, config: &Config) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; config valid.
        check(unsafe { ffi::wfas3_stream_params(d, session, ptr::from_ref(config)) })
    }

    /// `wfas3_mic_off`.
    pub fn mic_off(&mut self, session: u32) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device.
        check(unsafe { ffi::wfas3_mic_off(d, session) })
    }

    /// `wfas3_audio_late`.
    pub fn audio_late(&mut self, session: u32, late_us: u64) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device.
        check(unsafe { ffi::wfas3_audio_late(d, session, late_us) })
    }

    /// `wfas3_set_buffer_ms`.
    pub fn set_buffer_ms(&mut self, session: u32, ms: u32) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device.
        check(unsafe { ffi::wfas3_set_buffer_ms(d, session, ms) })
    }

    /// `wfas3_session_close`.
    pub fn session_close(&mut self, session: u32, reason: u32, out: &mut Out) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; out valid.
        check(unsafe { ffi::wfas3_session_close(d, session, reason, out.raw()) })
    }

    /// `wfas3_session_info`.
    pub fn session_info(&self, session: u32, info: &mut Info) -> Result<(), Error> {
        // SAFETY: the device; info valid.
        check(unsafe { ffi::wfas3_session_info(self.p(), session, ptr::from_mut(info)) })
    }

    /// `wfas3_label_create`.
    pub fn label_create(&mut self, record: &mut [u8; LABEL_RECORD_LEN]) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; record 48 bytes.
        check(unsafe { ffi::wfas3_label_create(d, record.as_mut_ptr()) })
    }

    /// `wfas3_label_load`.
    pub fn label_load(&mut self, record: &[u8; LABEL_RECORD_LEN]) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; record 48 bytes.
        check(unsafe { ffi::wfas3_label_load(d, record.as_ptr()) })
    }

    /// `wfas3_label_code`.
    pub fn label_code(&self, code: &mut [u8; CODE_LEN]) -> Result<(), Error> {
        // SAFETY: the device; code 32 bytes.
        check(unsafe { ffi::wfas3_label_code(self.p(), code.as_mut_ptr()) })
    }

    /// `wfas3_window_open`: `code` receives the code (32 bytes) or, in PIN
    /// mode, the 8 digits in its first bytes.
    pub fn window_open(
        &mut self,
        req: &WindowReq,
        code: &mut [u8; CODE_LEN],
        out: &mut Out,
    ) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; req valid; code 32 bytes, enough for the PIN;
        // out valid.
        check(unsafe {
            ffi::wfas3_window_open(d, ptr::from_ref(req), code.as_mut_ptr(), out.raw())
        })
    }

    /// `wfas3_window_close`.
    pub fn window_close(&mut self, out: &mut Out) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; out valid.
        check(unsafe { ffi::wfas3_window_close(d, out.raw()) })
    }

    /// `wfas3_pair_answer`.
    pub fn pair_answer(
        &mut self,
        ask: u32,
        yes: bool,
        perms: u32,
        guest: bool,
        out: &mut Out,
    ) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; out valid.
        check(unsafe {
            ffi::wfas3_pair_answer(d, ask, u32::from(yes), perms, u32::from(guest), out.raw())
        })
    }

    /// `wfas3_window_failed`.
    #[must_use]
    pub fn window_failed(&self) -> u32 {
        // SAFETY: the device.
        unsafe { ffi::wfas3_window_failed(self.p()) }
    }

    /// `wfas3_beacons`.
    pub fn beacons(&mut self, on: bool) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device.
        check(unsafe { ffi::wfas3_beacons(d, u32::from(on)) })
    }

    /// `wfas3_pair_start`.
    pub fn pair_start(&mut self, req: &PairReq, out: &mut Out) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; req and out valid.
        check(unsafe { ffi::wfas3_pair_start(d, ptr::from_ref(&req.0), out.raw()) })
    }

    /// `wfas3_pair_confirm`.
    pub fn pair_confirm(&mut self, yes: bool, out: &mut Out) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; out valid.
        check(unsafe { ffi::wfas3_pair_confirm(d, u32::from(yes), out.raw()) })
    }

    /// `wfas3_pair_cancel`.
    pub fn pair_cancel(&mut self) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device.
        check(unsafe { ffi::wfas3_pair_cancel(d) })
    }

    /// `wfas3_group_open`.
    pub fn group_open(&mut self, config: &Config, group: &Addr) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; config and group valid.
        check(unsafe { ffi::wfas3_group_open(d, ptr::from_ref(config), ptr::from_ref(group)) })
    }

    /// `wfas3_group_close`.
    pub fn group_close(&mut self) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device.
        check(unsafe { ffi::wfas3_group_close(d) })
    }

    /// `wfas3_group_send`.
    pub fn group_send(
        &mut self,
        sample_pos: u64,
        capture_us: u64,
        data: &[u8],
        out: &mut Out,
    ) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; data readable for its length; out valid.
        check(unsafe {
            ffi::wfas3_group_send(
                d,
                sample_pos,
                capture_us,
                data.as_ptr(),
                data.len(),
                out.raw(),
            )
        })
    }

    /// `wfas3_group_members`.
    #[must_use]
    pub fn group_members(&self) -> u32 {
        // SAFETY: the device.
        unsafe { ffi::wfas3_group_members(self.p()) }
    }

    /// `wfas3_store_async` (section 17 of WFAS v3).
    pub fn store_async(&mut self, on: bool) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device.
        check(unsafe { ffi::wfas3_store_async(d, u32::from(on)) })
    }

    /// `wfas3_store_done`.
    pub fn store_done(&mut self, ok: bool, out: &mut Out) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; out valid.
        check(unsafe { ffi::wfas3_store_done(d, u32::from(ok), out.raw()) })
    }

    /// `wfas3_ext_derive`: `KDF(K_fix, label || ctx)` for the closed list of
    /// section 19 of WFAS v3.
    pub fn ext_derive(
        &self,
        pair: u32,
        label: &[u8],
        ctx: &[u8],
        key: &mut [u8; 32],
    ) -> Result<(), Error> {
        // SAFETY: the device; label and ctx readable for their lengths; key
        // 32 bytes.
        let r = check(unsafe {
            ffi::wfas3_ext_derive(
                self.p(),
                pair,
                label.as_ptr(),
                label.len(),
                ctx.as_ptr(),
                ctx.len(),
                key.as_mut_ptr(),
            )
        });
        if r.is_err() {
            key.zeroize();
        }
        r
    }

    /// `wfas3_ext_dh`: X25519 of the static private key of the pair with
    /// `point`, and with `point2` when given (`out2` is then written). On an
    /// error both outputs are erased.
    pub fn ext_dh(
        &self,
        pair: u32,
        point: &[u8; 32],
        out: &mut [u8; 32],
        mut second: Option<(&[u8; 32], &mut [u8; 32])>,
    ) -> Result<(), Error> {
        let (p2, o2) = match second.as_mut() {
            Some((p, o)) => (opt32(Some(*p)), o.as_mut_ptr()),
            None => (ptr::null(), ptr::null_mut()),
        };
        // SAFETY: the device; point and out 32 bytes; p2 and o2 are either
        // both null or both 32-byte buffers, as wfas.h requires.
        let r = check(unsafe {
            ffi::wfas3_ext_dh(self.p(), pair, point.as_ptr(), p2, out.as_mut_ptr(), o2)
        });
        if r.is_err() {
            out.zeroize();
            if let Some((_, o)) = second {
                o.zeroize();
            }
        }
        r
    }

    /// `wfas3_ext_pair_info`.
    pub fn ext_pair_info(&self, pair: u32, info: &mut ExtInfo) -> Result<(), Error> {
        // SAFETY: the device; info valid.
        check(unsafe { ffi::wfas3_ext_pair_info(self.p(), pair, ptr::from_mut(info)) })
    }

    /// `wfas3_ext_mac1_in`: the key of `index` (0 is the current entry key)
    /// and the pairs that hold it (bit n for pair n).
    pub fn ext_mac1_in(
        &self,
        index: u32,
        key: &mut [u8; 32],
        pairs: &mut u64,
    ) -> Result<(), Error> {
        // SAFETY: the device; key 32 bytes; pairs one u64.
        let r = check(unsafe {
            ffi::wfas3_ext_mac1_in(self.p(), index, key.as_mut_ptr(), ptr::from_mut(pairs))
        });
        if r.is_err() {
            key.zeroize();
        }
        r
    }

    /// `wfas3_ext_mac1_out`.
    pub fn ext_mac1_out(&self, pair: u32, key: &mut [u8; 32]) -> Result<(), Error> {
        // SAFETY: the device; key 32 bytes.
        let r = check(unsafe { ffi::wfas3_ext_mac1_out(self.p(), pair, key.as_mut_ptr()) });
        if r.is_err() {
            key.zeroize();
        }
        r
    }

    /// `wfas3_ext_suspect`.
    pub fn ext_suspect(&mut self, pair: u32, out: &mut Out) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; out valid.
        check(unsafe { ffi::wfas3_ext_suspect(d, pair, out.raw()) })
    }

    /// `wfas3_ext_session` with `EXT_HANDSHAKE`, `EXT_OPEN` or `EXT_CLOSED`.
    pub fn ext_session(&mut self, pair: u32, what: u32, out: &mut Out) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; out valid.
        check(unsafe { ffi::wfas3_ext_session(d, pair, what, out.raw()) })
    }

    /// `wfas3_ext_entry_key_in`.
    pub fn ext_entry_key_in(
        &mut self,
        pair: u32,
        key: &[u8; 32],
        out: &mut Out,
    ) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; key 32 bytes; out valid.
        check(unsafe { ffi::wfas3_ext_entry_key_in(d, pair, key.as_ptr(), out.raw()) })
    }

    /// `wfas3_ext_entry_ack_in`, with the first 8 bytes of SHA-256 of the key.
    pub fn ext_entry_ack_in(
        &mut self,
        pair: u32,
        hash: &[u8; 8],
        out: &mut Out,
    ) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; hash 8 bytes; out valid.
        check(unsafe { ffi::wfas3_ext_entry_ack_in(d, pair, hash.as_ptr(), out.raw()) })
    }

    /// `wfas3_ext_forget_in`.
    pub fn ext_forget_in(&mut self, pair: u32, out: &mut Out) -> Result<(), Error> {
        let d = self.pm();
        // SAFETY: the device; out valid.
        check(unsafe { ffi::wfas3_ext_forget_in(d, pair, out.raw()) })
    }

    /// `wfas3_ext_entry_key_out`: the current entry key, its hash, and
    /// whether the peer still lacks it.
    pub fn ext_entry_key_out(
        &self,
        pair: u32,
        key: &mut [u8; 32],
        hash: &mut [u8; 8],
    ) -> Result<bool, Error> {
        let mut due = 0u32;
        // SAFETY: the device; key 32 and hash 8 bytes; due one u32.
        let r = check(unsafe {
            ffi::wfas3_ext_entry_key_out(
                self.p(),
                pair,
                key.as_mut_ptr(),
                hash.as_mut_ptr(),
                &raw mut due,
            )
        });
        match r {
            Ok(()) => Ok(due != 0),
            Err(e) => {
                key.zeroize();
                Err(e)
            }
        }
    }
}

/// The 8 digits of a PIN, as `PIN_LEN` bytes.
pub type Pin = [u8; PIN_LEN];
