// The sockets of the host and their threads. Every thread only moves bytes:
// what arrives goes to the host thread as an `In`, with the instant of the
// raw clock at which the read returned; what leaves is handed by the host
// thread. No protocol logic here.
//
// Copyright (c) 2026 Marco Morosi
// SPDX-License-Identifier: EUPL-1.2

use std::io::{Read, Write};
use std::net::{IpAddr, Shutdown, SocketAddr, TcpListener, TcpStream, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, SyncSender, sync_channel};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use crate::sys;

/// Which UDP socket a datagram came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UdpId {
    /// The socket of WFAS v3 (port 14114).
    Wfas,
    /// A media socket of T on one local address (port 14115).
    MediaT(u32),
    /// The media socket of the session of R on this connection.
    MediaR(u64),
    /// The group socket of the session of R on this connection.
    GroupR(u64),
}

/// An input of the host thread.
pub enum In {
    /// A command of the application.
    Cmd(Vec<u8>),
    /// A frame of the video encoder of T.
    Video {
        config: u8,
        keyframe: bool,
        droppable: bool,
        capture: u64,
        data: Vec<u8>,
    },
    /// An Opus frame of T.
    Audio {
        epoch: u8,
        position: u64,
        capture: u64,
        data: Vec<u8>,
    },
    /// A connection accepted on a listener of T.
    Accepted {
        stream: TcpStream,
        peer: SocketAddr,
        local: SocketAddr,
        at: u64,
    },
    /// The outcome of a connection that R opened.
    Connected {
        conn: u64,
        stream: Option<TcpStream>,
    },
    /// Bytes of a connection.
    Bytes { conn: u64, data: Vec<u8>, at: u64 },
    /// A connection closed or failed.
    Closed { conn: u64 },
    /// A datagram.
    Udp {
        sock: UdpId,
        from: SocketAddr,
        data: Vec<u8>,
    },
    /// A write of the archive ended.
    Disk {
        write: u64,
        ok: bool,
        started: u64,
        ended: u64,
    },
    /// Stop the host.
    Stop,
}

enum WOut {
    Data(Vec<u8>),
    Close,
}

/// A TCP connection: a reader thread and a writer thread.
pub struct Conn {
    pub id: u64,
    out: SyncSender<WOut>,
    pending: Arc<AtomicUsize>,
    stream: TcpStream,
    closed: bool,
}

impl Conn {
    /// Start the two threads of `stream`.
    pub fn spawn(id: u64, stream: TcpStream, tx: Sender<In>) -> Option<Self> {
        let _ = stream.set_nodelay(true);
        let reader = stream.try_clone().ok()?;
        let writer = stream.try_clone().ok()?;
        let (otx, orx) = sync_channel::<WOut>(1024);
        let pending = Arc::new(AtomicUsize::new(0));
        let p2 = Arc::clone(&pending);
        let tx2 = tx.clone();
        thread::Builder::new()
            .name("wfss-conn-rd".into())
            .spawn(move || read_loop(id, reader, tx2))
            .ok()?;
        thread::Builder::new()
            .name("wfss-conn-wr".into())
            .spawn(move || write_loop(writer, orx, p2))
            .ok()?;
        Some(Self {
            id,
            out: otx,
            pending,
            stream,
            closed: false,
        })
    }

    /// Hand bytes to the writer.
    pub fn send(&self, data: Vec<u8>) -> bool {
        if self.closed {
            return false;
        }
        let n = data.len();
        self.pending.fetch_add(n, Ordering::SeqCst);
        if self.out.try_send(WOut::Data(data)).is_err() {
            self.pending.fetch_sub(n, Ordering::SeqCst);
            return false;
        }
        true
    }

    /// The last bytes handed are all in the socket.
    #[must_use]
    pub fn writable(&self) -> bool {
        !self.closed && self.pending.load(Ordering::SeqCst) == 0
    }

    /// Close after what was handed; `silent`: with `SO_LINGER` 0.
    pub fn close(&mut self, silent: bool) {
        if self.closed {
            return;
        }
        self.closed = true;
        if silent {
            let _ = sys::sock::linger_zero(&self.stream);
            let _ = self.stream.shutdown(Shutdown::Both);
        }
        if self.out.try_send(WOut::Close).is_err() {
            let _ = self.stream.shutdown(Shutdown::Both);
        }
    }

    /// The socket, for its options.
    #[must_use]
    pub fn stream(&self) -> &TcpStream {
        &self.stream
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        if !self.closed {
            let _ = self.stream.shutdown(Shutdown::Both);
        }
    }
}

fn read_loop(id: u64, mut s: TcpStream, tx: Sender<In>) {
    let mut buf = vec![0u8; 16_384];
    loop {
        match s.read(&mut buf) {
            Ok(0) | Err(_) => {
                let _ = tx.send(In::Closed { conn: id });
                return;
            }
            Ok(n) => {
                let at = sys::raw_ms();
                let data = buf[..n].to_vec();
                if tx
                    .send(In::Bytes {
                        conn: id,
                        data,
                        at,
                    })
                    .is_err()
                {
                    return;
                }
            }
        }
    }
}

