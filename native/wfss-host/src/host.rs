// The host thread: the one thread that calls the library of WFAS v3 and
// every machine of wfss-core (section 5.1: "all calls into it are made by
// one thread"). It owns the device, the writer of the archive, the ingress
// of T, the machines of R, the sessions and the media, and turns their
// actions into bytes for the socket threads (net.rs), writes for the disk
// thread and events for the application (api.rs).
//
// This file: the start, the loop, the library and its stores, the archive
// writer, the pairs, and the commands that are not of one side. The side of
// T is in t.rs, the side of R in r.rs.
//
// Copyright (c) 2026 Marco Morosi
// SPDX-License-Identifier: EUPL-1.2

use std::collections::{BTreeMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use wfas3_sys::consts as wc;
use wfas3_sys::{Addr, Device, Out, Policy};
use wfss_core::keys::{PairInfo, psk0};
use wfss_core::rng::Rng;
use wfss_core::secret::Secret;
use wfss_core::writer::{Action as WAct, Side, Writer};
use wfss_wire::chain::ChainRecord;
use wfss_wire::store::{Control, Permissions, Screen, Settings};

use crate::api::{Rd, Wr, cmd, ev, notice};
use crate::net::{In, Udp, UdpId};
use crate::store::Store;
use crate::sys;

/// The kernel generator as the random source of the core (section 3.4).
#[derive(Default)]
pub struct OsRng;

impl Rng for OsRng {
    fn fill(&mut self, out: &mut [u8]) -> Result<(), wfss_core::Error> {
        sys::random(out).map_err(|_| wfss_core::Error::Random)
    }
}

/// The events waiting for the application.
pub struct Shared {
    q: Mutex<VecDeque<Vec<u8>>>,
    cv: Condvar,
    pub dead: AtomicBool,
}

/// At most this many events wait; beyond it media events are dropped (the
/// decoder then asks for a recovery).
const EVENTS_MAX: usize = 4096;

impl Shared {
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            q: Mutex::new(VecDeque::new()),
            cv: Condvar::new(),
            dead: AtomicBool::new(false),
        })
    }

    pub fn push(&self, e: Vec<u8>) {
        let Ok(mut q) = self.q.lock() else {
            return;
        };
        let media = matches!(e.first(), Some(&ev::VIDEO_FRAME | &ev::AUDIO_FRAME));
        if media && q.len() >= EVENTS_MAX {
            return;
        }
        q.push_back(e);
        self.cv.notify_one();
    }

    /// The next event, waiting at most `timeout`.
    pub fn pop(&self, timeout: Duration) -> Option<Vec<u8>> {
        let Ok(mut q) = self.q.lock() else {
            return None;
        };
        if q.is_empty() && !self.dead.load(Ordering::SeqCst) {
            let Ok((g, _)) = self.cv.wait_timeout(q, timeout) else {
                return None;
            };
            q = g;
        }
        q.pop_front()
    }

    pub fn wake(&self) {
        self.cv.notify_all();
    }
}

/// An allowed local address of T and R (section 7.3), with its prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Link {
    pub ip: IpAddr,
    pub prefix: u8,
    pub scope: u32,
}

impl Link {
    /// `ip` is on the subnet of this link.
    #[must_use]
    pub fn contains(&self, ip: IpAddr) -> bool {
        match (self.ip, ip) {
            (IpAddr::V4(a), IpAddr::V4(b)) => {
                let bits = u32::from(self.prefix.min(32));
                let mask = if bits == 0 { 0 } else { u32::MAX << (32 - bits) };
                (u32::from(a) & mask) == (u32::from(b) & mask)
            }
            (IpAddr::V6(a), IpAddr::V6(b)) => {
                let bits = u32::from(self.prefix.min(128));
                let mask = if bits == 0 { 0 } else { u128::MAX << (128 - bits) };
                (u128::from(a) & mask) == (u128::from(b) & mask)
            }
            _ => false,
        }
    }

    /// The directed broadcast address of an IPv4 link.
    #[must_use]
    pub fn broadcast(&self) -> Option<Ipv4Addr> {
        let IpAddr::V4(a) = self.ip else {
            return None;
        };
        let bits = u32::from(self.prefix.min(32));
        let mask = if bits == 0 { 0 } else { u32::MAX << (32 - bits) };
        Some(Ipv4Addr::from(u32::from(a) | !mask))
    }
}

/// The fields of an output of the library that its events need, kept
/// while its stores are written (section 5.4).
#[derive(Clone)]
pub struct Info {
    pub events: u32,
    pub pair: u32,
    pub session: u32,
    pub status: u32,
    pub addr: Addr,
    pub name: [u8; 32],
    pub pflags: u32,
    pub code: u32,
    pub ask: u32,
    pub beacon: Option<wfas3_sys::Beacon>,
}

impl Info {
    fn of(o: &Out) -> Self {
        let ev = o.events();
        Self {
            events: ev,
            pair: o.pair(),
            session: o.session(),
            status: o.status(),
            addr: o.addr(),
            name: *o.name(),
            pflags: o.pflags(),
            code: o.code(),
            ask: o.ask(),
            beacon: (ev & wc::EV_BEACON != 0).then(|| o.beacon()),
        }
    }
}

/// A guest pair: its two chains live in RAM only (section 6.6).
pub struct Guest {
    pub opens: ChainRecord,
    pub answers: ChainRecord,
    pub name: [u8; 32],
    pub used: bool,
}

