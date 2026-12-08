// The side of R: the machine of each chain that this device opens (section
// 17, wfss_core::outbound), its connections, the sessions (part 3), the
// media (part 4) and the control of R (part 5).
//
// Copyright (c) 2026 Marco Morosi
// SPDX-License-Identifier: EUPL-1.2

use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV6, TcpStream, UdpSocket};

use wfss_core::addr::Ip;
use wfss_core::control_r::Input;
use wfss_core::keys::{PairInfo, SessionKeys};
use wfss_core::media_r::{self, MediaRx, RxParams};
use wfss_core::outbound::{self, AttemptId, End, Outbound};
use wfss_core::session::{self, Owned, Params, Role, Session};
use wfss_core::writer::Side;
use wfss_wire::hs::{Flows, InitPayload, Outcome, RespPayload};
use wfss_wire::media::{GroupAddr, flags};

use crate::api::{Wr, ev, input, notice, watch};
use crate::host::{Host, OsRng};
use crate::net::{Conn, Udp, UdpId, canon};
use crate::policy::copy_init;
use crate::sys;
use crate::t::{Idx, MEDIA_PORT};

/// The machine of one chain that this device opens.
pub struct ROut {
    ob: Outbound,
    wake: Option<u64>,
    init: Option<InitPayload>,
    guest: bool,
    sock: Option<UdpSocket>,
    port: u16,
    search: Option<AttemptId>,
}

/// A connection of R before its session.
pub struct RConn {
    attempt: AttemptId,
    pair: u32,
    conn: Option<Conn>,
}

/// A session of R.
pub struct RSess {
    #[allow(dead_code)]
    pair: u32,
    conn_id: u64,
    conn: Conn,
    session: Session,
    wake: Option<u64>,
    media: MediaRx,
    media_wake: Option<u64>,
    udp: Option<Udp>,
    group: Option<Udp>,
    t_ip: IpAddr,
    local: IpAddr,
    own_index: u32,
    control_sent: Vec<u8>,
}

#[derive(Default)]
pub struct RSide {
    outs: BTreeMap<u32, ROut>,
    conns: BTreeMap<u64, RConn>,
    sess: BTreeMap<u32, RSess>,
}

fn end_code(e: End) -> (u8, u8) {
    match e {
        End::Session => (0, 0),
        End::Answered(o) => (
            1,
            match o {
                Outcome::Accepted => 0,
                Outcome::Busy => 1,
                Outcome::NotAllowed => 2,
                Outcome::NothingInCommon => 3,
                Outcome::Waiting => 4,
                Outcome::Suspect => 5,
                Outcome::ChainBusy => 6,
            },
        ),
        End::Alarm => (2, 0),
        End::Blocked => (3, 0),
        End::Unusable => (4, 0),
        End::Refused => (5, 0),
        End::WriteFailed => (6, 0),
        End::TimeUp => (7, 0),
        End::Stopped => (8, 0),
        End::BadRequest => (9, 0),
    }
}

fn session_end_code(e: session::End) -> (u8, u8) {
    match e {
        session::End::ByeSent(r) => (1, r),
        session::End::ByeReceived(r) => (2, r),
        session::End::NoBye(r) => (3, r),
        session::End::Tag => (4, 0),
        session::End::PeerClosed => (5, 0),
        session::End::NoFirstRecord => (6, 0),
        session::End::Failed => (7, 0),
    }
}

impl Host {
    pub(crate) fn r_indices(&self) -> Vec<u32> {
        let mut v: Vec<u32> = self.r.sess.values().map(|s| s.session.indices().0).collect();
        v.extend(self.r.sess.values().map(|s| s.own_index));
        v.extend(
            self.r
                .outs
                .values()
                .filter_map(|o| o.init.as_ref().map(|i| i.media_index)),
        );
        v
    }

    pub(crate) fn r_wake(&self) -> Option<u64> {
        let mut w: Option<u64> = None;
        let mut m = |x: Option<u64>| {
            if let Some(x) = x {
                w = Some(w.map_or(x, |y: u64| y.min(x)));
            }
        };
        for o in self.r.outs.values() {
            m(o.wake);
        }
        for s in self.r.sess.values() {
            m(s.wake);
            m(s.media_wake);
        }
        w
    }

