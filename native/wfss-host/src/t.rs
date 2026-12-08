// The side of T: the listeners and the ingress (part 2), the sessions of the
// viewers (part 3), the media of all of them (part 4) and the control side
// (part 5), with the questions for the person and the values of the
// encoder.
//
// Copyright (c) 2026 Marco Morosi
// SPDX-License-Identifier: EUPL-1.2

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, SocketAddr, TcpStream, UdpSocket};

use wfss_core::consts::CONTROL_IN_USE_MS;
use wfss_core::control_t::{
    self, ControlTx, Grantable, Inject, Now, OtherKind, Policy, Question,
};
use wfss_core::geometry::{Layout, Monitor};
use wfss_core::ingress::{self, AnsweredChain, Ingress, Limits};
use wfss_core::keys::{Mac1Key, PairInfo, PairKeys, SessionKeys};
use wfss_core::media_t::{self, EncodedAudio, EncodedFrame, MediaTx, Slot, ViewerParams};
use wfss_core::secret::Secret;
use wfss_core::session::{self, Owned, Params, Role, Session};
use wfss_core::writer::Side;
use wfss_wire::ctl::{AudioParams, Config, Prefs, State};
use wfss_wire::hs::{InitPayload, Outcome, RespPayload, HELLO_LEN, INIT_LEN};
use wfss_wire::store::{Control, Limit, Permissions, Screen};

use crate::api::{Rd, Wr, ev, inject, notice, portal, question};
use crate::host::{Host, OsRng};
use crate::net::{Conn, Listener, Udp, UdpId, canon};
use crate::policy::{self, Admit, Caps, Maxima, PairView, Rate};
use crate::sys;

/// Port of the media of T (section 7.2).
pub const MEDIA_PORT: u16 = 14115;
/// Question ids of the pairing approvals; viewers use their connection id.
pub const ASK_BIT: u64 = 1 << 40;
/// Question ids of the control questions.
pub const CONTROL_BIT: u64 = 1 << 41;
/// The start of the estimate of a new viewer, bit/s.
const START_BPS: u64 = 4_000_000;
/// The pause after a no for the screen (section 40.1).
const PAUSE_MS: u64 = 60_000;
const PAUSE_LONG_MS: u64 = 600_000;

/// Where a connection of the ingress is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Hello,
    WaitChallenge,
    Init,
    WaitAnswer,
    Done,
}

/// A connection of the ingress.
pub struct TConn {
    conn: Conn,
    peer: IpAddr,
    local: IpAddr,
    buf: Vec<u8>,
    stage: Stage,
}

/// A pairing approval waiting for the person (WFAS v3 13.4).
pub struct AskInfo {
    ask: u32,
    guest: bool,
    code: u32,
    pin: bool,
    name: Vec<u8>,
    addr: IpAddr,
}

/// A viewer: the session of one R.
pub struct Viewer {
    pub id: u64,
    conn: Conn,
    pub pair: u32,
    pub guest: bool,
    session: Session,
    wake: Option<u64>,
    init: InitPayload,
    resp: RespPayload,
    keys_t2r: Secret<32>,
    keys_r2t: Secret<32>,
    own_index: u32,
    peer_index: u32,
    slot: Option<Slot>,
    waiting: bool,
    view_open: bool,
    peer: IpAddr,
    local: IpAddr,
    rate: Rate,
    prefs: Option<Prefs>,
    marked: bool,
    confirmed: bool,
    ended: bool,
}

impl Viewer {
    fn video(&self) -> bool {
        self.resp.session.is_some_and(|s| s.flows.video)
    }
    fn audio(&self) -> bool {
        self.resp.session.is_some_and(|s| s.flows.audio)
    }
    fn control(&self) -> bool {
        self.resp.session.is_some_and(|s| s.flows.control)
    }
}

/// The state of T.
pub struct TSide {
    pub caps: Caps,
    pub sharing: bool,
    pub listeners: Vec<Listener>,
    pub media_socks: Vec<(IpAddr, Udp)>,
    pub ingress: Option<Ingress>,
    pub ingress_dirty: bool,
    ingress_wake: Option<u64>,
    dirty_since: Option<u64>,
    views: Vec<PairView>,
    conns: BTreeMap<u64, TConn>,
    pub viewers: BTreeMap<u64, Viewer>,
    media: MediaTx,
    media_wake: Option<u64>,
    pub control: ControlTx,
    control_tick: u64,
    decided: BTreeMap<usize, (InitPayload, RespPayload)>,
    from_keys: BTreeMap<(usize, IpAddr, u16), u64>,
    enc: Option<Config>,
    configuration: u8,
    bitrate: u64,
    config_at: u64,
    audio_on: bool,
    audio: Option<AudioParams>,
    next_second: u64,
    screen_noes: BTreeMap<u32, Vec<u64>>,
    screen_pause: BTreeMap<u32, u64>,
    kicks: BTreeMap<u32, Vec<u64>>,
    asks: BTreeMap<u64, AskInfo>,
    geometry_pending: bool,
    last_capture: u64,
    last_position: u64,
    group_addr: Option<IpAddr>,
    viewers_sent: Vec<u8>,
    /// The last `ev::SWITCH` sent.
    pub(crate) switch_sent: Vec<u8>,
}

impl Default for TSide {
    fn default() -> Self {
        Self {
            caps: Caps::default(),
            sharing: false,
            listeners: Vec::new(),
            media_socks: Vec::new(),
            ingress: None,
            ingress_dirty: false,
            ingress_wake: None,
            dirty_since: None,
            views: Vec::new(),
            conns: BTreeMap::new(),
            viewers: BTreeMap::new(),
            media: MediaTx::new(),
            media_wake: None,
            control: ControlTx::new(),
            control_tick: 0,
            decided: BTreeMap::new(),
            from_keys: BTreeMap::new(),
            enc: None,
            configuration: 0,
            bitrate: 0,
            config_at: 0,
            audio_on: false,
            audio: None,
            next_second: 0,
            screen_noes: BTreeMap::new(),
            screen_pause: BTreeMap::new(),
            kicks: BTreeMap::new(),
            asks: BTreeMap::new(),
            geometry_pending: false,
            last_capture: 0,
            last_position: 0,
            group_addr: None,
            viewers_sent: Vec::new(),
            switch_sent: Vec::new(),
        }
    }
}

impl TSide {
    /// The connection belongs to T.
    #[must_use]
    pub fn owns(&self, conn: u64) -> bool {
        self.conns.contains_key(&conn) || self.viewers.contains_key(&conn)
    }
}

/// The media indices of the open sessions (section 22).
pub struct Idx {
    pub used: BTreeSet<u32>,
}

impl session::Indices for Idx {
    fn fresh(&mut self, previous: u32) -> u32 {
        loop {
            let mut b = [0u8; 4];
            if sys::random(&mut b).is_err() {
                continue;
            }
            let v = u32::from_be_bytes(b);
            if v != 0 && v != previous && !self.used.contains(&v) {
                self.used.insert(v);
                return v;
            }
        }
    }
}

fn now2() -> Now {
    Now {
        raw: sys::raw_ms(),
        boot: sys::boot_ms(),
    }
}

impl Host {
    pub(crate) fn used_indices(&self) -> BTreeSet<u32> {
        let mut s = BTreeSet::new();
        for v in self.t.viewers.values() {
            s.insert(v.session.indices().0);
            s.insert(v.own_index);
        }
        for i in self.r_indices() {
            s.insert(i);
        }
        s
    }

    pub(crate) fn t_wake(&self) -> Option<u64> {
        let mut w: Option<u64> = None;
        let mut m = |x: Option<u64>| {
            if let Some(x) = x {
                w = Some(w.map_or(x, |y: u64| y.min(x)));
            }
        };
        m(self.t.ingress_wake);
        m(self.t.media_wake);
        for v in self.t.viewers.values() {
            m(v.wake);
        }
        if !self.t.viewers.is_empty() || !self.t.asks.is_empty() {
            m(Some(self.t.control_tick));
            m(Some(self.t.next_second));
        }
        if self.t.ingress_dirty {
            m(Some(sys::raw_ms() + 200));
        }
        w
    }

    pub(crate) fn t_tick(&mut self) {
        let now = sys::raw_ms();
        if self.t.ingress_dirty && self.ready {
            self.t_rebuild_ingress(now);
        }
        if self.t.ingress_wake.is_some_and(|t| t <= now) {
            self.t.ingress_wake = None;
            self.t_ingress(None);
        }
        if self.t.media_wake.is_some_and(|t| t <= now) {
            self.t.media_wake = None;
            let acts = self.t.media.poll(now);
            self.t_media_actions(acts);
        }
        let due: Vec<u64> = self
            .t
            .viewers
            .iter()
            .filter(|(_, v)| v.wake.is_some_and(|t| t <= now))
            .map(|(k, _)| *k)
            .collect();
        for id in due {
            if let Some(v) = self.t.viewers.get_mut(&id) {
                v.wake = None;
            }
            self.t_session(id, None);
        }
        if now >= self.t.control_tick {
            self.t.control_tick = now + 50;
            self.t.control.poll(now2());
            self.t_control_actions();
        }
        if now >= self.t.next_second {
            self.t.next_second = now + 1000;
            self.t_second();
        }
    }