/// What the application is told about a pair.
#[derive(Clone, Debug)]
pub struct PairState {
    pub pair: u32,
    pub guest: bool,
    pub suspect: bool,
    pub screen: u8,
    pub control: u8,
    /// Byte 790 of the record: the limit of a grant, 0 to 4.
    pub limit: u8,
    /// Bit 0 of byte 791: without confirmation also while in use.
    pub while_used: bool,
    pub code: [u8; 9],
    pub name: Vec<u8>,
    pub blocked_opens: bool,
    pub blocked_answers: bool,
}

type Deferred = Box<dyn FnOnce(&mut Host) + Send>;

/// The host.
pub struct Host {
    pub(crate) tx: Sender<In>,
    pub(crate) sh: Arc<Shared>,
    pub(crate) dev: Device,
    pub(crate) out: Out,
    pub(crate) writer: Writer,
    pub(crate) store: Store,
    pub(crate) k_arch: Secret<32>,
    pub(crate) rng: OsRng,
    pub(crate) ready: bool,
    /// The output of the library held for its stores.
    pub(crate) held: Option<Info>,
    /// Calls that change the library, waiting for the stores (section 5.3).
    pub(crate) deferred: VecDeque<Deferred>,
    /// Work to do once the stores of the held output are on the disk.
    pub(crate) after_stores: Vec<Deferred>,
    pub(crate) writer_wake: Option<u64>,
    pub(crate) disk_busy: bool,
    pub(crate) name: [u8; 32],
    pub(crate) links: Vec<Link>,
    pub(crate) wfas_udp: Option<Udp>,
    pub(crate) guests: BTreeMap<u32, Guest>,
    pub(crate) next_id: u64,
    pub(crate) pairs_sent: Vec<u8>,
    pub(crate) home: Option<PathBuf>,
    pub(crate) window_open: bool,
    pub(crate) t: crate::t::TSide,
    pub(crate) r: crate::r::RSide,
}

/// Start: the self-test, the archive, the device, the writer (sections 3.1,
/// 5.1, 6). The host runs on the calling thread until `In::Stop`.
pub struct StartArgs {
    pub dir: PathBuf,
    pub k_arch: [u8; 32],
    pub name: [u8; 32],
    pub home: Option<PathBuf>,
}

/// Why the host does not start.
#[derive(Debug)]
pub enum StartError {
    Selftest,
    Locked,
    Remote,
    Unreadable,
    Io,
    Library,
}

impl Host {
    pub fn new(args: StartArgs, tx: Sender<In>, sh: Arc<Shared>) -> Result<Self, StartError> {
        sys::harden_process();
        wfas3_sys::selftest().map_err(|_| StartError::Selftest)?;
        let store = Store::open(&args.dir).map_err(|e| match e {
            crate::store::StoreError::Locked => StartError::Locked,
            crate::store::StoreError::Remote => StartError::Remote,
            _ => StartError::Io,
        })?;
        let k_arch = Secret::new(args.k_arch);
        let file = store.read().map_err(|_| StartError::Io)?;
        let image = match &file {
            Some(f) => Some(
                wfss_core::archive::open(k_arch.expose(), f).map_err(|_| StartError::Unreadable)?,
            ),
            None => None,
        };
        let parsed = match &image {
            Some(i) => {
                Some(wfss_wire::store::Image::parse(i.expose()).map_err(|_| StartError::Unreadable)?)
            }
            None => None,
        };
        let mut seed = [0u8; wc::SEED_LEN];
        sys::random(&mut seed).map_err(|_| StartError::Library)?;
        let mut dev = Device::new().map_err(|_| StartError::Library)?;
        let mut record = [0u8; wc::DEVICE_RECORD_LEN];
        let valid = if let Some(p) = &parsed {
            record.copy_from_slice(p.device_record().map_err(|_| StartError::Unreadable)?);
            true
        } else {
            false
        };
        let mut tries = 0;
        loop {
            match dev.init(&seed, &mut record, valid, sys::boot_us()) {
                Ok(()) => break,
                Err(wfas3_sys::Error::Entropy) if tries < 3 => {
                    tries += 1;
                    let mut e = [0u8; wc::ENTROPY_LEN];
                    sys::random(&mut e).map_err(|_| StartError::Library)?;
                    let _ = dev.add_entropy(&e);
                }
                Err(_) => return Err(StartError::Library),
            }
        }
        zeroize::Zeroize::zeroize(&mut seed);
        let writer = Writer::start(image.as_ref().map(|i| i.expose()), &record)
            .map_err(|_| StartError::Unreadable)?;
        drop(parsed);
        drop(image);
        Ok(Self {
            tx,
            sh,
            dev,
            out: Out::new(),
            writer,
            store,
            k_arch,
            rng: OsRng,
            ready: false,
            held: None,
            deferred: VecDeque::new(),
            after_stores: Vec::new(),
            writer_wake: None,
            disk_busy: false,
            name: args.name,
            links: Vec::new(),
            wfas_udp: None,
            guests: BTreeMap::new(),
            next_id: 1,
            pairs_sent: Vec::new(),
            home: args.home,
            window_open: false,
            t: crate::t::TSide::default(),
            r: crate::r::RSide::default(),
        })
    }

    pub(crate) fn emit(&self, w: Wr) {
        self.sh.push(w.0);
    }