    pub(crate) fn r_tick(&mut self) {
        let now = sys::raw_ms();
        let due: Vec<u32> = self
            .r
            .outs
            .iter()
            .filter(|(_, o)| o.wake.is_some_and(|t| t <= now))
            .map(|(k, _)| *k)
            .collect();
        for p in due {
            if let Some(o) = self.r.outs.get_mut(&p) {
                o.wake = None;
            }
            self.r_out(p, None);
        }
        let due: Vec<u32> = self
            .r
            .sess
            .iter()
            .filter(|(_, s)| s.wake.is_some_and(|t| t <= now))
            .map(|(k, _)| *k)
            .collect();
        for p in due {
            if let Some(s) = self.r.sess.get_mut(&p) {
                s.wake = None;
            }
            self.r_session(p, None);
        }
        let due: Vec<u32> = self
            .r
            .sess
            .iter()
            .filter(|(_, s)| s.media_wake.is_some_and(|t| t <= now))
            .map(|(k, _)| *k)
            .collect();
        for p in due {
            let acts = match self.r.sess.get_mut(&p) {
                Some(s) => {
                    s.media_wake = None;
                    s.media.poll(now)
                }
                None => continue,
            };
            self.r_media_actions(p, acts);
        }
    }

    // ----------------------------------------------------------------- watch

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn r_watch(
        &mut self,
        pair: u32,
        video: bool,
        audio: bool,
        control: bool,
        h265: bool,
        w: u16,
        h: u16,
        fps: u16,
    ) {
        if !self.ready {
            return;
        }
        if self.r.sess.contains_key(&pair) {
            return;
        }
        let guest = self.guests.contains_key(&pair);
        let Ok(info) = PairInfo::read(&self.dev, pair) else {
            return;
        };
        if info.suspect {
            self.emit(Wr::new(ev::WATCH).u32(pair).u8(watch::ENDED).u8(3).u8(0).u64(0));
            return;
        }
        if !self.r.outs.contains_key(&pair) {
            let record = if let Some(g) = self.guests.get(&pair) {
                g.opens.duplicate()
            } else {
                match self.writer.record(pair, Side::Opens) {
                    Some(r) => r,
                    None => return,
                }
            };
            self.r.outs.insert(
                pair,
                ROut {
                    ob: Outbound::new(pair, record),
                    wake: None,
                    init: None,
                    guest,
                    sock: None,
                    port: 0,
                    search: None,
                },
            );
        }
        // The media socket of R, so that its port goes into the Init; it
        // is bound to the local address of the connection at the session
        // (23.1).
        let sock = UdpSocket::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0))
            .or_else(|_| UdpSocket::bind(SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), 0)));
        let Ok(sock) = sock else {
            self.notice(notice::NO_PORT, 0, "no UDP port for the media");
            return;
        };
        let port = sock.local_addr().map(|a| a.port()).unwrap_or(0);
        let mut idx = Idx {
            used: self.used_indices(),
        };
        let media_index = session::Indices::fresh(&mut idx, 0);
        let video = video || !audio;
        let init = InitPayload {
            flows: Flows {
                video,
                audio,
                control: control && video && !guest,
            },
            h265,
            max_width: w.clamp(16, 8192),
            max_height: h.clamp(16, 8192),
            max_fps: if control && (1..10).contains(&fps) { 10 } else { fps },
            max_datagram: 1400,
            media_index,
            media_port: port,
            multicast: self.writer.settings().multicast,
            confirmation: [0; 16],
        };
        let request = copy_init(&init);
        if let Some(o) = self.r.outs.get_mut(&pair) {
            o.init = Some(init);
            o.sock = Some(sock);
            o.port = port;
        }
        self.emit(Wr::new(ev::WATCH).u32(pair).u8(watch::LOOKING).u8(0).u8(0).u64(0));
        self.r_out(pair, Some(outbound::Event::Gesture { request }));
    }

    pub(crate) fn r_stop(&mut self, pair: u32) {
        if self.r.sess.contains_key(&pair) {
            self.r_session(pair, Some(session::Event::Close(0)));
        }
        if self.r.outs.contains_key(&pair) {
            self.r_out(pair, Some(outbound::Event::Stop));
        }
    }

    pub(crate) fn r_stop_all(&mut self) {
        let pairs: Vec<u32> = self.r.outs.keys().copied().collect();
        for p in pairs {
            self.r_stop(p);
        }
    }

    pub(crate) fn r_network_changed(&mut self) {
        let pairs: Vec<u32> = self.r.outs.keys().copied().collect();
        for p in pairs {
            self.r_out(p, Some(outbound::Event::NetworkChanged));
        }
    }

    pub(crate) fn r_watching(&self, pair: u32) -> bool {
        self.r.sess.contains_key(&pair)
    }

    pub(crate) fn r_pair_gone(&mut self, pair: u32) {
        if self.r.sess.contains_key(&pair) {
            self.r_session(pair, Some(session::Event::Close(8)));
        }
        if let Some(o) = self.r.outs.get(&pair) {
            let _ = o;
            self.r_out(pair, Some(outbound::Event::Stop));
        }
        self.r.outs.remove(&pair);
        let gone: Vec<u64> = self
            .r
            .conns
            .iter()
            .filter(|(_, c)| c.pair == pair)
            .map(|(k, _)| *k)
            .collect();
        for g in gone {
            if let Some(c) = self.r.conns.remove(&g)
                && let Some(mut conn) = c.conn
            {
                conn.close(false);
            }
        }
    }

    /// One call into the machine of the chain of `pair`.
    fn r_out(&mut self, pair: u32, ev: Option<outbound::Event<'_>>) {
        let raw = sys::raw_ms();
        let boot = sys::boot_ms();
        let mut rng = OsRng;
        let Some(o) = self.r.outs.get_mut(&pair) else {
            return;
        };
        let mut cx = outbound::Ctx {
            dev: &self.dev,
            rng: &mut rng,
            raw,
            boot,
        };
        let acts = match &ev {
            Some(e) => o.ob.handle(&mut cx, e),
            None => o.ob.poll(&mut cx),
        };
        self.r_out_actions(pair, acts);
    }

    fn conn_of(&self, attempt: AttemptId) -> Option<u64> {
        self.r
            .conns
            .iter()
            .find(|(_, c)| c.attempt == attempt)
            .map(|(k, _)| *k)
    }

    fn r_out_actions(&mut self, pair: u32, acts: Vec<outbound::Action>) {
        let mut again: Vec<(u64, bool)> = Vec::new();
        for a in acts {
            match a {
                outbound::Action::Write {
                    write,
                    record,
                    advancing,
                } => {
                    let guest = self.r.outs.get(&pair).is_some_and(|o| o.guest);
                    if guest {
                        if let Some(g) = self.guests.get_mut(&pair) {
                            g.opens = record.duplicate();
                        }
                        again.push((write, true));
                    } else if self
                        .writer
                        .write_chain(pair, Side::Opens, write, &record, advancing, sys::raw_ms())
                        .is_err()
                    {
                        again.push((write, false));
                    }
                }
                outbound::Action::Search { attempt } => {
                    if let Some(o) = self.r.outs.get_mut(&pair) {
                        o.search = Some(attempt);
                    }
                    self.defer_or_run(Box::new(move |h| {
                        let r = h.lib(|d, o| d.find(pair, true, o));
                        if matches!(r, Err(wfas3_sys::Error::Full)) {
                            h.r_found(pair, None);
                        }
                    }));
                }
                outbound::Action::Connect {
                    attempt,
                    addr,
                    port,
                } => {
                    let id = self.id();
                    let ip: IpAddr = match addr {
                        Ip::V4(a) => IpAddr::V4(Ipv4Addr::from(a)),
                        Ip::V6(a) => IpAddr::V6(Ipv6Addr::from(a)),
                    };
                    let sa = match ip {
                        IpAddr::V6(v6) => {
                            let scope = self
                                .links
                                .iter()
                                .find(|l| l.contains(ip))
                                .map_or(0, |l| l.scope);
                            SocketAddr::V6(SocketAddrV6::new(v6, port, 0, scope))
                        }
                        v4 => SocketAddr::new(v4, port),
                    };
                    self.r.conns.insert(
                        id,
                        RConn {
                            attempt,
                            pair,
                            conn: None,
                        },
                    );
                    crate::net::connect(id, sa, self.tx.clone());
                }
                outbound::Action::Send { attempt, bytes } => {
                    if let Some(id) = self.conn_of(attempt)
                        && let Some(c) = self.r.conns.get(&id).and_then(|c| c.conn.as_ref())
                    {
                        c.send(bytes);
                    }
                }
                outbound::Action::Close { attempt } => {
                    if let Some(id) = self.conn_of(attempt)
                        && let Some(c) = self.r.conns.remove(&id)
                        && let Some(mut conn) = c.conn
                    {
                        conn.close(false);
                    }
                }
                outbound::Action::Session {
                    attempt,
                    keys,
                    payload,
                    leftover,
                } => self.r_new_session(pair, attempt, &keys, &payload, &leftover),
                outbound::Action::Bye6 { attempt, keys } => {
                    if let Some(id) = self.conn_of(attempt)
                        && let Some(c) = self.r.conns.remove(&id)
                        && let Some(mut conn) = c.conn
                    {
                        if let Ok(rec) = session::bye6_record(&keys) {
                            conn.send(rec.to_vec());
                        }
                        conn.close(false);
                    }
                }
                outbound::Action::Alarm => {
                    self.t_unattended_alarm(pair);
                    self.emit(Wr::new(ev::ALARM).u32(pair).u8(1));
                    self.defer_or_run(Box::new(move |h| {
                        let _ = h.lib(|d, o| d.ext_suspect(pair, o));
                    }));
                }
                outbound::Action::Unusable => {
                    self.notice(notice::UNUSABLE, pair, "pair again with this device");
                }
                outbound::Action::Retrying { at } => {
                    let wait = at.saturating_sub(sys::raw_ms());
                    self.emit(Wr::new(ev::WATCH).u32(pair).u8(watch::RETRYING).u8(0).u8(0).u64(wait));
                }
                outbound::Action::Ended { why } => {
                    let (a, b) = end_code(why);
                    if why != End::Session {
                        if let Some(o) = self.r.outs.get_mut(&pair) {
                            o.sock = None;
                            o.init = None;
                        }
                        self.emit(Wr::new(ev::WATCH).u32(pair).u8(watch::ENDED).u8(a).u8(b).u64(0));
                    }
                }
                outbound::Action::ThroughAnother => {
                    self.emit(Wr::new(ev::WATCH).u32(pair).u8(watch::THROUGH_ANOTHER).u8(0).u8(0).u64(0));
                }
                outbound::Action::Wake { at } => {
                    if let Some(o) = self.r.outs.get_mut(&pair) {
                        o.wake = Some(o.wake.map_or(at, |w| w.min(at)));
                    }
                }
            }
        }
        self.writer_poll();
        for (write, ok) in again {
            self.r_out(pair, Some(outbound::Event::WriteDone { write, ok }));
        }
    }

    pub(crate) fn r_write_done(&mut self, pair: u32, write: u64, ok: bool) {
        self.r_out(pair, Some(outbound::Event::WriteDone { write, ok }));
    }

    pub(crate) fn r_found(&mut self, pair: u32, ip: Option<IpAddr>) {
        let Some(attempt) = self.r.outs.get_mut(&pair).and_then(|o| o.search.take()) else {
            return;
        };
        match ip {
            Some(ip) => self.r_out(
                pair,
                Some(outbound::Event::Found {
                    attempt,
                    addr: crate::net::ip_of(ip),
                }),
            ),
            None => self.r_out(pair, Some(outbound::Event::NotFound { attempt })),
        }
    }

    pub(crate) fn r_connected(&mut self, id: u64, stream: Option<TcpStream>) {
        let Some(c) = self.r.conns.get(&id) else {
            if let Some(s) = stream {
                let _ = s.shutdown(std::net::Shutdown::Both);
            }
            return;
        };
        let (attempt, pair) = (c.attempt, c.pair);
        match stream.and_then(|s| Conn::spawn(id, s, self.tx.clone())) {
            Some(conn) => {
                let _ = sys::sock::notsent_lowat(conn.stream(), 512);
                if let Some(c) = self.r.conns.get_mut(&id) {
                    c.conn = Some(conn);
                }
                self.r_out(pair, Some(outbound::Event::Connected { attempt }));
            }
            None => {
                self.r.conns.remove(&id);
                self.r_out(pair, Some(outbound::Event::ConnectFailed { attempt }));
            }
        }
    }

    pub(crate) fn r_bytes(&mut self, id: u64, data: &[u8]) {
        if let Some(pair) = self.r.sess.iter().find(|(_, s)| s.conn_id == id).map(|(p, _)| *p) {
            self.r_session(pair, Some(session::Event::Bytes(data)));
            return;
        }
        if let Some(c) = self.r.conns.get(&id) {
            let (attempt, pair) = (c.attempt, c.pair);
            self.r_out(pair, Some(outbound::Event::Bytes { attempt, data }));
        }
    }

    pub(crate) fn r_closed(&mut self, id: u64) {
        if let Some(pair) = self.r.sess.iter().find(|(_, s)| s.conn_id == id).map(|(p, _)| *p) {
            self.r_session(pair, Some(session::Event::PeerClosed));
            return;
        }
        if let Some(c) = self.r.conns.remove(&id) {
            self.r_out(c.pair, Some(outbound::Event::Closed { attempt: c.attempt }));
        }
    }

    // --------------------------------------------------------------- session

    fn r_new_session(
        &mut self,
        pair: u32,
        attempt: AttemptId,
        keys: &SessionKeys,
        payload: &RespPayload,
        leftover: &[u8],
    ) {
        let Some(id) = self.conn_of(attempt) else {
            return;
        };
        let Some(conn) = self.r.conns.remove(&id).and_then(|c| c.conn) else {
            return;
        };
        let Some(o) = self.r.outs.get_mut(&pair) else {
            return;
        };
        let Some(init) = o.init.take() else {
            return;
        };
        let guest = o.guest;
        let port = o.port;
        drop(o.sock.take());
        let Some(params) = Params::from_handshake(Role::R, &init, payload, guest) else {
            return;
        };
        let used = self.used_indices();
        let mut idx = Idx { used };
        let mut rng = OsRng;
        let now = sys::raw_ms();
        let mut cx = session::Ctx {
            rng: &mut rng,
            indices: &mut idx,
            raw: now,
            writable: conn.writable(),
        };
        let Ok(session) = Session::new(params, keys, &mut cx) else {
            let mut c = conn;
            c.close(true);
            return;
        };
        let local = conn
            .stream()
            .local_addr()
            .unwrap_or_else(|_| SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0));
        let peer = conn
            .stream()
            .peer_addr()
            .unwrap_or_else(|_| SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0));
        let t_ip = canon(peer.ip());
        let local_ip = canon(local.ip());
        let bind_at = match local {
            SocketAddr::V6(v6) if v6.ip().to_ipv4_mapped().is_none() => {
                SocketAddr::V6(SocketAddrV6::new(*v6.ip(), port, 0, v6.scope_id()))
            }
            _ => SocketAddr::new(local_ip, port),
        };
        let udp = UdpSocket::bind(bind_at)
            .or_else(|_| UdpSocket::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), port)))
            .ok()
            .and_then(|s| {
                if self.writer.settings().dscp {
                    let _ = sys::sock::tos(&s, local_ip.is_ipv6(), 0xB8);
                }
                Udp::start(s, UdpId::MediaR(id), self.tx.clone()).ok()
            });
        if self.writer.settings().dscp {
            let _ = sys::sock::tos(conn.stream(), local_ip.is_ipv6(), 0xB8);
        }
        let s = payload.session;
        let rx = RxParams {
            d: s.map_or(0, |x| if x.flows.video { x.video_datagram } else { 0 }),
            resp_a: s.and_then(|x| x.audio).map_or(0, |a| a.datagram),
            waiting: payload.outcome == Outcome::Waiting,
            own_index: init.media_index,
            peer_index: s.map_or(0, |x| x.media_index),
            origin: session.origins().0,
            can_join: init.multicast,
        };
        let media = MediaRx::new(rx, keys.med_t2r(), keys.med_r2t(), now);
        let flows = s.map_or(0u8, |x| {
            u8::from(x.flows.video) | (u8::from(x.flows.audio) << 1) | (u8::from(x.flows.control) << 2)
        });
        let waiting = payload.outcome == Outcome::Waiting;
        self.r.sess.insert(
            pair,
            RSess {
                pair,
                conn_id: id,
                conn,
                session,
                wake: Some(now),
                media,
                media_wake: Some(now),
                udp,
                group: None,
                t_ip,
                local: local_ip,
                own_index: init.media_index,
                control_sent: Vec::new(),
            },
        );
        self.defer_or_run(Box::new(move |h| {
            let _ = h.lib(|d, o| d.ext_session(pair, wfas3_sys::consts::EXT_HANDSHAKE, o));
        }));
        self.defer_or_run(Box::new(move |h| {
            let _ = h.lib(|d, o| d.ext_session(pair, wfas3_sys::consts::EXT_OPEN, o));
        }));
        let state = if waiting { watch::WAITING } else { watch::OPEN };
        self.emit(Wr::new(ev::WATCH).u32(pair).u8(state).u8(flows).u8(0).u64(0));
        self.r_send_entry_key(pair);
        self.r_session(pair, None);
        if !leftover.is_empty() {
            self.r_session(pair, Some(session::Event::Bytes(leftover)));
        }
    }

    fn r_session(&mut self, pair: u32, ev: Option<session::Event<'_>>) {
        let used = self.used_indices();
        let Some(s) = self.r.sess.get_mut(&pair) else {
            return;
        };
        let mut idx = Idx { used };
        let mut rng = OsRng;
        let mut cx = session::Ctx {
            rng: &mut rng,
            indices: &mut idx,
            raw: sys::raw_ms(),
            writable: s.conn.writable(),
        };
        let acts = match &ev {
            Some(e) => s.session.handle(&mut cx, e),
            None => s.session.poll(&mut cx),
        };
        self.r_session_actions(pair, acts);
        self.r_control_state(pair);
    }

    fn r_session_actions(&mut self, pair: u32, acts: Vec<session::Action>) {
        for a in acts {
            let Some(s) = self.r.sess.get_mut(&pair) else {
                return;
            };
            match a {
                session::Action::Send(rec) => {
                    s.conn.send(rec.to_vec());
                }
                session::Action::RecordIn(_) => {}
                session::Action::Frame(f) => self.r_frame(pair, f),
                session::Action::Confirm { fingerprint } => {
                    self.r_out(pair, Some(outbound::Event::Confirmed { fingerprint }));
                }
                session::Action::Bye6 => {}
                session::Action::EntryKey(k) => {
                    let id = s.conn_id;
                    self.entry_key_in(false, id, pair, &k);
                }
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
                    let now = sys::raw_ms();
                    let acts = s.media.handle(now, &media_r::Event::MediaKeys(&k));
                    self.r_media_actions(pair, acts);
                }
                session::Action::Ended(end) => {
                    self.r_ended(pair, end);
                    return;
                }
                session::Action::Wake { at } => {
                    s.wake = Some(s.wake.map_or(at, |w| w.min(at)));
                }
            }
        }
    }

    fn r_frame(&mut self, pair: u32, f: Owned) {
        let now = sys::raw_ms();
        let Some(s) = self.r.sess.get_mut(&pair) else {
            return;
        };
        let acts = match &f {
            Owned::Config(c) => {
                self.sh.push(
                    Wr::new(ev::VIDEO_CONFIG)
                        .u32(pair)
                        .u8(c.configuration)
                        .u8(c.codec)
                        .u16(c.width)
                        .u16(c.height)
                        .u8(c.rotation)
                        .u16(c.fps)
                        .0,
                );
                s.media.handle(now, &media_r::Event::Config(*c))
            }
            Owned::AudioParams(a) => {
                self.sh.push(
                    Wr::new(ev::AUDIO_PARAMS)
                        .u32(pair)
                        .u8(a.epoch)
                        .u8(a.channels)
                        .u8(a.frame_ms)
                        .u32(a.bitrate)
                        .0,
                );
                s.media.handle(now, &media_r::Event::AudioParams(*a))
            }
            Owned::ViewState(1) => {
                self.sh.push(Wr::new(ev::WATCH).u32(pair).u8(watch::OPEN).u8(0xFF).u8(0).u64(0).0);
                s.media.handle(now, &media_r::Event::ViewOpen)
            }
            Owned::ViewState(2) => {
                self.sh
                    .push(Wr::new(ev::WATCH).u32(pair).u8(watch::REFUSED_VIEW).u8(0).u8(0).u64(0).0);
                Vec::new()
            }
            Owned::State(st) => {
                self.sh.push(
                    Wr::new(ev::STATE)
                        .u32(pair)
                        .u32(st.video_bitrate)
                        .u16(st.fps)
                        .u8(st.scale)
                        .u8(st.flags)
                        .u16(st.width)
                        .u16(st.height)
                        .u32(st.bandwidth)
                        .u32(st.audio_bitrate)
                        .u16(st.loss)
                        .u16(st.rtt)
                        .0,
                );
                let ms = u16::try_from(u32::from(st.rtt) / 10).unwrap_or(u16::MAX);
                s.media.handle(now, &media_r::Event::Rtt(ms))
            }
            Owned::Group(g) => s.media.handle(now, &media_r::Event::Group(g)),
            Owned::Path(p) => s.media.handle(now, &media_r::Event::Path(*p)),
            _ => Vec::new(),
        };
        self.r_media_actions(pair, acts);
    }

    fn r_ended(&mut self, pair: u32, end: session::End) {
        let Some(mut s) = self.r.sess.remove(&pair) else {
            return;
        };
        let silent = matches!(end, session::End::Tag);
        s.conn.close(silent);
        drop(s.udp.take());
        drop(s.group.take());
        let (a, b) = session_end_code(end);
        self.emit(Wr::new(ev::WATCH).u32(pair).u8(watch::CLOSED).u8(a).u8(b).u64(0));
        self.defer_or_run(Box::new(move |h| {
            let _ = h.lib(|d, o| d.ext_session(pair, wfas3_sys::consts::EXT_CLOSED, o));
        }));
    }

    fn r_control_state(&mut self, pair: u32) {
        let Some(s) = self.r.sess.get_mut(&pair) else {
            return;
        };
        let Some(c) = s.session.control_ref() else {
            return;
        };
        let w = Wr::new(ev::CONTROL)
            .u32(pair)
            .u8(c.state())
            .u16(c.epoch())
            .u16(c.code().unwrap_or(0xFFFF))
            .bool(c.asking())
            .bool(c.controlling());
        if w.0 != s.control_sent {
            s.control_sent.clone_from(&w.0);
            self.sh.push(w.0);
        }
    }

    fn r_send_entry_key(&mut self, pair: u32) {
        if self.guests.contains_key(&pair) {
            return;
        }
        let mut key = [0u8; 32];
        let mut hash = [0u8; 8];
        if let Ok(true) = self.dev.ext_entry_key_out(pair, &mut key, &mut hash)
            && let Some(s) = self.r.sess.get_mut(&pair)
        {
            let _ = s.session.send_entry_key(&key);
        }
        zeroize::Zeroize::zeroize(&mut key);
    }

    pub(crate) fn r_entry_keys(&mut self) {
        let pairs: Vec<u32> = self.r.sess.keys().copied().collect();
        for p in pairs {
            self.r_send_entry_key(p);
        }
    }

    pub(crate) fn r_entry_written(&mut self, pair: u32, hash: [u8; 8]) {
        self.r_session(pair, Some(session::Event::EntryKeyWritten(hash)));
    }

    // ------------------------------------------------------------------ media

    pub(crate) fn r_media(&mut self, conn: u64, from: SocketAddr, data: &[u8], group: bool) {
        let Some(pair) = self
            .r
            .sess
            .iter()
            .find(|(_, s)| s.conn_id == conn)
            .map(|(p, _)| *p)
        else {
            return;
        };
        let Some(s) = self.r.sess.get_mut(&pair) else {
            return;
        };
        // Only from the IP of T and port 14115 (23.1).
        if canon(from.ip()) != s.t_ip || from.port() != MEDIA_PORT {
            return;
        }
        let now = sys::raw_ms();
        let acts = if group {
            s.media.handle(now, &media_r::Event::GroupDatagram(data))
        } else {
            s.media.handle(now, &media_r::Event::Datagram(data))
        };
        self.r_media_actions(pair, acts);
    }

    fn r_media_actions(&mut self, pair: u32, acts: Vec<media_r::Action>) {
        for a in acts {
            let Some(s) = self.r.sess.get_mut(&pair) else {
                return;
            };
            match a {
                media_r::Action::Send(dg) => {
                    if let Some(u) = &s.udp {
                        let _ = u.sock.send_to(&dg[..], SocketAddr::new(s.t_ip, MEDIA_PORT));
                    }
                }
                media_r::Action::Frame(f) => {
                    let key = f.head.flags & flags::KEYFRAME != 0;
                    // A keyframe starts with its descriptor of 6 bytes,
                    // read by the media machine (24.6): the decoder gets the
                    // parameter sets and the access unit.
                    let data = if key { f.data.get(6..).unwrap_or(&[]) } else { &f.data[..] };
                    let w = Wr::new(ev::VIDEO_FRAME)
                        .u32(pair)
                        .u8(f.head.flags)
                        .u8(f.head.config)
                        .u64(f.head.capture)
                        .bytes(data);
                    self.sh.push(w.0);
                }
                media_r::Action::Audio(a) => {
                    let w = Wr::new(ev::AUDIO_FRAME)
                        .u32(pair)
                        .u8(a.params.epoch)
                        .u64(a.position)
                        .u64(a.capture)
                        .bytes(&a.opus);
                    self.sh.push(w.0);
                }
                media_r::Action::AudioAck(e) => {
                    let _ = s.session.queue(Owned::AudioAck(e));
                }
                media_r::Action::GroupAck { group, epoch } => {
                    let _ = s.session.queue(Owned::GroupAck { group, epoch });
                }
                media_r::Action::JoinGroup(g) => {
                    let local = s.local;
                    let sock = match g {
                        GroupAddr::V4(a) => {
                            let ga = Ipv4Addr::from(a);
                            UdpSocket::bind(SocketAddr::new(IpAddr::V4(ga), MEDIA_PORT))
                                .or_else(|_| {
                                    UdpSocket::bind(SocketAddr::new(
                                        IpAddr::V4(Ipv4Addr::UNSPECIFIED),
                                        MEDIA_PORT,
                                    ))
                                })
                                .ok()
                                .filter(|u| {
                                    let iface = match local {
                                        IpAddr::V4(l) => l,
                                        IpAddr::V6(_) => Ipv4Addr::UNSPECIFIED,
                                    };
                                    u.join_multicast_v4(&ga, &iface).is_ok()
                                })
                        }
                        GroupAddr::V6(a) => {
                            let ga = Ipv6Addr::from(a);
                            let scope = self
                                .links
                                .iter()
                                .find(|l| l.ip == local)
                                .map_or(0, |l| l.scope);
                            UdpSocket::bind(SocketAddr::V6(SocketAddrV6::new(
                                Ipv6Addr::UNSPECIFIED,
                                MEDIA_PORT,
                                0,
                                0,
                            )))
                            .ok()
                            .filter(|u| u.join_multicast_v6(&ga, scope).is_ok())
                        }
                    };
                    let conn_id = s.conn_id;
                    s.group = sock.and_then(|u| Udp::start(u, UdpId::GroupR(conn_id), self.tx.clone()).ok());
                }
                media_r::Action::LeaveGroup => {
                    s.group = None;
                }
                media_r::Action::Bye4 => {
                    // For the technical log: a BYE 4 from the media, not from a record.
                    self.notice(
                        notice::MEDIA_REFUSED,
                        pair,
                        "a picture or sound datagram failed the checks (sections 24.5, 25)",
                    );
                    self.r_session(pair, Some(session::Event::Close(4)));
                    return;
                }
                media_r::Action::Firewall => {
                    self.emit(Wr::new(ev::WATCH).u32(pair).u8(watch::FIREWALL).u8(0).u8(0).u64(0));
                    self.r_session(pair, Some(session::Event::Close(0)));
                    return;
                }
                media_r::Action::Wake { at } => {
                    s.media_wake = Some(s.media_wake.map_or(at, |w| w.min(at)));
                }
            }
        }
    }

    pub(crate) fn r_decoded(&mut self, pair: u32, bytes: u32) {
        let Some(s) = self.r.sess.get_mut(&pair) else {
            return;
        };
        let n = usize::try_from(bytes).unwrap_or(usize::MAX);
        let acts = s.media.handle(sys::raw_ms(), &media_r::Event::Decoded(n));
        self.r_media_actions(pair, acts);
    }

    pub(crate) fn r_decoder_error(&mut self, pair: u32) {
        let Some(s) = self.r.sess.get_mut(&pair) else {
            return;
        };
        let acts = s.media.handle(sys::raw_ms(), &media_r::Event::DecoderError);
        self.r_media_actions(pair, acts);
    }

    // ---------------------------------------------------------------- control

    fn r_with_control<F>(&mut self, pair: u32, f: F)
    where
        F: FnOnce(&mut wfss_core::control_r::ControlRx, u64),
    {
        let now = sys::raw_ms();
        if let Some(s) = self.r.sess.get_mut(&pair)
            && let Some(c) = s.session.control()
        {
            f(c, now);
        }
        self.r_control_state(pair);
        self.r_session(pair, None);
    }

    pub(crate) fn r_control_request(&mut self, pair: u32) {
        self.r_with_control(pair, |c, now| {
            let _ = c.request(now);
        });
    }

    pub(crate) fn r_control_release(&mut self, pair: u32) {
        self.r_with_control(pair, |c, _| {
            let _ = c.release();
        });
    }

    pub(crate) fn r_video_wanted(&mut self, pair: u32, on: bool) {
        self.r_with_control(pair, |c, _| {
            let _ = c.video_wanted(on);
        });
    }

    pub(crate) fn r_paused(&mut self, pair: u32, on: bool) {
        self.r_with_control(pair, |c, _| {
            let _ = c.set_paused(on);
        });
    }

    pub(crate) fn r_input(&mut self, pair: u32, kind: u8, a: i32, b: i32) {
        let clamp16 = |x: i32| i16::try_from(x).unwrap_or(if x < 0 { i16::MIN } else { i16::MAX });
        let i = match kind {
            input::MOUSE_ABS => Some(Input::MouseAbs {
                x: u16::try_from(a.clamp(0, 65_535)).unwrap_or(0),
                y: u16::try_from(b.clamp(0, 65_535)).unwrap_or(0),
            }),
            input::MOUSE_REL => Some(Input::MouseRel {
                dx: clamp16(a.clamp(-4096, 4096)),
                dy: clamp16(b.clamp(-4096, 4096)),
            }),
            input::BUTTON => Some(Input::Button {
                button: u8::try_from(a.clamp(1, 5)).unwrap_or(1),
                down: b != 0,
            }),
            input::SCROLL => Some(Input::Scroll {
                v: clamp16(a.clamp(-1920, 1920)),
                h: clamp16(b.clamp(-1920, 1920)),
            }),
            input::KEY => Some(Input::Key {
                code: u16::try_from(a).unwrap_or(0),
                down: b != 0,
            }),
            _ => None,
        };
        self.r_with_control(pair, move |c, _| match i {
            Some(i) => {
                let _ = c.input(i);
            }
            None => {
                let _ = c.release_all();
            }
        });
    }

    pub(crate) fn r_text(&mut self, pair: u32, text: &[u8]) {
        let Ok(s) = std::str::from_utf8(text) else {
            return;
        };
        let owned = wfss_core::secret::SecretText::copy_of(s);
        self.r_with_control(pair, move |c, _| {
            let _ = c.text(owned.as_str());
        });
    }

    #[allow(dead_code)]
    fn r_unused(&self) -> BTreeSet<u32> {
        BTreeSet::new()
    }
}