    // --------------------------------------------------------------- sharing

    pub(crate) fn t_caps(&mut self, r: &mut Rd<'_>) -> Option<()> {
        let old = self.t.caps;
        let c = Caps {
            native: (r.u16()?, r.u16()?),
            max_fps: r.u16()?.clamp(1, 144),
            max_bps: u64::from(r.u32()?).max(100_000),
            video: r.bool()?,
            audio: r.bool()?,
            control: r.bool()?,
            lock_signal: r.bool()?,
            whole_desktop: r.bool()?,
        };
        self.t.caps = c;
        if (old.whole_desktop, old.lock_signal) != (c.whole_desktop, c.lock_signal) {
            self.t.control.set_conditions(c.whole_desktop, c.lock_signal, now2());
            self.t_control_actions();
        }
        if old.native != c.native {
            self.t.geometry_pending = true;
        }
        self.t_audio_announce();
        self.t_encoder(old.native != c.native);
        Some(())
    }

    pub(crate) fn t_sharing(&mut self, on: bool) {
        if on == self.t.sharing {
            return;
        }
        let mut s = self.writer.settings().clone();
        s.sharing = on;
        let _ = self.writer.set_settings(&s);
        self.writer_poll();
        if on {
            self.t.sharing = true;
            self.t_open_sockets();
            self.t.ingress_dirty = true;
            self.t_audio_announce();
        } else {
            self.t.sharing = false;
            self.t_stop_all(0);
            // The sound encoder stops with the sharing: otherwise the next
            // sharing would never ask for it again (no AUDIO_ENCODER on).
            self.t_audio_announce();
            for (_, mut c) in std::mem::take(&mut self.t.conns) {
                c.conn.close(true);
            }
            self.t.listeners.clear();
            self.t.media_socks.clear();
            self.t.ingress = None;
            self.t.ingress_wake = None;
            self.emit(Wr::new(ev::SHARING).bool(false).u8(0));
        }
    }

    fn t_open_sockets(&mut self) {
        self.t.listeners.clear();
        self.t.media_socks.clear();
        let mut count = 0u8;
        for l in self.links.clone() {
            let sa = match l.ip {
                IpAddr::V6(v6) => SocketAddr::V6(std::net::SocketAddrV6::new(
                    v6,
                    wfss_core::consts::PORT,
                    0,
                    l.scope,
                )),
                v4 => SocketAddr::new(v4, wfss_core::consts::PORT),
            };
            if let Ok(li) = Listener::start(sa, self.tx.clone()) {
                self.t.listeners.push(li);
                count += 1;
            }
            let ms = SocketAddr::new(sa.ip(), MEDIA_PORT);
            let ms = match ms {
                SocketAddr::V6(mut v6) => {
                    v6.set_scope_id(l.scope);
                    SocketAddr::V6(v6)
                }
                v4 => v4,
            };
            if let Ok(u) = UdpSocket::bind(ms) {
                if self.writer.settings().dscp {
                    let _ = sys::sock::tos(&u, l.ip.is_ipv6(), 0x88);
                }
                let idx = u32::try_from(self.t.media_socks.len()).unwrap_or(u32::MAX);
                if let Ok(udp) = Udp::start(u, UdpId::MediaT(idx), self.tx.clone()) {
                    self.t.media_socks.push((l.ip, udp));
                }
            }
        }
        if count == 0 && !self.links.is_empty() {
            self.notice(notice::NO_PORT, 14114, "TCP 14114 cannot be opened");
        }
        self.emit(Wr::new(ev::SHARING).bool(true).u8(count));
    }

    pub(crate) fn t_links_changed(&mut self) {
        if !self.t.sharing {
            return;
        }
        // A session whose local address went away closes (23.1).
        let links = self.links.clone();
        let gone: Vec<u64> = self
            .t
            .viewers
            .values()
            .filter(|v| !links.iter().any(|l| l.ip == v.local))
            .map(|v| v.id)
            .collect();
        for id in gone {
            self.t_session(id, Some(session::Event::Close(0)));
        }
        self.t_open_sockets();
    }

    // --------------------------------------------------------------- ingress