    pub(crate) fn notice(&self, code: u16, value: u32, text: &str) {
        self.emit(
            Wr::new(ev::NOTICE)
                .u16(code)
                .u32(value)
                .str16(text.as_bytes()),
        );
    }

    pub(crate) fn id(&mut self) -> u64 {
        let i = self.next_id;
        self.next_id += 1;
        i
    }

    /// The loop of the host thread.
    pub fn run(mut self, rx: &Receiver<In>) {
        if self.store.in_sync_folder(self.home.as_deref()) {
            self.notice(notice::SYNC_FOLDER, 0, "the archive is in a synchronised folder");
        }
        self.writer_poll();
        loop {
            let now = sys::raw_ms();
            let wake = self.next_wake(now);
            let timeout = wake.saturating_sub(now).clamp(1, 1000);
            match rx.recv_timeout(Duration::from_millis(timeout)) {
                Ok(In::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(m) => self.input(m),
                Err(RecvTimeoutError::Timeout) => {}
            }
            // Take what else is there without waiting.
            for _ in 0..64 {
                match rx.try_recv() {
                    Ok(In::Stop) => {
                        self.shutdown();
                        return;
                    }
                    Ok(m) => self.input(m),
                    Err(_) => break,
                }
            }
            self.tick();
        }
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.t_stop_all(0);
        self.r_stop_all();
        self.t.listeners.clear();
        self.t.media_socks.clear();
        self.wfas_udp = None;
        self.sh.dead.store(true, Ordering::SeqCst);
        self.sh.wake();
    }

    fn next_wake(&self, now: u64) -> u64 {
        let mut w = now + 1000;
        let mut m = |x: Option<u64>| {
            if let Some(x) = x {
                w = w.min(x);
            }
        };
        m(self.writer_wake);
        if self.ready {
            let d = self.dev.next_deadline();
            if d != u64::MAX && d != 0 {
                let boot = sys::boot_us();
                let ms = d.saturating_sub(boot) / 1000;
                m(Some(now + ms));
            }
        }
        m(self.t_wake());
        m(self.r_wake());
        w
    }

    fn tick(&mut self) {
        let now = sys::raw_ms();
        if self.writer_wake.is_some_and(|t| t <= now) {
            self.writer_wake = None;
            self.writer_poll();
        }
        if self.ready && !self.writer.library_waiting() {
            self.lib_poll();
        }
        self.t_tick();
        self.r_tick();
    }

    fn input(&mut self, m: In) {
        match m {
            In::Cmd(c) => self.command(&c),
            In::Video {
                config,
                keyframe,
                droppable,
                capture,
                data,
            } => self.t_video(config, keyframe, droppable, capture, data),
            In::Audio {
                epoch,
                position,
                capture,
                data,
            } => self.t_audio(epoch, position, capture, &data),
            In::Accepted {
                stream,
                peer,
                local,
                at,
            } => self.t_accepted(stream, peer, local, at),
            In::Connected { conn, stream } => self.r_connected(conn, stream),
            In::Bytes { conn, data, at } => {
                if self.t.owns(conn) {
                    self.t_bytes(conn, &data, at);
                } else {
                    self.r_bytes(conn, &data);
                }
            }
            In::Closed { conn } => {
                if self.t.owns(conn) {
                    self.t_closed(conn);
                } else {
                    self.r_closed(conn);
                }
            }
            In::Udp { sock, from, data } => match sock {
                UdpId::Wfas => self.wfas_datagram(from, data),
                UdpId::MediaT(i) => self.t_media(i, from, &data),
                UdpId::MediaR(c) => self.r_media(c, from, &data, false),
                UdpId::GroupR(c) => self.r_media(c, from, &data, true),
            },
            In::Disk {
                write,
                ok,
                started,
                ended,
            } => self.disk_done(write, ok, started, ended),
            In::Stop => {}
        }
    }

    // ---------------------------------------------------------------- library

    /// A call that may change the library: now, or after the stores that
    /// wait (section 5.3).
    pub(crate) fn defer_or_run(&mut self, f: Deferred) {
        if !self.ready || self.writer.library_waiting() || self.held.is_some() {
            if self.deferred.len() < 512 {
                self.deferred.push_back(f);
            }
        } else {
            f(self);
        }
    }

    /// Run work once the stores of the held output are on the disk, or
    /// now if nothing is held.
    pub(crate) fn after_held(&mut self, f: Deferred) {
        if self.held.is_some() {
            self.after_stores.push(f);
        } else {
            f(self);
        }
    }

    /// Call into the library with the scratch output, then hand the output
    /// to the writer (section 5.3) and act on it. Returns the status.
    pub(crate) fn lib<F>(&mut self, mut f: F) -> Result<(), wfas3_sys::Error>
    where
        F: FnMut(&mut Device, &mut Out) -> Result<(), wfas3_sys::Error>,
    {
        let _ = self.dev.set_time(sys::boot_us());
        self.out.clear();
        let mut r = f(&mut self.dev, &mut self.out);
        if r == Err(wfas3_sys::Error::Entropy) {
            let mut e = [0u8; wc::ENTROPY_LEN];
            if sys::random(&mut e).is_ok() {
                let _ = self.dev.add_entropy(&e);
                self.out.clear();
                r = f(&mut self.dev, &mut self.out);
            }
        }
        self.after_lib();
        r
    }

    fn after_lib(&mut self) {
        let held = match self.writer.library(&self.dev, &self.out) {
            Ok(h) => h,
            Err(_) => false,
        };
        if held {
            self.held = Some(Info::of(&self.out));
            self.out.clear();
            self.writer_poll();
            return;
        }
        let info = Info::of(&self.out);
        self.send_out();
        self.out.clear();
        if info.events != 0 {
            self.lib_events(&info);
        }
        self.writer_poll();
    }

    /// Send the datagram of the scratch output.
    fn send_out(&mut self) {
        let d = self.out.datagram();
        if d.is_empty() {
            return;
        }
        let Some(u) = &self.wfas_udp else {
            return;
        };
        if self.out.broadcast() {
            for l in &self.links {
                if let Some(b) = l.broadcast() {
                    let _ = u
                        .sock
                        .send_to(d, SocketAddr::new(IpAddr::V4(b), wfss_core::consts::PORT));
                }
            }
        } else {
            let to = self.out.to();
            let ip = crate::net::canon(IpAddr::from(to.ip));
            let _ = u.sock.send_to(d, SocketAddr::new(ip, to.port));
        }
    }

    /// `wfas3_poll` until it has nothing more (its header file says so).
    fn lib_poll(&mut self) {
        for _ in 0..32 {
            if self.writer.library_waiting() || self.held.is_some() {
                return;
            }
            let before = self.dev.next_deadline();
            let now = sys::boot_us();
            if before > now && before != 0 && before != u64::MAX {
                return;
            }
            let r = self.lib(|d, o| d.poll(o));
            let empty = self.out.datagram().is_empty();
            if r.is_err() || (empty && self.held.is_none() && self.dev.next_deadline() > now) {
                return;
            }
        }
    }

    fn wfas_datagram(&mut self, from: SocketAddr, data: Vec<u8>) {
        let ip = crate::net::canon(from.ip());
        // Only from the subnet of an allowed interface (section 7.3).
        if !self.links.iter().any(|l| l.contains(ip)) || !crate::net::ip_of(ip).is_local() {
            return;
        }
        let addr = Addr {
            ip: match ip {
                IpAddr::V4(v4) => v4.to_ipv6_mapped().octets(),
                IpAddr::V6(v6) => v6.octets(),
            },
            port: from.port(),
        };
        self.defer_or_run(Box::new(move |h| {
            let _ = h.lib(|d, o| d.receive(&data, &addr, o));
        }));
    }

    /// The events of an output whose stores (if any) are on the disk.
    fn lib_events(&mut self, i: &Info) {
        let e = i.events;
        if e & wc::EV_FOUND != 0 {
            let ip = crate::net::canon(IpAddr::from(i.addr.ip));
            self.r_found(i.pair, Some(ip));
        }
        if e & wc::EV_NOT_FOUND != 0 {
            self.r_found(i.pair, None);
        }
        if e & wc::EV_BEACON != 0
            && let Some(b) = &i.beacon
        {
            let mut clean = [0u8; wc::NAME_TEXT_LEN];
            wfas3_sys::name_clean(&b.name, &mut clean);
            let n = clean.iter().position(|&c| c == 0).unwrap_or(clean.len());
            self.emit(
                Wr::new(ev::BEACON)
                    .bytes(&b.addr.ip)
                    .u16(b.addr.port)
                    .u32(b.used)
                    .bytes(&b.nonce)
                    .bytes(&b.name)
                    .str16(&clean[..n]),
            );
        }
        if e & wc::EV_PAIR_ASK != 0 {
            self.t_pair_ask(i);
        }
        if e & wc::EV_PAIR_CODE != 0 {
            self.emit(Wr::new(ev::PAIR_CODE).u32(i.code));
        }
        if e & wc::EV_PAIRED != 0 {
            let guest = i.pflags & 0x01 != 0;
            if guest {
                self.add_guest(i.pair, &i.name);
            }
            let mut clean = [0u8; wc::NAME_TEXT_LEN];
            wfas3_sys::name_clean(&i.name, &mut clean);
            let n = clean.iter().position(|&c| c == 0).unwrap_or(clean.len());
            self.emit(
                Wr::new(ev::PAIRED)
                    .u32(i.pair)
                    .bool(guest)
                    .str16(&clean[..n]),
            );
            self.pairs_changed();
        }
        if e & wc::EV_PAIR_FAILED != 0 {
            self.emit(
                Wr::new(ev::PAIR_FAILED)
                    .u32(i.status)
                    .bool(e & wc::EV_PAIR_RACE != 0),
            );
        }
        if e & wc::EV_WINDOW_CLOSED != 0 {
            self.window_open = false;
            let failed = self.dev.window_failed();
            self.emit(Wr::new(ev::WINDOW_CLOSED).u32(failed));
            self.t_pairing_window();
        }
        if e & wc::EV_PAIR_ERASED != 0 {
            self.pair_erased(i.pair);
        }
        if e & wc::EV_FORGET_ASKED != 0 {
            self.emit(Wr::new(ev::FORGET_ASKED).u32(i.pair));
        }
        if e & wc::EV_SUSPECT != 0 {
            self.pair_suspect(i.pair);
        }
        if e & wc::EV_ENTRY_KEYS != 0 {
            self.t.ingress_dirty = true;
            self.entry_keys_changed();
        }
        if e & wc::EV_SESSION_UP != 0 && i.session != wc::NONE {
            // WFAS v3 audio sessions are not served by this application: its
            // policy answers busy, and one that opens anyway is closed.
            let s = i.session;
            self.defer_or_run(Box::new(move |h| {
                let _ = h.lib(|d, o| d.session_close(s, 0, o));
            }));
        }
    }

    // ----------------------------------------------------------------- writer

    pub(crate) fn writer_poll(&mut self) {
        if !self.disk_busy {
            let now = sys::raw_ms();
            if self
                .writer
                .poll(now, &mut self.rng, self.k_arch.expose())
                .is_err()
            {
                self.notice(notice::DISK, 0, "the archive cannot be written");
            }
        }
        self.writer_actions();
    }

    fn writer_actions(&mut self) {
        let acts = self.writer.take();
        for a in acts {
            match a {
                WAct::Write { write, file, tmp } => {
                    self.disk_busy = true;
                    self.disk_write(write, file, tmp);
                }
                WAct::ChainDone {
                    pair,
                    side,
                    write,
                    ok,
                    started,
                    ended,
                } => match side {
                    Side::Answers => self.t_write_done(write, ok, started, ended),
                    Side::Opens => self.r_write_done(pair, write, ok),
                },
                WAct::PermissionDone { pair, ok, .. } => {
                    if ok {
                        self.t_permission_in_force(pair);
                    }
                    self.pairs_changed();
                }
                WAct::SettingsDone { ok, .. } => {
                    if ok {
                        self.t_switch_in_force();
                    }
                    self.switch_changed();
                }
                WAct::Library { events, pair } => {
                    let mut info = self.held.take().unwrap_or(Info {
                        events,
                        pair,
                        session: wc::NONE,
                        status: 0,
                        addr: Addr::default(),
                        name: [0; 32],
                        pflags: 0,
                        code: 0,
                        ask: 0,
                        beacon: None,
                    });
                    info.events = events;
                    info.pair = pair;
                    self.send_out();
                    self.out.clear();
                    self.lib_events(&info);
                    let work = std::mem::take(&mut self.after_stores);
                    for f in work {
                        f(self);
                    }
                    self.run_deferred();
                }
                WAct::PairRefused { pair } => {
                    self.notice(
                        notice::PAIR_REFUSED,
                        pair,
                        "a new pair was not taken: same key as a paired device, or suspect",
                    );
                    self.after_stores.push(Box::new(move |h| {
                        h.defer_or_run(Box::new(move |h| {
                            let _ = h.lib(|d, o| d.pair_remove(pair, o));
                        }));
                    }));
                }
                WAct::Ready => {
                    if self.writer.import(&mut self.dev).is_err() {
                        self.emit(Wr::new(ev::FATAL).str16(b"the archive cannot be read"));
                        self.sh.dead.store(true, Ordering::SeqCst);
                        return;
                    }
                    self.ready = true;
                    let policy = Policy {
                        busy: 1,
                        codec_mask: 1,
                        max_channels: 2,
                        suggest: wfas3_sys::Config::default(),
                    };
                    let _ = self.dev.set_policy(&policy);
                    self.open_wfas_socket();
                    self.emit(Wr::new(ev::READY));
                    self.t_switch_in_force();
                    self.switch_changed();
                    self.pairs_changed();
                    self.t.ingress_dirty = true;
                    self.run_deferred();
                }
                WAct::Failed => {
                    self.notice(notice::DISK, 0, "the disk does not write");
                }
                WAct::Wake(t) => self.writer_wake = Some(t),
            }
        }
    }

    fn run_deferred(&mut self) {
        while self.ready && !self.writer.library_waiting() && self.held.is_none() {
            let Some(f) = self.deferred.pop_front() else {
                break;
            };
            f(self);
        }
    }

    fn disk_write(&mut self, write: u64, file: Vec<u8>, tmp: [u8; wfss_core::archive::TMP_NAME_LEN]) {
        let dir = self.store.dir().to_path_buf();
        let tx = self.tx.clone();
        let _ = std::thread::Builder::new()
            .name("wfss-disk".into())
            .spawn(move || {
                let started = sys::raw_ms();
                let ok = write_file(&dir, &tmp, &file).is_ok();
                let ended = sys::raw_ms();
                let _ = tx.send(In::Disk {
                    write,
                    ok,
                    started,
                    ended,
                });
            });
    }

    fn disk_done(&mut self, write: u64, ok: bool, _started: u64, _ended: u64) {
        self.disk_busy = false;
        let now = sys::raw_ms();
        self.out.clear();
        if self
            .writer
            .done(write, ok, now, &mut self.dev, &mut self.out)
            .is_err()
        {
            self.notice(notice::DISK, 0, "the archive cannot be written");
        }
        self.writer_actions();
        self.writer_poll();
    }

    // ------------------------------------------------------------------ pairs

    fn add_guest(&mut self, pair: u32, name: &[u8; 32]) {
        let Ok(info) = PairInfo::read(&self.dev, pair) else {
            return;
        };
        let (Ok(po), Ok(pa)) = (
            psk0(&self.dev, pair, &info.opens()),
            psk0(&self.dev, pair, &info.answers()),
        ) else {
            return;
        };
        let (Ok(opens), Ok(answers)) = (ChainRecord::new(po.expose()), ChainRecord::new(pa.expose()))
        else {
            return;
        };
        self.guests.insert(
            pair,
            Guest {
                opens,
                answers,
                name: *name,
                used: false,
            },
        );
        self.t.ingress_dirty = true;
    }

    fn pair_erased(&mut self, pair: u32) {
        self.guests.remove(&pair);
        self.t_pair_gone(pair, 8);
        self.r_pair_gone(pair);
        self.t.ingress_dirty = true;
        self.pairs_changed();
    }

    fn pair_suspect(&mut self, pair: u32) {
        // Section 28.1: no control without confirmation for keys that may
        // have been copied.
        self.t_unattended_alarm(pair);
        // Every key held for the pair goes (section 4.3): the chain leaves
        // the ingress and the machine of R, the sessions close.
        self.t_pair_gone(pair, 6);
        self.r_pair_gone(pair);
        self.t.ingress_dirty = true;
        self.pairs_changed();
    }

    fn entry_keys_changed(&mut self) {
        self.t_entry_keys();
        self.r_entry_keys();
    }

    /// The pairs of the archive and the guests, for the application.
    pub(crate) fn pair_states(&self) -> Vec<PairState> {
        let mut v = Vec::new();
        let mut slots: Vec<u32> = self.writer.pairs().collect();
        for g in self.guests.keys() {
            if !slots.contains(g) {
                slots.push(*g);
            }
        }
        for pair in slots {
            let Ok(info) = PairInfo::read(&self.dev, pair) else {
                continue;
            };
            let guest = self.guests.contains_key(&pair);
            let p = self.writer.permission(pair).unwrap_or(Permissions::NONE);
            let screen = match p.screen {
                Screen::Never => 0,
                Screen::Ask => 1,
                Screen::Always => 2,
            };
            let control = match p.control {
                Control::Never => 0,
                Control::Ask => 1,
                Control::Unattended => 2,
            };
            let name = if let Some(g) = self.guests.get(&pair) {
                clean_name(&g.name)
            } else {
                self.writer.name(pair).map(|n| clean_name(&n)).unwrap_or_default()
            };
            let code = wfss_core::archive::pair_code(&info.own, &info.peer).unwrap_or([b'?'; 9]);
            let blocked = |side| {
                self.writer
                    .record(pair, side)
                    .is_some_and(|r| r.blocked)
            };
            v.push(PairState {
                pair,
                guest,
                suspect: info.suspect,
                screen,
                control,
                limit: p.limit.level(),
                while_used: p.while_used,
                code,
                name,
                blocked_opens: blocked(Side::Opens),
                blocked_answers: blocked(Side::Answers),
            });
        }
        v
    }

    pub(crate) fn pairs_changed(&mut self) {
        let states = self.pair_states();
        let mut w = Wr::new(ev::PAIRS).u8(u8::try_from(states.len()).unwrap_or(255));
        for p in &states {
            w = w
                .u32(p.pair)
                .bool(p.guest)
                .bool(p.suspect)
                .u8(p.screen)
                .u8(p.control)
                .u8(p.limit)
                .bool(p.while_used)
                .bytes(&p.code)
                .str16(&p.name)
                .bool(p.blocked_opens)
                .bool(p.blocked_answers);
        }
        if w.0 != self.pairs_sent {
            self.pairs_sent.clone_from(&w.0);
            self.emit(w);
        }
    }

    pub(crate) fn pair_name(&self, pair: u32) -> Vec<u8> {
        if let Some(g) = self.guests.get(&pair) {
            return clean_name(&g.name);
        }
        self.writer.name(pair).map(|n| clean_name(&n)).unwrap_or_default()
    }

    pub(crate) fn pair_code(&self, pair: u32) -> [u8; 9] {
        PairInfo::read(&self.dev, pair)
            .ok()
            .and_then(|i| wfss_core::archive::pair_code(&i.own, &i.peer).ok())
            .unwrap_or([b'?'; 9])
    }

    fn open_wfas_socket(&mut self) {
        let s = UdpSocket::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), wfss_core::consts::PORT));
        match s {
            Ok(s) => {
                let _ = s.set_broadcast(true);
                match Udp::start(s, UdpId::Wfas, self.tx.clone()) {
                    Ok(u) => self.wfas_udp = Some(u),
                    Err(_) => self.notice(notice::NO_PORT, 14114, "UDP 14114 cannot be read"),
                }
            }
            Err(_) => self.notice(notice::NO_PORT, 14114, "UDP 14114 is taken by another program"),
        }
    }

    // --------------------------------------------------------------- commands

    fn command(&mut self, c: &[u8]) {
        let mut r = Rd::new(c);
        let Some(ty) = r.u8() else {
            return;
        };
        let _ = self.command_of(ty, &mut r);
    }

    fn command_of(&mut self, ty: u8, r: &mut Rd<'_>) -> Option<()> {
        match ty {
            cmd::LINKS => {
                let n = r.u8()?;
                let mut links = Vec::new();
                for _ in 0..n {
                    let v6 = r.bool()?;
                    let a: [u8; 16] = r.arr()?;
                    let prefix = r.u8()?;
                    let scope = r.u32()?;
                    let ip = if v6 {
                        IpAddr::from(a)
                    } else {
                        IpAddr::V4(Ipv4Addr::new(a[12], a[13], a[14], a[15]))
                    };
                    links.push(Link { ip, prefix, scope });
                }
                if links != self.links {
                    self.links = links;
                    self.t_links_changed();
                }
            }
            cmd::NAME => {
                self.name = r.arr()?;
            }
            cmd::CAPS => self.t_caps(r)?,
            cmd::SHARING => {
                let on = r.bool()?;
                self.t_sharing(on);
            }
            cmd::SETTINGS => {
                let mut s: Settings = self.writer.settings().clone();
                s.max_viewers = r.u8()?.clamp(1, 16);
                s.multicast = r.bool()?;
                s.dscp = r.bool()?;
                s.super_blocked = r.bool()?;
                s.software_encoder_only = r.bool()?;
                if self.t.control.holder().is_some() {
                    // Section 32.3: the settings are locked during control;
                    // only what restricts passes.
                    let old = self.writer.settings().clone();
                    s.max_viewers = s.max_viewers.min(old.max_viewers);
                    s.multicast &= old.multicast;
                    s.super_blocked |= old.super_blocked;
                }
                // The switch of control without confirmation is not among
                // these: only `cmd::UNATTENDED` changes it.
                let _ = self.writer.set_settings(&s);
                self.t.control.set_block_super(s.super_blocked);
                self.writer_poll();
            }
            cmd::WINDOW_OPEN => {
                let kind = u32::from(r.u8()?);
                let name = self.name;
                self.defer_or_run(Box::new(move |h| h.window_open(kind, name)));
            }
            cmd::WINDOW_CLOSE => {
                self.defer_or_run(Box::new(|h| {
                    let _ = h.lib(|d, o| d.window_close(o));
                }));
            }
            cmd::PAIR_ANSWER => {
                let id = r.u64()?;
                let yes = r.bool()?;
                self.t_answer(id, yes);
            }
            cmd::PAIR_CODE => {
                let guest = r.bool()?;
                let replace = r.u32()?;
                let text = r.str16()?.to_vec();
                self.pair_start_code(guest, replace, &text);
            }
            cmd::PAIR_PIN => {
                let guest = r.bool()?;
                let replace = r.u32()?;
                let pin: [u8; 8] = r.arr()?;
                let ip: [u8; 16] = r.arr()?;
                let port = r.u16()?;
                let used = r.u32()?;
                let nonce: [u8; 16] = r.arr()?;
                let bname: [u8; 32] = r.arr()?;
                let beacon = wfas3_sys::Beacon {
                    addr: Addr { ip, port },
                    used,
                    nonce,
                    name: bname,
                };
                self.pair_start_pin(guest, replace, pin, beacon);
            }
            cmd::PAIR_CONFIRM => {
                let yes = r.bool()?;
                self.defer_or_run(Box::new(move |h| {
                    let _ = h.lib(|d, o| d.pair_confirm(yes, o));
                }));
            }
            cmd::PAIR_CANCEL => {
                self.defer_or_run(Box::new(|h| {
                    let _ = h.dev.pair_cancel();
                }));
            }
            cmd::BEACONS => {
                let on = r.bool()?;
                self.defer_or_run(Box::new(move |h| {
                    let _ = h.dev.beacons(on);
                }));
            }
            cmd::WATCH => {
                let pair = r.u32()?;
                let video = r.bool()?;
                let audio = r.bool()?;
                let control = r.bool()?;
                let h265 = r.bool()?;
                let w = r.u16()?;
                let hgt = r.u16()?;
                let fps = r.u16()?;
                self.r_watch(pair, video, audio, control, h265, w, hgt, fps);
            }
            cmd::STOP_WATCH => {
                let pair = r.u32()?;
                self.r_stop(pair);
            }
            cmd::RENAME => {
                let pair = r.u32()?;
                let name: [u8; 32] = r.arr()?;
                if let Some(g) = self.guests.get_mut(&pair) {
                    g.name = name;
                } else {
                    let _ = self.writer.set_name(pair, &name);
                    self.writer_poll();
                }
                self.pairs_changed();
            }
            cmd::REMOVE => {
                let pair = r.u32()?;
                if self.guests.contains_key(&pair) {
                    self.t_pair_gone(pair, 4);
                    self.r_pair_gone(pair);
                }
                self.defer_or_run(Box::new(move |h| {
                    let _ = h.lib(|d, o| d.pair_remove(pair, o));
                }));
            }
            cmd::KEEP_PAIR => {
                let _ = r.u32()?;
            }
            cmd::PERMISSION => {
                let pair = r.u32()?;
                let screen = r.u8()?;
                let control = r.u8()?;
                let limit = r.u8()?;
                let while_used = r.bool()?;
                self.t_set_permission(pair, screen, control, limit, while_used);
            }
            cmd::UNATTENDED => {
                let on = r.bool()?;
                self.t_set_unattended(on);
            }
            cmd::IN_USE => {
                let idle = r.u32()?;
                self.t_in_use(idle);
            }
            cmd::ANSWER => {
                let id = r.u64()?;
                let yes = r.bool()?;
                self.t_answer(id, yes);
            }
            cmd::CONTROL_YES => {
                let code = r.u16()?;
                self.t_control_yes(code);
            }
            cmd::CONTROL_NO => self.t_control_no(),
            cmd::CONTROL_REQUEST => {
                let pair = r.u32()?;
                self.r_control_request(pair);
            }
            cmd::CONTROL_RELEASE => {
                let pair = r.u32()?;
                self.r_control_release(pair);
            }
            cmd::INPUT => {
                let pair = r.u32()?;
                let kind = r.u8()?;
                let a = r.i32()?;
                let b = r.i32()?;
                self.r_input(pair, kind, a, b);
            }
            cmd::TEXT => {
                let pair = r.u32()?;
                let text = r.rest().to_vec();
                self.r_text(pair, &text);
            }
            cmd::KICK => {
                let viewer = r.u64()?;
                self.t_kick(viewer);
            }
            cmd::STOP_ALL => self.t_stop_all(7),
            cmd::PORTAL => {
                let viewer = r.u64()?;
                let ok = r.bool()?;
                self.t_portal(viewer, ok);
            }
            cmd::LOCKED => {
                let on = r.bool()?;
                self.t_locked(on);
            }
            cmd::GEOMETRY => self.t_geometry(r)?,
            cmd::DECODED => {
                let pair = r.u32()?;
                let bytes = r.u32()?;
                self.r_decoded(pair, bytes);
            }
            cmd::DECODER_ERROR => {
                let pair = r.u32()?;
                self.r_decoder_error(pair);
            }
            cmd::VIDEO_WANTED => {
                let pair = r.u32()?;
                let on = r.bool()?;
                self.r_video_wanted(pair, on);
            }
            cmd::PAUSED => {
                let pair = r.u32()?;
                let on = r.bool()?;
                self.r_paused(pair, on);
            }
            cmd::REACCEPT => {
                let pair = r.u32()?;
                self.t_reaccept(pair);
            }
            cmd::SWITCH => self.t_switch(),
            cmd::NETWORK_CHANGED => self.r_network_changed(),
            cmd::CONDITIONS_GONE => self.t_conditions_gone(),
            _ => {}
        }
        Some(())
    }

    fn window_open(&mut self, kind: u32, name: [u8; 32]) {
        let req = wfas3_sys::WindowReq {
            kind,
            name,
            ask: 1,
            perms: 0,
        };
        let mut code = [0u8; wc::CODE_LEN];
        let r = self.lib(|d, o| d.window_open(&req, &mut code, o));
        if r.is_err() {
            self.emit(Wr::new(ev::WINDOW_CLOSED).u32(0));
            zeroize::Zeroize::zeroize(&mut code);
            return;
        }
        self.window_open = true;
        let (text, qr) = if kind == crate::api::wfas::PAIR_PIN {
            (code[..wc::PIN_LEN].to_vec(), Vec::new())
        } else {
            let mut t = [0u8; wc::CODE_TEXT_LEN];
            let mut q = [0u8; wc::CODE_TEXT_LEN];
            let _ = wfas3_sys::code_format(&code, false, &mut t);
            let _ = wfas3_sys::code_format(&code, true, &mut q);
            let tn = t.iter().position(|&c| c == 0).unwrap_or(t.len());
            let qn = q.iter().position(|&c| c == 0).unwrap_or(q.len());
            let out = (t[..tn].to_vec(), q[..qn].to_vec());
            zeroize::Zeroize::zeroize(&mut t);
            zeroize::Zeroize::zeroize(&mut q);
            out
        };
        zeroize::Zeroize::zeroize(&mut code);
        self.emit(
            Wr::new(ev::WINDOW)
                .u8(u8::try_from(kind).unwrap_or(0))
                .str16(&text)
                .str16(&qr),
        );
        self.t_pairing_window();
    }

    fn pair_start_code(&mut self, guest: bool, replace: u32, text: &[u8]) {
        let mut code = [0u8; wc::CODE_LEN];
        if wfas3_sys::code_parse(text, &mut code).is_err() {
            self.emit(Wr::new(ev::PAIR_FAILED).u32(crate::api::wfas::PAIRF_WRONG).bool(false));
            return;
        }
        let name = self.name;
        self.defer_or_run(Box::new(move |h| {
            let req = wfas3_sys::PairReq(wfas3_sys::raw::wfas3_pair_req {
                kind: crate::api::wfas::PAIR_CODE,
                code,
                pin: [0; 8],
                beacon: wfas3_sys::Beacon {
                    addr: Addr::default(),
                    used: 0,
                    nonce: [0; 16],
                    name: [0; 32],
                },
                name,
                flags: if guest { crate::api::wfas::PAIR_GUEST } else { 0 },
                perms: 0,
                replace,
            });
            let _ = h.lib(|d, o| d.pair_start(&req, o));
        }));
    }

    fn pair_start_pin(&mut self, guest: bool, replace: u32, pin: [u8; 8], beacon: wfas3_sys::Beacon) {
        let name = self.name;
        self.defer_or_run(Box::new(move |h| {
            let req = wfas3_sys::PairReq(wfas3_sys::raw::wfas3_pair_req {
                kind: crate::api::wfas::PAIR_PIN,
                code: [0; 32],
                pin,
                beacon,
                name,
                flags: if guest { crate::api::wfas::PAIR_GUEST } else { 0 },
                perms: 0,
                replace,
            });
            let _ = h.lib(|d, o| d.pair_start(&req, o));
        }));
    }
}

/// One write of section 6.6 in the disk thread.
fn write_file(dir: &std::path::Path, tmp: &[u8], file: &[u8]) -> std::io::Result<()> {
    // The store opened the directory; a write uses the same steps.
    crate::store::write_in(dir, tmp, file)
}

/// A name cleaned for display (WFAS v3 13.2), up to its first NUL.
#[must_use]
pub fn clean_name(raw: &[u8; 32]) -> Vec<u8> {
    let mut t = [0u8; wc::NAME_TEXT_LEN];
    wfas3_sys::name_clean(raw, &mut t);
    let n = t.iter().position(|&c| c == 0).unwrap_or(t.len());
    t[..n].to_vec()
}