fn write_loop(mut s: TcpStream, rx: Receiver<WOut>, pending: Arc<AtomicUsize>) {
    while let Ok(m) = rx.recv() {
        match m {
            WOut::Data(mut d) => {
                let n = d.len();
                let ok = s.write_all(&d).is_ok();
                zeroize::Zeroize::zeroize(&mut d);
                pending.fetch_sub(n, Ordering::SeqCst);
                if !ok {
                    let _ = s.shutdown(Shutdown::Both);
                    return;
                }
            }
            WOut::Close => {
                let _ = s.flush();
                let _ = s.shutdown(Shutdown::Both);
                return;
            }
        }
    }
}

/// A listener of T on one local address, port 14114.
pub struct Listener {
    pub local: SocketAddr,
    stop: Arc<AtomicBool>,
}

impl Listener {
    pub fn start(local: SocketAddr, tx: Sender<In>) -> std::io::Result<Self> {
        let l = TcpListener::bind(local)?;
        let _ = sys::sock::defer_accept(&l, 2);
        let _ = sys::sock::rcvbuf(&l, 4096);
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = Arc::clone(&stop);
        let local = l.local_addr()?;
        thread::Builder::new()
            .name("wfss-listen".into())
            .spawn(move || {
                loop {
                    let r = l.accept();
                    if s2.load(Ordering::SeqCst) {
                        return;
                    }
                    match r {
                        Ok((stream, peer)) => {
                            let at = sys::raw_ms();
                            let local = stream.local_addr().unwrap_or(local);
                            if tx
                                .send(In::Accepted {
                                    stream,
                                    peer,
                                    local,
                                    at,
                                })
                                .is_err()
                            {
                                return;
                            }
                        }
                        Err(_) => thread::sleep(Duration::from_millis(20)),
                    }
                }
            })?;
        Ok(Self { local, stop })
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the blocked accept.
        let _ = TcpStream::connect_timeout(&self.local, Duration::from_millis(200));
    }
}

/// A UDP socket with its reader thread.
pub struct Udp {
    pub sock: UdpSocket,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Udp {
    pub fn start(sock: UdpSocket, id: UdpId, tx: Sender<In>) -> std::io::Result<Self> {
        let r = sock.try_clone()?;
        r.set_read_timeout(Some(Duration::from_millis(250)))?;
        let stop = Arc::new(AtomicBool::new(false));
        let s2 = Arc::clone(&stop);
        let thread = thread::Builder::new()
            .name("wfss-udp".into())
            .spawn(move || {
                let mut buf = vec![0u8; 2048];
                while !s2.load(Ordering::SeqCst) {
                    match r.recv_from(&mut buf) {
                        Ok((n, from)) => {
                            if n > 1500 || s2.load(Ordering::SeqCst) {
                                continue;
                            }
                            let data = buf[..n].to_vec();
                            if tx.send(In::Udp { sock: id, from, data }).is_err() {
                                return;
                            }
                        }
                        Err(e)
                            if matches!(
                                e.kind(),
                                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
                            ) => {}
                        Err(_) => thread::sleep(Duration::from_millis(50)),
                    }
                }
            })?;
        Ok(Self {
            sock,
            stop,
            thread: Some(thread),
        })
    }
}

impl Drop for Udp {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        // Wake the blocked read with one byte to itself, then wait for the
        // thread: its copy of the socket must be closed before the same
        // port can be bound again (a sharing stopped and started at once).
        // Without the wake the read ends at its timeout, 250 ms.
        if let Ok(a) = self.sock.local_addr() {
            let to = if a.ip().is_unspecified() {
                match a.ip() {
                    IpAddr::V4(_) => SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::LOCALHOST), a.port()),
                    IpAddr::V6(_) => SocketAddr::new(IpAddr::V6(std::net::Ipv6Addr::LOCALHOST), a.port()),
                }
            } else {
                a
            };
            let _ = self.sock.send_to(&[0], to);
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Open a connection from R in a thread of its own; the result comes back
/// as `In::Connected`. `local`: bind to this address first (none: the
/// system picks).
pub fn connect(conn: u64, to: SocketAddr, tx: Sender<In>) {
    let _ = thread::Builder::new()
        .name("wfss-connect".into())
        .spawn(move || {
            let s = TcpStream::connect_timeout(&to, Duration::from_secs(5)).ok();
            let _ = tx.send(In::Connected { conn, stream: s });
        });
}

/// The IP of a socket address with an IPv4 inside IPv6 turned into IPv4
/// (section 7.1).
#[must_use]
pub fn canon(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6
            .to_ipv4_mapped()
            .map_or(IpAddr::V6(v6), IpAddr::V4),
        v4 @ IpAddr::V4(_) => v4,
    }
}

/// The address type of the core.
#[must_use]
pub fn ip_of(ip: IpAddr) -> wfss_core::addr::Ip {
    match canon(ip) {
        IpAddr::V4(v4) => wfss_core::addr::Ip::V4(v4.octets()),
        IpAddr::V6(v6) => wfss_core::addr::Ip::from_v6(v6.octets()),
    }
}