    fn t_rebuild_ingress(&mut self, now: u64) {
        if !self.t.sharing {
            self.t.ingress_dirty = false;
            return;
        }
        let since = *self.t.dirty_since.get_or_insert(now);
        let quiet = self.t.conns.is_empty() && !self.writer.busy();
        if !quiet && now.saturating_sub(since) < 5000 {
            return;
        }
        if self.held.is_some() || self.writer.library_waiting() {
            return;
        }
        self.t.ingress_dirty = false;
        self.t.dirty_since = None;
        for (_, mut c) in std::mem::take(&mut self.t.conns) {
            c.conn.close(true);
        }
        let mut chains = Vec::new();
        let mut views = Vec::new();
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
            if info.suspect {
                continue;
            }
            let Ok(keys) = PairKeys::derive(&self.dev, pair) else {
                continue;
            };
            let guest = self.guests.get(&pair);
            let record = match guest {
                Some(g) => g.answers.duplicate(),
                None => match self.writer.record(pair, Side::Answers) {
                    Some(r) => r,
                    None => continue,
                },
            };
            let (screen, control) = self.perm(pair);
            chains.push(AnsweredChain {
                pair,
                statics: info.answers(),
                keys,
                record,
                guest: guest.is_some(),
            });
            views.push(PairView {
                pair,
                screen,
                control,
                guest: guest.is_some(),
                guest_used: guest.is_some_and(|g| g.used),
                paused: false,
                asking: false,
            });
        }
        let mut mac1 = Vec::new();
        for i in 0..256u32 {
            match Mac1Key::incoming(&self.dev, i) {
                Ok(Some(k)) => mac1.push(k),
                _ => break,
            }
        }
        let limits = Limits {
            mac1_rate: 20_000,
            tag_rate: 20_000,
            slow_rate: 20_000,
            handshake_rate: 20,
            queue: 64,
            slots: wfss_core::consts::SLOTS_MIN,
        };
        match Ingress::new(limits, chains, mac1, now) {
            Ok(i) => {
                self.t.ingress = Some(i);
                self.t.views = views;
                self.t.ingress_wake = Some(now);
            }
            Err(_) => {
                self.t.ingress = None;
            }
        }
    }

    /// The permissions in force of a pair: screen and control as levels.
    pub(crate) fn perm(&self, pair: u32) -> (u8, u8) {
        let p = self.permissions(pair);
        (
            match p.screen {
                Screen::Never => 0,
                Screen::Ask => 1,
                Screen::Always => 2,
            },
            match p.control {
                Control::Never => 0,
                Control::Ask => 1,
                Control::Unattended => 2,
            },
        )
    }

    /// The permissions in force of a pair; none for a pair not in the
    /// archive (a guest).
    pub(crate) fn permissions(&self, pair: u32) -> Permissions {
        self.writer.permission(pair).unwrap_or(Permissions::NONE)
    }

    fn chain_of(&self, pair: u32) -> Option<usize> {
        self.t.views.iter().position(|v| v.pair == pair)
    }

    /// One call into the ingress, with the decision of step 8 made on a
    /// snapshot of T.
    fn t_ingress(&mut self, ev: Option<ingress::Event<'_>>) {
        if self.t.ingress.is_none() {
            return;
        }
        let raw = sys::raw_ms();
        let boot = sys::boot_ms();
        // The views as they are now: pauses and questions.
        let mut views = self.t.views.clone();
        for v in &mut views {
            v.paused = self.t.screen_pause.get(&v.pair).is_some_and(|&u| boot < u);
            v.asking = self.t.viewers.values().any(|x| x.pair == v.pair && x.waiting && !x.view_open);
            if let Some(g) = self.guests.get(&v.pair) {
                v.guest_used = g.used;
            }
            let (s, c) = self.perm(v.pair);
            v.screen = s;
            v.control = c;
        }
        let admitted = self.t.viewers.values().filter(|v| !v.ended).count();
        let mut admit = Admit {
            chains: &views,
            sharing: self.t.sharing,
            viewers: admitted,
            max_viewers: usize::from(self.writer.settings().max_viewers),
            grant: self.t.control.holder().is_some(),
            caps: self.t.caps,
            audio: self.t.audio,
            used_indices: self.used_indices(),
            made: BTreeMap::new(),
        };
        let mut rng = OsRng;
        let Some(ing) = self.t.ingress.as_mut() else {
            return;
        };
        let mut cx = ingress::Ctx {
            dev: &self.dev,
            rng: &mut rng,
            admission: &mut admit,
            raw,
            boot,
        };
        let acts = match &ev {
            Some(e) => ing.handle(&mut cx, e),
            None => ing.poll(&mut cx),
        };
        let made = std::mem::take(&mut admit.made);
        drop(admit);
        self.t.decided.extend(made);
        self.t_ingress_actions(acts);
    }

    fn t_ingress_actions(&mut self, acts: Vec<ingress::Action>) {
        let mut again: Vec<(u64, bool)> = Vec::new();
        for a in acts {
            match a {
                ingress::Action::Challenge { conn, bytes } => {
                    if let Some(c) = self.t.conns.get_mut(&conn) {
                        c.conn.send(bytes.to_vec());
                        if c.stage == Stage::WaitChallenge {
                            c.stage = Stage::Init;
                            // Bytes that came early are the Init's start.
                        }
                    }
                }
                ingress::Action::Close { conn, silent } => {
                    if let Some(mut c) = self.t.conns.remove(&conn) {
                        c.conn.close(silent);
                    }
                }
                ingress::Action::Write {
                    write,
                    chain,
                    record,
                    advancing,
                } => {
                    let Some(pair) = self.t.views.get(chain).map(|v| v.pair) else {
                        again.push((write, false));
                        continue;
                    };
                    if let Some(g) = self.guests.get_mut(&pair) {
                        g.answers = record.duplicate();
                        again.push((write, true));
                    } else if self
                        .writer
                        .write_chain(pair, Side::Answers, write, &record, advancing, sys::raw_ms())
                        .is_err()
                    {
                        again.push((write, false));
                    }
                }
                ingress::Action::Dirty { chain, record } => {
                    if let Some(pair) = self.t.views.get(chain).map(|v| v.pair) {
                        if let Some(g) = self.guests.get_mut(&pair) {
                            g.answers = record.duplicate();
                        } else {
                            let _ = self.writer.dirty_chain(pair, Side::Answers, &record);
                        }
                    }
                }
                ingress::Action::Refuse { conn, bytes } => {
                    if let Some(c) = self.t.conns.get_mut(&conn) {
                        c.conn.send(bytes.to_vec());
                        c.stage = Stage::Done;
                    }
                }
                ingress::Action::Resp {
                    conn,
                    bytes,
                    outcome,
                } => {
                    if let Some(c) = self.t.conns.get_mut(&conn) {
                        c.conn.send(bytes.to_vec());
                        c.stage = Stage::Done;
                    }
                    let advanced = matches!(
                        outcome,
                        Outcome::Accepted
                            | Outcome::Waiting
                            | Outcome::Busy
                            | Outcome::NotAllowed
                            | Outcome::NothingInCommon
                    );
                    if advanced
                        && let Some(c) = self.t.conns.get(&conn)
                    {
                        let _ = c;
                    }
                }
                ingress::Action::Session { conn, chain, keys } => {
                    self.t_new_viewer(conn, chain, &keys);
                }
                ingress::Action::Alarm { chain } => {
                    if let Some(pair) = self.t.views.get(chain).map(|v| v.pair) {
                        self.t_unattended_alarm(pair);
                        self.emit(Wr::new(ev::ALARM).u32(pair).u8(2));
                        self.defer_or_run(Box::new(move |h| {
                            let _ = h.lib(|d, o| d.ext_suspect(pair, o));
                        }));
                    }
                }
                ingress::Action::Wake { at } => {
                    self.t.ingress_wake = Some(self.t.ingress_wake.map_or(at, |w| w.min(at)));
                }
            }
        }
        self.writer_poll();
        for (write, ok) in again {
            let now = sys::raw_ms();
            self.t_ingress(Some(ingress::Event::WriteDone {
                write,
                ok,
                started: now,
                ended: now,
            }));
        }
    }

    pub(crate) fn t_write_done(&mut self, write: u64, ok: bool, started: u64, ended: u64) {
        self.t_ingress(Some(ingress::Event::WriteDone {
            write,
            ok,
            started,
            ended,
        }));
    }

    pub(crate) fn t_accepted(&mut self, stream: TcpStream, peer: SocketAddr, local: SocketAddr, at: u64) {
        let peer_ip = canon(peer.ip());
        let local_ip = canon(local.ip());
        let interface_ok = self.links.iter().any(|l| l.ip == local_ip);
        if !self.t.sharing || self.t.ingress.is_none() {
            let _ = sys::sock::linger_zero(&stream);
            return;
        }
        let id = self.id();
        let Some(conn) = Conn::spawn(id, stream, self.tx.clone()) else {
            return;
        };
        self.t.conns.insert(
            id,
            TConn {
                conn,
                peer: peer_ip,
                local: local_ip,
                buf: Vec::new(),
                stage: Stage::Hello,
            },
        );
        self.t_ingress(Some(ingress::Event::Arrive {
            conn: id,
            peer: crate::net::ip_of(peer_ip),
            local: crate::net::ip_of(local_ip),
            local_port: local.port(),
            interface_ok,
            at,
        }));
    }

    pub(crate) fn t_bytes(&mut self, conn: u64, data: &[u8], at: u64) {
        if self.t.viewers.contains_key(&conn) {
            self.t_session(conn, Some(session::Event::Bytes(data)));
            return;
        }
        let Some(c) = self.t.conns.get_mut(&conn) else {
            return;
        };
        let mut evs: Vec<u8> = Vec::new();
        match c.stage {
            Stage::Hello | Stage::Init => {
                c.buf.extend_from_slice(data);
            }
            Stage::WaitChallenge | Stage::WaitAnswer => {
                evs.push(2);
            }
            Stage::Done => return,
        }
        let mut hello: Option<[u8; HELLO_LEN]> = None;
        let mut init: Option<Box<[u8; INIT_LEN]>> = None;
        if c.stage == Stage::Hello && c.buf.len() >= HELLO_LEN {
            let mut h = [0u8; HELLO_LEN];
            h.copy_from_slice(&c.buf[..HELLO_LEN]);
            let extra = c.buf.len() > HELLO_LEN;
            c.buf.clear();
            c.stage = Stage::WaitChallenge;
            hello = Some(h);
            if extra {
                evs.push(2);
            }
        } else if c.stage == Stage::Init && c.buf.len() >= INIT_LEN {
            let mut b = Box::new([0u8; INIT_LEN]);
            b.copy_from_slice(&c.buf[..INIT_LEN]);
            let extra = c.buf.len() > INIT_LEN;
            zeroize::Zeroize::zeroize(&mut c.buf);
            c.buf.clear();
            c.stage = Stage::WaitAnswer;
            init = Some(b);
            if extra {
                evs.push(2);
            }
        }
        if let Some(h) = hello {
            self.t_ingress(Some(ingress::Event::Hello {
                conn,
                bytes: &h,
                at,
            }));
        }
        if let Some(b) = init {
            self.t_ingress(Some(ingress::Event::Init {
                conn,
                bytes: &b,
                at,
            }));
        }
        for _ in evs {
            self.t_ingress(Some(ingress::Event::Extra { conn, at }));
        }
    }

    pub(crate) fn t_closed(&mut self, conn: u64) {
        if self.t.viewers.contains_key(&conn) {
            self.t_session(conn, Some(session::Event::PeerClosed));
            return;
        }
        if self.t.conns.contains_key(&conn) {
            self.t_ingress(Some(ingress::Event::PeerClosed { conn }));
            if let Some(mut c) = self.t.conns.remove(&conn) {
                c.conn.close(false);
            }
        }
    }

    // ---------------------------------------------------------------- viewers

    fn t_new_viewer(&mut self, conn: u64, chain: usize, keys: &SessionKeys) {
        let Some(tc) = self.t.conns.remove(&conn) else {
            return;
        };
        let Some(view) = self.t.views.get(chain).copied() else {
            return;
        };
        let Some((init, resp)) = self.t.decided.remove(&chain) else {
            return;
        };
        let Some(params) = Params::from_handshake(Role::T, &init, &resp, view.guest) else {
            return;
        };
        let mut idx = Idx {
            used: self.used_indices(),
        };
        let mut rng = OsRng;
        let mut cx = session::Ctx {
            rng: &mut rng,
            indices: &mut idx,
            raw: sys::raw_ms(),
            writable: tc.conn.writable(),
        };
        let Ok(session) = Session::new(params, keys, &mut cx) else {
            let mut c = tc.conn;
            c.close(true);
            return;
        };
        let s = tc.conn.stream();
        let _ = sys::sock::rcvbuf(s, 65_536);
        let _ = sys::sock::window_clamp(s, 65_535);
        let _ = sys::sock::notsent_lowat(s, 512);
        if self.writer.settings().dscp {
            let _ = sys::sock::tos(s, tc.local.is_ipv6(), 0xB8);
        }
        let waiting = resp.outcome == Outcome::Waiting;
        let own_index = resp.session.map_or(0, |x| x.media_index);
        let peer_index = init.media_index;
        let pair = view.pair;
        let guest = view.guest;
        let control_perm = Policy::of(&self.permissions(pair));
        let can = Grantable {
            control: resp.session.is_some_and(|x| x.flows.control),
            guest,
            view_open: !waiting,
        };
        let _ = self
            .t
            .control
            .add(conn, u64::from(pair), keys.code(), can, control_perm);
        // At the Resp of a new session, the session of the same chain not
        // yet confirmed closes with BYE 0 (section 26).
        let old: Vec<u64> = self
            .t
            .viewers
            .values()
            .filter(|v| v.pair == pair && !v.confirmed)
            .map(|v| v.id)
            .collect();
        self.t.viewers.insert(
            conn,
            Viewer {
                id: conn,
                conn: tc.conn,
                pair,
                guest,
                session,
                wake: Some(sys::raw_ms()),
                init,
                resp,
                keys_t2r: Secret::new(*keys.med_t2r()),
                keys_r2t: Secret::new(*keys.med_r2t()),
                own_index,
                peer_index,
                slot: None,
                waiting,
                view_open: !waiting,
                peer: tc.peer,
                local: tc.local,
                rate: Rate::new(START_BPS),
                prefs: None,
                marked: false,
                confirmed: false,
                ended: false,
            },
        );
        for o in old {
            self.t_session(o, Some(session::Event::Close(0)));
        }
        self.defer_or_run(Box::new(move |h| {
            let _ = h.lib(|d, o| d.ext_session(pair, wfas3_sys::consts::EXT_HANDSHAKE, o));
        }));
        self.defer_or_run(Box::new(move |h| {
            let _ = h.lib(|d, o| d.ext_session(pair, wfas3_sys::consts::EXT_OPEN, o));
        }));
        if waiting {
            if self.t.control.ask(conn, OtherKind::Screen, now2()).is_err() {
                self.t_refuse_view(conn);
            }
            self.t_control_actions();
        } else {
            self.t_admit_media(conn);
        }
        self.t_send_entry_key(conn);
        self.t_session(conn, None);
        self.t_viewers_changed();
    }

    fn t_admit_media(&mut self, id: u64) {
        let caps = self.t.caps;
        let Some(v) = self.t.viewers.get_mut(&id) else {
            return;
        };
        v.view_open = true;
        let Some(sess) = v.resp.session else {
            return;
        };
        let local_idx = self
            .t
            .media_socks
            .iter()
            .position(|(ip, _)| *ip == v.local)
            .unwrap_or(usize::MAX);
        let key = (local_idx, v.peer, v.init.media_port);
        let n = self.t.from_keys.len() as u64 + 1;
        let from = *self.t.from_keys.entry(key).or_insert(n);
        let (origin, position_origin) = v.session.origins();
        let d = if sess.flows.video {
            sess.video_datagram
        } else {
            wfss_wire::media::DATAGRAM_MIN
        };
        let p = ViewerParams {
            d,
            video: sess.flows.video,
            audio: sess.flows.audio,
            peer_index: v.peer_index,
            own_index: v.own_index,
            from,
            origin,
            position_origin,
            max_bps: caps.max_bps,
            can_join: v.init.multicast && self.writer.settings().multicast,
        };
        match self
            .t
            .media
            .add_viewer(p, v.keys_t2r.expose(), v.keys_r2t.expose())
        {
            Ok((slot, acts)) => {
                v.slot = Some(slot);
                self.t_media_actions(acts);
            }
            Err(_) => {
                self.t_session(id, Some(session::Event::Close(2)));
                return;
            }
        }
        self.t.control.view_opened(id);
        self.t_audio_announce();
        self.t_encoder(true);
        self.t_viewers_changed();
    }

    fn t_refuse_view(&mut self, id: u64) {
        let Some(v) = self.t.viewers.get_mut(&id) else {
            return;
        };
        let pair = v.pair;
        let _ = v.session.queue(Owned::ViewState(2));
        self.t_screen_no(pair);
        self.t_session(id, Some(session::Event::Close(3)));
    }

    fn t_screen_no(&mut self, pair: u32) {
        let boot = sys::boot_ms();
        let noes = self.t.screen_noes.entry(pair).or_default();
        noes.retain(|&t| boot.saturating_sub(t) < PAUSE_LONG_MS);
        noes.push(boot);
        let until = if noes.len() >= 3 {
            boot + PAUSE_LONG_MS
        } else {
            boot + PAUSE_MS
        };
        self.t.screen_pause.insert(pair, until);
        self.emit(Wr::new(ev::PAUSE).u32(pair).u64(until.saturating_sub(boot)));
    }

    /// One call into the session of a viewer.
    fn t_session(&mut self, id: u64, ev: Option<session::Event<'_>>) {
        let used = self.used_indices();
        let Some(v) = self.t.viewers.get_mut(&id) else {
            return;
        };
        let mut idx = Idx { used };
        let mut rng = OsRng;
        let mut cx = session::Ctx {
            rng: &mut rng,
            indices: &mut idx,
            raw: sys::raw_ms(),
            writable: v.conn.writable(),
        };
        let acts = match &ev {
            Some(e) => v.session.handle(&mut cx, e),
            None => v.session.poll(&mut cx),
        };
        self.t_session_actions(id, acts);
    }

    fn t_session_actions(&mut self, id: u64, acts: Vec<session::Action>) {
        for a in acts {
            let Some(v) = self.t.viewers.get_mut(&id) else {
                return;
            };
            let pair = v.pair;
            match a {
                session::Action::Send(rec) => {
                    v.conn.send(rec.to_vec());
                }
                session::Action::RecordIn(r) => {
                    self.t.control.record(id, &r, now2());
                    if let (Some(slot), Some((_, rtt))) = (v.slot, r.pong) {
                        let acts = self
                            .t
                            .media
                            .handle(sys::raw_ms(), &media_t::Event::Rtt { viewer: slot, ms: rtt })
                            .unwrap_or_default();
                        self.t_media_actions(acts);
                    }
                }
                session::Action::Frame(f) => self.t_frame(id, f),
                session::Action::Confirm { fingerprint } => {
                    v.confirmed = true;
                    let guest = v.guest;
                    if let Some(g) = self.guests.get_mut(&pair) {
                        g.used = true;
                    }
                    if let Some(chain) = self.chain_of(pair) {
                        self.t_ingress(Some(ingress::Event::Confirmed { chain, fingerprint }));
                    }
                    if !guest {
                        // One session per chain (section 26).
                        let old: Vec<u64> = self
                            .t
                            .viewers
                            .values()
                            .filter(|x| x.pair == pair && x.id != id && !x.ended)
                            .map(|x| x.id)
                            .collect();
                        for o in old {
                            self.t_session(o, Some(session::Event::Close(0)));
                        }
                    }
                }
                session::Action::Bye6 => {
                    if let Some(chain) = self.chain_of(pair) {
                        self.t_ingress(Some(ingress::Event::Bye6 { chain }));
                    }
                }
                session::Action::EntryKey(k) => self.entry_key_in(true, id, pair, &k),
                session::Action::EntryKeyAck(h) => {
                    self.defer_or_run(Box::new(move |host| {
                        let _ = host.lib(|d, o| d.ext_entry_ack_in(pair, &h, o));
                    }));
                }
                session::Action::Forget => {
                    self.defer_or_run(Box::new(move |host| {
                        let _ = host.lib(|d, o| d.ext_forget_in(pair, o));
                    }));
                }
                session::Action::MediaKeys(k) => {
                    v.own_index = k.rx_index;
                    v.peer_index = k.tx_index;
                    v.keys_t2r = Secret::new(*k.tx_key.expose());
                    v.keys_r2t = Secret::new(*k.rx_key.expose());
                    if let Some(slot) = v.slot {
                        let acts = self
                            .t
                            .media
                            .handle(sys::raw_ms(), &media_t::Event::MediaKeys { viewer: slot, keys: &k })
                            .unwrap_or_default();
                        self.t_media_actions(acts);
                    }
                }
                session::Action::Ended(end) => {
                    self.t_viewer_ended(id, end);
                    return;
                }
                session::Action::Wake { at } => {
                    v.wake = Some(v.wake.map_or(at, |w| w.min(at)));
                }
            }
        }
    }

    fn t_frame(&mut self, id: u64, f: Owned) {
        let Some(v) = self.t.viewers.get_mut(&id) else {
            return;
        };
        let slot = v.slot;
        match f {
            Owned::AudioAck(e) => {
                if let Some(slot) = slot {
                    let acts = self
                        .t
                        .media
                        .handle(sys::raw_ms(), &media_t::Event::AudioAck { viewer: slot, epoch: e })
                        .unwrap_or_default();
                    self.t_media_actions(acts);
                }
            }
            Owned::GroupAck { group, epoch } => {
                if let Some(slot) = slot {
                    let acts = self
                        .t
                        .media
                        .handle(
                            sys::raw_ms(),
                            &media_t::Event::GroupAck {
                                viewer: slot,
                                group,
                                epoch,
                            },
                        )
                        .unwrap_or_default();
                    self.t_media_actions(acts);
                }
            }
            Owned::Prefs(p) => {
                v.prefs = Some(p);
                self.t_encoder(false);
            }
            other => {
                self.t.control.frame(id, &other, now2());
                self.t_control_actions();
            }
        }
    }

    fn t_viewer_ended(&mut self, id: u64, end: session::End) {
        let Some(mut v) = self.t.viewers.remove(&id) else {
            return;
        };
        v.ended = true;
        let silent = matches!(end, session::End::Tag);
        v.conn.close(silent);
        let now = sys::raw_ms();
        if let Some(slot) = v.slot {
            let acts = self.t.media.remove_viewer(now, slot);
            self.t_media_actions(acts);
        }
        self.t.control.remove(id, now2());
        self.t_control_actions();
        // A question of the screen withdrawn counts as a no (40.1).
        if v.waiting && !v.view_open {
            self.t.control.answered(id, now2());
        }
        let pair = v.pair;
        self.defer_or_run(Box::new(move |h| {
            let _ = h.lib(|d, o| d.ext_session(pair, wfas3_sys::consts::EXT_CLOSED, o));
        }));
        self.t_encoder(true);
        self.t_viewers_changed();
    }

    pub(crate) fn t_stop_all(&mut self, reason: u8) {
        let ids: Vec<u64> = self.t.viewers.keys().copied().collect();
        for id in ids {
            if reason == 7 {
                self.t_kick(id);
            } else {
                self.t_session(id, Some(session::Event::Close(reason)));
            }
        }
    }

    pub(crate) fn t_kick(&mut self, id: u64) {
        let Some(pair) = self.t.viewers.get(&id).map(|v| v.pair) else {
            return;
        };
        self.t_session(id, Some(session::Event::Close(7)));
        // Removing starts the pause of 60 s, also with permission 2; the
        // second removal in 10 minutes proposes to lower (section 26).
        let boot = sys::boot_ms();
        self.t.screen_pause.insert(pair, boot + PAUSE_MS);
        let k = self.t.kicks.entry(pair).or_default();
        k.retain(|&t| boot.saturating_sub(t) < PAUSE_LONG_MS);
        k.push(boot);
        if k.len() >= 2 {
            self.emit(
                Wr::new(ev::NOTICE)
                    .u16(notice::PROPOSE_LOWER)
                    .u32(pair)
                    .str16(b"screen"),
            );
        }
    }

    pub(crate) fn t_pair_gone(&mut self, pair: u32, reason: u8) {
        let ids: Vec<u64> = self
            .t
            .viewers
            .values()
            .filter(|v| v.pair == pair)
            .map(|v| v.id)
            .collect();
        for id in ids {
            self.t_session(id, Some(session::Event::Close(reason)));
        }
    }

    fn t_send_entry_key(&mut self, id: u64) {
        let Some(v) = self.t.viewers.get(&id) else {
            return;
        };
        if v.guest {
            return;
        }
        let pair = v.pair;
        let mut key = [0u8; 32];
        let mut hash = [0u8; 8];
        if let Ok(true) = self.dev.ext_entry_key_out(pair, &mut key, &mut hash)
            && let Some(v) = self.t.viewers.get_mut(&id)
        {
            let _ = v.session.send_entry_key(&key);
        }
        zeroize::Zeroize::zeroize(&mut key);
    }

    pub(crate) fn t_entry_keys(&mut self) {
        let ids: Vec<u64> = self.t.viewers.keys().copied().collect();
        for id in ids {
            self.t_send_entry_key(id);
        }
    }

    /// An entry key received in a session (section 19.9): written, then
    /// `ENTRY_KEY_ACK`.
    pub(crate) fn entry_key_in(&mut self, t_side: bool, id: u64, pair: u32, k: &Secret<32>) {
        let key = *k.expose();
        let mut digest = [0u8; 32];
        let _ = wfas3_sys::tp::sha256(&key, &mut digest);
        let mut hash = [0u8; 8];
        hash.copy_from_slice(&digest[..8]);
        self.defer_or_run(Box::new(move |h| {
            let mut key = key;
            let r = h.lib(|d, o| d.ext_entry_key_in(pair, &key, o));
            zeroize::Zeroize::zeroize(&mut key);
            if r.is_ok() {
                h.after_held(Box::new(move |h| {
                    if t_side {
                        h.t_session(id, Some(session::Event::EntryKeyWritten(hash)));
                    } else {
                        h.r_entry_written(pair, hash);
                    }
                }));
            }
        }));
    }

    pub(crate) fn t_viewers_changed(&mut self) {
        let holder = self.t.control.holder();
        let mut w = Wr::new(ev::VIEWERS).u8(u8::try_from(self.t.viewers.len()).unwrap_or(255));
        type Row = (u64, u32, bool, bool, bool, bool, bool, IpAddr);
        let list: Vec<Row> = self
            .t
            .viewers
            .values()
            .map(|v| {
                (
                    v.id,
                    v.pair,
                    v.guest,
                    v.view_open,
                    holder == Some(v.id),
                    holder == Some(v.id) && self.t.control.unattended(v.id),
                    v.audio(),
                    v.peer,
                )
            })
            .collect();
        for (id, pair, guest, open, ctl, unattended, audio, peer) in list {
            let name = self.pair_name(pair);
            w = w
                .u64(id)
                .u32(pair)
                .bool(guest)
                .bool(open)
                .bool(ctl)
                .bool(unattended)
                .bool(audio)
                .str16(&name)
                .str16(peer.to_string().as_bytes());
        }
        if w.0 != self.t.viewers_sent {
            self.t.viewers_sent.clone_from(&w.0);
            self.emit(w);
        }
    }

    // ------------------------------------------------------------------ media

    pub(crate) fn t_media(&mut self, sock: u32, from: SocketAddr, data: &[u8]) {
        let ip = canon(from.ip());
        let key = (sock as usize, ip, from.port());
        let Some(&k) = self.t.from_keys.get(&key) else {
            return;
        };
        let acts = self
            .t
            .media
            .handle(sys::raw_ms(), &media_t::Event::Datagram { from: k, dg: data })
            .unwrap_or_default();
        self.t_media_actions(acts);
    }

    fn viewer_of(&self, slot: Slot) -> Option<u64> {
        self.t
            .viewers
            .values()
            .find(|v| v.slot == Some(slot))
            .map(|v| v.id)
    }

    fn t_media_actions(&mut self, acts: Vec<media_t::Action>) {
        for a in acts {
            match a {
                media_t::Action::Send { viewer, dg } => {
                    let Some(id) = self.viewer_of(viewer) else {
                        continue;
                    };
                    let Some(v) = self.t.viewers.get(&id) else {
                        continue;
                    };
                    if let Some((_, u)) = self.t.media_socks.iter().find(|(ip, _)| *ip == v.local) {
                        let _ = u.sock.send_to(&dg, SocketAddr::new(v.peer, v.init.media_port));
                    }
                }
                media_t::Action::Config { viewer, config } => {
                    if let Some(id) = self.viewer_of(viewer)
                        && let Some(v) = self.t.viewers.get_mut(&id)
                    {
                        let _ = v.session.queue(Owned::Config(config));
                    }
                }
                media_t::Action::AudioParams { viewer, params } => {
                    if let Some(id) = self.viewer_of(viewer)
                        && let Some(v) = self.t.viewers.get_mut(&id)
                    {
                        let _ = v.session.queue(Owned::AudioParams(params));
                    }
                }
                media_t::Action::AudioEpoch(p) => {
                    self.t.audio = Some(p);
                    self.emit(
                        Wr::new(ev::AUDIO_ENCODER)
                            .bool(true)
                            .u8(p.epoch)
                            .u8(p.channels)
                            .u8(p.frame_ms)
                            .u32(p.bitrate),
                    );
                }
                media_t::Action::Encode {
                    keyframe,
                    still,
                    extra,
                } => {
                    self.emit(
                        Wr::new(ev::ENCODE)
                            .bool(keyframe)
                            .bool(still)
                            .bool(extra),
                    );
                }
                media_t::Action::TooLarge => {}
                media_t::Action::Report {
                    viewer,
                    report,
                    rtt_us,
                } => {
                    let max = self.t.caps.max_bps;
                    let Some(id) = self.viewer_of(viewer) else {
                        continue;
                    };
                    let est = match self.t.viewers.get_mut(&id) {
                        Some(v) => v.rate.report(&report, rtt_us, max),
                        None => continue,
                    };
                    let acts = self
                        .t
                        .media
                        .handle(sys::raw_ms(), &media_t::Event::Estimate { viewer, bps: est })
                        .unwrap_or_default();
                    self.t_media_actions(acts);
                }
                media_t::Action::Marked { viewer, on } => {
                    if let Some(id) = self.viewer_of(viewer)
                        && let Some(v) = self.t.viewers.get_mut(&id)
                    {
                        v.marked = on;
                    }
                }
                media_t::Action::Bye4(slot) => {
                    if let Some(id) = self.viewer_of(slot) {
                        self.t_session(id, Some(session::Event::Close(4)));
                    }
                }
                media_t::Action::SendGroup(dg) => {
                    if let (Some(g), Some((_, u))) = (self.t.group_addr, self.t.media_socks.first()) {
                        let _ = u.sock.set_multicast_ttl_v4(1);
                        let _ = u.sock.send_to(&dg, SocketAddr::new(g, MEDIA_PORT));
                    }
                }
                media_t::Action::Group { viewer, record } => {
                    let b = record.bytes();
                    let mut a = [0u8; 16];
                    a.copy_from_slice(&b[82..98]);
                    self.t.group_addr = Some(if b[81] == 4 {
                        IpAddr::from([a[12], a[13], a[14], a[15]])
                    } else {
                        IpAddr::from(a)
                    });
                    if let Some(id) = self.viewer_of(viewer)
                        && let Some(v) = self.t.viewers.get_mut(&id)
                    {
                        let _ = v.session.queue(Owned::Group(Box::new(*b)));
                    }
                }
                media_t::Action::Path { viewer, on } => {
                    if let Some(id) = self.viewer_of(viewer)
                        && let Some(v) = self.t.viewers.get_mut(&id)
                    {
                        let _ = v.session.queue(Owned::Path(u8::from(on)));
                    }
                }
                media_t::Action::Wake { at } => {
                    self.t.media_wake = Some(self.t.media_wake.map_or(at, |w| w.min(at)));
                }
            }
        }
    }

    pub(crate) fn t_video(&mut self, config: u8, keyframe: bool, droppable: bool, capture: u64, mut data: Vec<u8>) {
        let Some(cfg) = self.t.enc else {
            zeroize::Zeroize::zeroize(&mut data);
            return;
        };
        if cfg.configuration != config || data.is_empty() {
            zeroize::Zeroize::zeroize(&mut data);
            return;
        }
        if keyframe {
            let level = wfss_core::encoder::level(&cfg, 16);
            policy::set_level(cfg.codec, &mut data, level);
        }
        let prepared = wfss_core::encoder::prepare(&cfg, keyframe, &data);
        zeroize::Zeroize::zeroize(&mut data);
        let Ok(mut frame) = prepared else {
            // Not what R takes: ask for a keyframe at the next instant.
            return;
        };
        self.t.last_capture = capture;
        let ef = EncodedFrame {
            config,
            keyframe,
            droppable: droppable && !keyframe,
            capture,
            data: &frame,
            skip: 0,
        };
        let acts = self
            .t
            .media
            .handle(sys::raw_ms(), &media_t::Event::Frame(&ef))
            .unwrap_or_default();
        zeroize::Zeroize::zeroize(&mut frame);
        self.t_media_actions(acts);
        if keyframe && self.t.geometry_pending {
            self.t.geometry_pending = false;
            self.t.control.video_started(now2());
            self.t_control_actions();
        }
    }

    pub(crate) fn t_audio(&mut self, epoch: u8, position: u64, capture: u64, data: &[u8]) {
        let Some(p) = self.t.media.audio() else {
            return;
        };
        if p.epoch != epoch {
            return;
        }
        let target = usize::from(p.a).saturating_sub(56);
        let Some(mut opus) = policy::opus_pad(data, target) else {
            return;
        };
        self.t.last_position = position;
        let ea = EncodedAudio {
            epoch,
            position,
            capture,
            opus: &opus,
        };
        let acts = self
            .t
            .media
            .handle(sys::raw_ms(), &media_t::Event::Audio(&ea))
            .unwrap_or_default();
        zeroize::Zeroize::zeroize(&mut opus);
        self.t_media_actions(acts);
    }

    fn t_audio_announce(&mut self) {
        let want = self.t.caps.audio && self.t.sharing;
        if want && !self.t.audio_on {
            self.t.audio_on = true;
            let min_d = self
                .t
                .viewers
                .values()
                .filter(|v| v.view_open && v.audio())
                .map(|v| v.init.max_datagram)
                .min()
                .unwrap_or(1400);
            let epoch = self.t.audio.map_or(0, |a| a.epoch.wrapping_add(1));
            let p = policy::audio_for(epoch, min_d);
            let acts = self
                .t
                .media
                .handle(sys::raw_ms(), &media_t::Event::Announce(p))
                .unwrap_or_default();
            self.t_media_actions(acts);
        } else if !want && self.t.audio_on {
            self.t.audio_on = false;
            self.emit(Wr::new(ev::AUDIO_ENCODER).bool(false).u8(0).u8(0).u8(0).u32(0));
        }
    }

    /// The values of the encoder for the viewers that count (section 26):
    /// a new CONFIG when the sizes, the fps or the codec change, at most
    /// every 2 s unless `force` (a viewer entered or left, the geometry).
    fn t_encoder(&mut self, force: bool) {
        let now = sys::raw_ms();
        let maxima: Vec<Maxima> = self
            .t
            .viewers
            .values()
            .filter(|v| v.view_open && v.video() && v.slot.is_some())
            .map(|v| {
                let mut m = Maxima {
                    width: v.init.max_width,
                    height: v.init.max_height,
                    fps: v.init.max_fps,
                    bps: v.rate.estimate * 9 / 10,
                };
                if let Some(p) = v.prefs {
                    if p.fps.mode == 1 && p.fps.max != 0 {
                        let f = u16::try_from(p.fps.max).unwrap_or(u16::MAX);
                        m.fps = if m.fps == 0 { f } else { m.fps.min(f) };
                    }
                    if p.bitrate.mode == 1 && p.bitrate.max != 0 {
                        m.bps = m.bps.min(u64::from(p.bitrate.max));
                    }
                    if p.scale.mode == 1 && p.scale.max != 0 && p.scale.max < 100 {
                        let s = p.scale.max.max(10);
                        let (w, h) = self.t.caps.native;
                        m.width = m.width.min(u16::try_from(u32::from(w) * s / 100).unwrap_or(w));
                        m.height = m.height.min(u16::try_from(u32::from(h) * s / 100).unwrap_or(h));
                    }
                }
                m
            })
            .collect();
        let next = self.t.configuration.wrapping_add(1);
        let Some((mut cfg, bitrate)) = policy::encoder_values(&self.t.caps, &maxima, next) else {
            if self.t.enc.take().is_some() {
                self.emit(Wr::new(ev::ENCODER).bool(false).u8(0).u8(0).u16(0).u16(0).u16(0).u32(0).u8(0));
            }
            return;
        };
        let changed = self.t.enc.is_none_or(|c| {
            (c.width, c.height, c.fps, c.codec, c.rotation)
                != (cfg.width, cfg.height, cfg.fps, cfg.codec, cfg.rotation)
        });
        if changed && (force || self.t.enc.is_none() || now.saturating_sub(self.t.config_at) >= 2000) {
            self.t.configuration = next;
            cfg.configuration = next;
            self.t.enc = Some(cfg);
            self.t.config_at = now;
            self.t.bitrate = bitrate;
            let level = wfss_core::encoder::level(&cfg, 16);
            self.emit(
                Wr::new(ev::ENCODER)
                    .bool(true)
                    .u8(cfg.configuration)
                    .u8(cfg.codec)
                    .u16(cfg.width)
                    .u16(cfg.height)
                    .u16(cfg.fps)
                    .u32(u32::try_from(bitrate).unwrap_or(u32::MAX))
                    .u8(level),
            );
            let rhythm = self
                .t
                .viewers
                .values()
                .any(|v| v.view_open && v.control());
            let mut acts = self
                .t
                .media
                .handle(now, &media_t::Event::Config(cfg))
                .unwrap_or_default();
            acts.extend(
                self.t
                    .media
                    .handle(
                        now,
                        &media_t::Event::Rate {
                            fps: cfg.fps,
                            rhythm,
                        },
                    )
                    .unwrap_or_default(),
            );
            self.t_media_actions(acts);
        } else if self.t.enc.is_some() {
            let old = self.t.bitrate.max(1);
            let diff = bitrate.abs_diff(old);
            if diff * 10 > old {
                self.t.bitrate = bitrate;
                self.emit(Wr::new(ev::BITRATE).u32(u32::try_from(bitrate).unwrap_or(u32::MAX)));
            }
        }
    }

    /// Every second: STATE and CLOCK to every viewer with the media
    /// admitted (sections 19.6, 19.7), the bitrate, the pauses that ended.
    fn t_second(&mut self) {
        self.t_encoder(false);
        let boot = sys::boot_ms();
        self.t.screen_pause.retain(|_, u| *u > boot);
        let Some(cfg) = self.t.enc else {
            self.t_second_audio_only();
            return;
        };
        let native_w = u32::from(self.t.caps.native.0.max(1));
        let scale = u8::try_from((u32::from(cfg.width) * 100 / native_w).clamp(10, 100)).unwrap_or(100);
        let audio_bps = self.t.media.audio().map_or(0, |a| a.bitrate);
        let ids: Vec<u64> = self.t.viewers.keys().copied().collect();
        for id in ids {
            let Some(v) = self.t.viewers.get_mut(&id) else {
                continue;
            };
            if !v.view_open || v.slot.is_none() {
                continue;
            }
            let (o_inst, o_pos) = v.session.origins();
            let st = State {
                video_bitrate: u32::try_from(self.t.bitrate).unwrap_or(u32::MAX),
                fps: cfg.fps,
                scale,
                flags: if v.marked { 0x04 } else { 0 },
                width: cfg.width,
                height: cfg.height,
                bandwidth: u32::try_from(v.rate.estimate).unwrap_or(u32::MAX),
                audio_bitrate: if v.audio() { audio_bps } else { 0 },
                loss: v.rate.loss_permille.min(1000),
                rtt: v.rate.rtt_100us,
            };
            let _ = v.session.queue(Owned::State(st));
            let _ = v.session.queue(Owned::Clock {
                video: self.t.last_capture.wrapping_add(o_inst),
                audio: self.t.last_position.wrapping_add(o_pos),
            });
        }
    }

    fn t_second_audio_only(&mut self) {
        let ids: Vec<u64> = self.t.viewers.keys().copied().collect();
        for id in ids {
            let Some(v) = self.t.viewers.get_mut(&id) else {
                continue;
            };
            if !v.view_open || v.slot.is_none() {
                continue;
            }
            let (_, o_pos) = v.session.origins();
            let _ = v.session.queue(Owned::Clock {
                video: 0,
                audio: self.t.last_position.wrapping_add(o_pos),
            });
        }
    }

    // --------------------------------------------------------------- control

    pub(crate) fn t_control_actions(&mut self) {
        let acts = self.t.control.take();
        for a in acts {
            match a {
                control_t::Action::Send { viewer, frame } => {
                    if let Some(v) = self.t.viewers.get_mut(&viewer) {
                        let _ = v.session.queue(frame);
                    }
                }
                control_t::Action::Close { viewer, reason } => {
                    self.t_session(viewer, Some(session::Event::Close(reason)));
                }
                control_t::Action::Show(q) => self.t_show(q),
                control_t::Action::Hide(q) => {
                    let id = match q {
                        Question::Control(v) => CONTROL_BIT | v,
                        Question::Other(i) => i,
                    };
                    self.emit(Wr::new(ev::QUESTION_HIDE).u64(id));
                }
                control_t::Action::Expired(id) => self.t_answer_inner(id, false),
                control_t::Action::Refused(id) => self.t_answer_inner(id, false),
                control_t::Action::OpenPortal(v) => {
                    self.emit(Wr::new(ev::PORTAL).u64(v).u8(portal::OPEN).u8(0));
                }
                control_t::Action::ClosePortal(v) => {
                    self.emit(Wr::new(ev::PORTAL).u64(v).u8(portal::CLOSE).u8(0));
                }
                control_t::Action::Granted(v) => {
                    self.emit(Wr::new(ev::PORTAL).u64(v).u8(portal::GRANTED).u8(1));
                    self.t_viewers_changed();
                }
                control_t::Action::Ended { viewer, state } => {
                    self.emit(Wr::new(ev::PORTAL).u64(viewer).u8(portal::ENDED).u8(state));
                    self.t_viewers_changed();
                }
                control_t::Action::Inject { viewer, input } => self.t_inject(viewer, input),
                control_t::Action::VideoWanted { viewer, on } => {
                    if let Some(slot) = self.t.viewers.get(&viewer).and_then(|v| v.slot) {
                        let acts = self
                            .t
                            .media
                            .handle(sys::raw_ms(), &media_t::Event::VideoWanted { viewer: slot, on })
                            .unwrap_or_default();
                        self.t_media_actions(acts);
                    }
                }
                control_t::Action::PermissionLowered(pair) => {
                    let pair = u32::try_from(pair).unwrap_or(u32::MAX);
                    if let Some(p) = self.writer.permission(pair) {
                        let never = Permissions {
                            screen: p.screen,
                            ..Permissions::NONE
                        };
                        let _ = self.writer.set_permission(pair, &never);
                        self.writer_poll();
                    }
                    self.emit(Wr::new(ev::PORTAL).u64(u64::from(pair)).u8(portal::LOWERED).u8(0));
                    self.pairs_changed();
                }
                control_t::Action::ProposeLowering(pair) => {
                    self.emit(
                        Wr::new(ev::NOTICE)
                            .u16(notice::PROPOSE_LOWER)
                            .u32(u32::try_from(pair).unwrap_or(u32::MAX))
                            .str16(b"control"),
                    );
                }
            }
        }
    }

    fn t_inject(&mut self, viewer: u64, input: Inject) {
        let w = Wr::new(ev::INJECT).u64(viewer);
        let w = match input {
            Inject::Pointer(p) => w
                .u8(inject::POINTER)
                .u32(p.stream)
                .u32(p.x)
                .u32(p.y),
            Inject::Button { code, down } => w.u8(inject::BUTTON).u16(code).bool(down),
            Inject::Scroll { v, h } => w
                .u8(inject::SCROLL)
                .i32(i32::from(v))
                .i32(i32::from(h)),
            Inject::Key { code, down } => w.u8(inject::KEY).u16(code).bool(down),
            Inject::Text(t) => w.u8(inject::TEXT).str16(t.as_str().as_bytes()),
        };
        self.emit(w);
    }

    fn t_show(&mut self, q: Question) {
        match q {
            Question::Control(v) => {
                let Some(pair) = self.t.viewers.get(&v).map(|x| x.pair) else {
                    return;
                };
                let name = self.pair_name(pair);
                let code = self.pair_code(pair);
                // While T watches the screen of R (the other chain of the
                // same pair), the question says so (31.2).
                let watching = self.r_watching(pair);
                self.emit(
                    Wr::new(ev::QUESTION)
                        .u64(CONTROL_BIT | v)
                        .u8(question::CONTROL)
                        .u32(pair)
                        .bool(false)
                        .bool(watching)
                        .str16(&name)
                        .str16(&code)
                        .str16(b""),
                );
            }
            Question::Other(id) if id & ASK_BIT != 0 => {
                let Some(a) = self.t.asks.get(&id) else {
                    return;
                };
                let kind = if a.guest {
                    question::GUEST
                } else {
                    question::PAIRING
                };
                let code = if a.pin {
                    format!("{:06}", a.code).into_bytes()
                } else {
                    Vec::new()
                };
                let w = Wr::new(ev::QUESTION)
                    .u64(id)
                    .u8(kind)
                    .u32(a.ask)
                    .bool(self.t.caps.audio)
                    .bool(false)
                    .str16(&a.name)
                    .str16(&code)
                    .str16(a.addr.to_string().as_bytes());
                self.emit(w);
            }
            Question::Other(id) => {
                let Some(v) = self.t.viewers.get(&id) else {
                    return;
                };
                let pair = v.pair;
                let audio = v.audio();
                let name = self.pair_name(pair);
                let code = self.pair_code(pair);
                self.emit(
                    Wr::new(ev::QUESTION)
                        .u64(id)
                        .u8(question::SCREEN)
                        .u32(pair)
                        .bool(audio)
                        .bool(false)
                        .str16(&name)
                        .str16(&code)
                        .str16(b""),
                );
            }
        }
    }

    /// A pairing approval (WFAS3_EV_PAIR_ASK): in the queue of the questions
    /// of the device (section 30.8).
    pub(crate) fn t_pair_ask(&mut self, i: &crate::host::Info) {
        let id = ASK_BIT | u64::from(i.ask);
        let name = crate::host::clean_name(&i.name);
        let addr = canon(IpAddr::from(i.addr.ip));
        let pin = i.code <= 999_999 && i.code != 0;
        self.t.asks.insert(
            id,
            AskInfo {
                ask: i.ask,
                guest: i.pflags & crate::api::wfas::PAIR_GUEST != 0,
                code: i.code,
                pin,
                name,
                addr,
            },
        );
        let kind = if i.pflags & crate::api::wfas::PAIR_GUEST != 0 {
            OtherKind::Guest
        } else {
            OtherKind::Pairing
        };
        if self.t.control.ask(id, kind, now2()).is_err() {
            self.t_answer_inner(id, false);
        }
        self.t_control_actions();
        self.t_pairing_window();
    }

    /// Section 24.4: no new frame while a pairing window or an approval is
    /// open.
    pub(crate) fn t_pairing_window(&mut self) {
        let on = self.window_open || !self.t.asks.is_empty();
        let acts = self
            .t
            .media
            .handle(sys::raw_ms(), &media_t::Event::Pairing(on))
            .unwrap_or_default();
        self.t_media_actions(acts);
    }

    pub(crate) fn t_answer(&mut self, id: u64, yes: bool) {
        self.t.control.answered(id, now2());
        self.t_answer_inner(id, yes);
        self.t_control_actions();
    }

    fn t_answer_inner(&mut self, id: u64, yes: bool) {
        if let Some(a) = self.t.asks.remove(&id) {
            let ask = a.ask;
            let guest = a.guest;
            self.defer_or_run(Box::new(move |h| {
                let _ = h.lib(|d, o| d.pair_answer(ask, yes, 0, guest, o));
            }));
            self.t_pairing_window();
            return;
        }
        if !self.t.viewers.contains_key(&id) {
            return;
        }
        if yes {
            if let Some(v) = self.t.viewers.get_mut(&id) {
                let _ = v.session.queue(Owned::ViewState(1));
            }
            self.t_admit_media(id);
        } else {
            self.t_refuse_view(id);
        }
    }

    pub(crate) fn t_control_yes(&mut self, code: u16) {
        match self.t.control.yes(code, now2()) {
            Ok(true) | Err(_) => {}
            Ok(false) => self.notice(notice::PERMISSION_LOWERED, 0, "wrong code"),
        }
        self.t_control_actions();
    }

    pub(crate) fn t_control_no(&mut self) {
        let _ = self.t.control.no_answer(now2());
        self.t_control_actions();
    }

    pub(crate) fn t_portal(&mut self, viewer: u64, ok: bool) {
        let _ = if ok {
            self.t.control.portal_accepted(viewer, now2())
        } else {
            self.t.control.portal_refused(viewer, now2())
        };
        self.t_control_actions();
    }

    pub(crate) fn t_locked(&mut self, on: bool) {
        self.t.control.set_locked(on, now2());
        self.t_control_actions();
    }

    pub(crate) fn t_switch(&mut self) {
        self.t.control.switch(now2());
        self.t_control_actions();
    }

    pub(crate) fn t_conditions_gone(&mut self) {
        self.t.control.conditions_gone(now2());
        self.t_control_actions();
    }

    pub(crate) fn t_reaccept(&mut self, pair: u32) {
        self.t.screen_pause.remove(&pair);
        self.t.screen_noes.remove(&pair);
        let _ = self.t.control.reaccept(u64::from(pair), now2());
        self.t_control_actions();
    }

    pub(crate) fn t_geometry(&mut self, r: &mut Rd<'_>) -> Option<()> {
        let n = r.u8()?;
        let mut mons = Vec::new();
        for _ in 0..n {
            mons.push(Monitor {
                stream: r.u32()?,
                x: r.i32()?,
                y: r.i32()?,
                w: r.u32()?,
                h: r.u32()?,
            });
        }
        if let Ok(layout) = Layout::new(&mons) {
            self.t.control.geometry(layout, now2());
            self.t.geometry_pending = true;
            self.t_control_actions();
        }
        Some(())
    }

    /// The permissions of a pair from the application: screen, control
    /// (0, 1, 2), the limit of byte 790 and bit 0 of byte 791. A state that
    /// is not canonical (section 6.5) is made so by lowering. Section 32.3:
    /// during control only what lowers passes, field by field.
    pub(crate) fn t_set_permission(
        &mut self,
        pair: u32,
        screen: u8,
        control: u8,
        limit: u8,
        while_used: bool,
    ) {
        if self.guests.contains_key(&pair) || self.writer.permission(pair).is_none() {
            return;
        }
        let old = self.permissions(pair);
        let control = match control {
            0 => Control::Never,
            1 => Control::Ask,
            _ => Control::Unattended,
        };
        let mut p = Permissions {
            screen: match screen {
                0 => Screen::Never,
                1 => Screen::Ask,
                _ => Screen::Always,
            },
            control,
            limit: Limit::from_level(limit).unwrap_or(Limit::Minutes30),
            while_used,
        };
        if control == Control::Never {
            p.limit = Limit::Minutes30;
        }
        if control != Control::Unattended {
            p.while_used = false;
        }
        let new_policy = Policy::of(&p);
        let old_policy = Policy::of(&old);
        let raising = level_of_screen(p.screen) > level_of_screen(old.screen)
            || new_policy.raises(&old_policy);
        if raising && self.t.control.holder().is_some() {
            self.notice(notice::PERMISSION_LOWERED, pair, "settings are locked during control");
            return;
        }
        let _ = self.writer.set_permission(pair, &p);
        self.writer_poll();
        // What restricts holds at once in the machine too; a raise when
        // its write succeeded (`t_permission_in_force`).
        let in_force = Policy::of(&self.permissions(pair));
        let _ = self
            .t
            .control
            .set_permission(u64::from(pair), in_force, now2());
        self.t_control_actions();
        if p.screen == Screen::Never && old.screen != Screen::Never {
            self.t_pair_gone(pair, 3);
        }
        self.pairs_changed();
        self.t_viewers_changed();
    }

    pub(crate) fn t_permission_in_force(&mut self, pair: u32) {
        let p = Policy::of(&self.permissions(pair));
        let _ = self.t.control.set_permission(u64::from(pair), p, now2());
        self.t_control_actions();
    }

    /// The switch of control without confirmation from the person (section
    /// 28.1). Turned off it holds at once; turned on, only when its write
    /// succeeded (section 6.6, `WAct::SettingsDone`), and never during a
    /// grant (section 32.3).
    pub(crate) fn t_set_unattended(&mut self, on: bool) {
        if on && !self.writer.unattended_in_force() && self.t.control.holder().is_some() {
            self.notice(notice::PERMISSION_LOWERED, 0, "settings are locked during control");
            self.switch_changed();
            return;
        }
        let mut s = self.writer.settings().clone();
        s.unattended = on;
        let _ = self.writer.set_settings(&s);
        self.writer_poll();
        if !on {
            self.t_switch_in_force();
        }
        self.switch_changed();
    }

    /// The switch of control without confirmation in force, to the machine.
    pub(crate) fn t_switch_in_force(&mut self) {
        let on = self.writer.unattended_in_force();
        let _ = self.t.control.set_unattended(on, now2());
        self.t_control_actions();
        self.t_viewers_changed();
    }

    /// The switch to the application: in force, and as it will be written.
    pub(crate) fn switch_changed(&mut self) {
        let w = Wr::new(ev::SWITCH)
            .bool(self.writer.unattended_in_force())
            .bool(self.writer.settings().unattended);
        if w.0 != self.t.switch_sent {
            self.t.switch_sent.clone_from(&w.0);
            self.emit(w);
        }
    }

    /// The last physical input of this device, from the application
    /// (section 28.1): in use while younger than `CONTROL_IN_USE_MS`, and
    /// always when it cannot be told.
    pub(crate) fn t_in_use(&mut self, idle_ms: u32) {
        let in_use = idle_ms == u32::MAX || u64::from(idle_ms) < CONTROL_IN_USE_MS;
        self.t.control.set_in_use(in_use);
    }

    /// An alarm of the keys of a pair, or the pair marked suspect: its
    /// control without confirmation goes back to "ask" (section 28.1), a
    /// restriction that holds at once.
    pub(crate) fn t_unattended_alarm(&mut self, pair: u32) {
        let Some(p) = self.writer.permission_image(pair) else {
            return;
        };
        if p.control != Control::Unattended {
            return;
        }
        let ask = Permissions {
            control: Control::Ask,
            while_used: false,
            ..p
        };
        let _ = self.writer.set_permission(pair, &ask);
        self.writer_poll();
        let in_force = Policy::of(&self.permissions(pair));
        let _ = self
            .t
            .control
            .set_permission(u64::from(pair), in_force, now2());
        self.t_control_actions();
        self.notice(
            notice::UNATTENDED_LOWERED,
            pair,
            "the keys of this device may have been copied: its control without confirmation is off",
        );
        self.pairs_changed();
    }
}

fn level_of_screen(s: Screen) -> u8 {
    match s {
        Screen::Never => 0,
        Screen::Ask => 1,
        Screen::Always => 2,
    }
}
