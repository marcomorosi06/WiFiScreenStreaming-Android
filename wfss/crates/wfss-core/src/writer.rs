// The archive writer (section 6.6 of the specification: rule 3 of
// the chain) with the stores of WFAS v3 (section 5.3), sans-IO.
//
// One writer, the last image. The writer keeps the state that goes on disk:
// the device record and the pair records of WFAS v3, as the library last
// exported them; the settings; for each pair its peer key, local name,
// permissions and the last image of each of its two chains, as the machines
// gave them (crate::ingress, crate::outbound: every `Write` and `Dirty`
// carries the whole record). A modification marks the state pending; when
// no write runs, `poll` makes one image of all of it (pairs in ascending
// order of the peer key, checked as a reader checks it), seals it with a
// fresh salt and gives it as `Action::Write`. The caller writes the file
// (temporary file, fsync, rename, fsync of the directory) and answers with
// `done`; only then can the next write start. So a write begins after the
// previous one ended, takes the last image when it begins, and every
// modification is on the disk within two writes of when it is made.
//
// The end of a write answers every chain write given before it started
// (`Action::ChainDone`; one of a pair no longer in the archive is answered at
// once, without a write), with the instants the ingress of T needs; the caller
// hands those answers to the machines before the next `poll`, and gives the
// writer the images they make in return (the contract at the top of
// crate::ingress). A failed write drops what advanced: a chain image given
// as an advancing write and not replaced since goes back to that chain in
// the last image on the disk (and its machine gives its state again with
// the answer, section 6.6); a raised permission goes back to the one in
// force, field by field (screen, control, limit of duration, bit 0 of byte
// 791), and so does the switch of control without confirmation of the
// settings (section 6.7, bit 5), the only setting that raises what a peer
// may do. What restricts stays, and so do the stores of WFAS v3: the
// writer calls wfas3_store_done(0), takes the same stores
// again, and the next write carries them. After wfas3_store_done(1) the
// datagram the library kept may leave, and the events of that output may be
// acted on: they wait in the writer until then (`Action::Library`,
// sections 5.3 and 5.4).
//
// At start the record that wfas3_device_init returned is the first store:
// no other call to the library before the write that holds it succeeds
// (`Action::Ready`, section 5.1); then `import` gives the pairs to the
// library, checks the peer key of each (section 6.4) and turns on the
// asynchronous stores of WFAS v3 (its section 17).
//
// After a failed write the next one waits (section 6.6): 1 s, doubled at
// every failure in a row up to 60 s, so a broken disk is not written in a
// loop; a success ends the wait.
//
// An answer belongs to the pair it was asked for, not to its slot: a chain
// write or a raise is answered ok only if the pair of the slot still has
// the peer key it had when it was asked. A new pair whose peer key is that
// of a pair of the archive (a peer that paired again with the same key)
// cannot be in an image (section 6.4), and one that is suspect has no WFSS
// record (WFAS v3 derives nothing from its keys): neither is written, and
// the application removes it from the library once the stores of its
// output are done (`Action::PairRefused`, section 6.4).
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The archive writer.

use alloc::collections::BTreeMap;
use alloc::vec::Vec;

use wfas3_sys::consts::{EV_PAIR_ERASED, EV_PAIRED, EV_STORE_DEVICE, EV_STORE_PAIR, NONE};
use wfas3_sys::{Device, Out};
use wfss_wire::WireError;
use wfss_wire::chain::ChainRecord;
use wfss_wire::store::{
    Control, DEVICE_RECORD_LEN, Image, Limit, MAX_PAIRS, PairRecord, Permissions, Screen, Settings,
    WFAS_PAIR_LEN, image_len, name_valid, write_image,
};

use crate::Error;
use crate::archive::{TMP_NAME_LEN, clean_name, new_pair, seal, tmp_name};
use crate::keys::PairInfo;
use crate::rng::Rng;
use crate::secret::{Secret, SecretBytes};

/// The wait after a failed write, before the next one (section 6.6).
pub const WRITE_RETRY_MS: u64 = 1_000;
/// The longest wait after failed writes in a row (section 6.6).
pub const WRITE_RETRY_MAX_MS: u64 = 60_000;

/// The two output bits of the library that ask for a store.
const STORES: u32 = EV_STORE_PAIR | EV_STORE_DEVICE;

/// One of the two chains of a pair (section 6.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side {
    /// "This device opens": this device is R (`crate::outbound`).
    Opens,
    /// "The peer opens": this device is T (`crate::ingress`).
    Answers,
}

/// An output of the writer.
pub enum Action {
    /// Write this archive file (section 6.6): a new temporary file of this
    /// name in the directory, all bytes, fsync, rename over `archive`, fsync
    /// of the directory; then `Writer::done`. A failure of any of them is a
    /// failed write: the temporary file is removed, and fsync is never
    /// called again on it.
    Write {
        /// The number of the write.
        write: u64,
        /// The bytes of the file.
        file: Vec<u8>,
        /// The name of the temporary file (section 6.1).
        tmp: [u8; TMP_NAME_LEN],
    },
    /// A chain write ended: `Event::WriteDone` for its machine (side
    /// `Answers`: the ingress of T; side `Opens`: the machine of R of the
    /// pair), before the next `poll`.
    ChainDone {
        /// The pair slot.
        pair: u32,
        /// The chain.
        side: Side,
        /// The number the machine gave the write.
        write: u64,
        /// It is on the disk.
        ok: bool,
        /// The raw instant the write that carried it started.
        started: u64,
        /// The raw instant it ended.
        ended: u64,
    },
    /// A raised permission entered the state (ok) or was dropped.
    PermissionDone {
        /// The pair slot.
        pair: u32,
        /// The ticket `Writer::set_permission` gave.
        ticket: u64,
        /// It is on the disk and in force.
        ok: bool,
    },
    /// The switch of control without confirmation, turned on, entered the
    /// state (ok) or was dropped (sections 6.6 and 6.7).
    SettingsDone {
        /// The ticket `Writer::set_settings` gave.
        ticket: u64,
        /// It is on the disk and in force.
        ok: bool,
    },
    /// The stores of an output of the library are on the disk: the output
    /// given to `Writer::done` carries the datagram the library kept, and
    /// these events of the output that asked for the stores can now be
    /// acted on.
    Library {
        /// The events of that output, without the two store bits.
        events: u32,
        /// Its `pair` field.
        pair: u32,
    },
    /// A new pair of the library that the archive does not take: its peer
    /// static key is that of another pair of the archive, or it is suspect
    /// (section 6.4). It
    /// is not written; it comes just before the `Action::Library` of its
    /// output, and then the application removes it (`wfas3_pair_remove`),
    /// does not act on its `WFAS3_EV_PAIRED`, and says why.
    PairRefused {
        /// The pair slot in the library.
        pair: u32,
    },
    /// The record of `wfas3_device_init` is on the disk: `Writer::import`.
    Ready,
    /// A write failed: the application says that the disk does not write.
    Failed,
    /// Call `poll` at this raw instant (the wait after a failure).
    Wake(u64),
}

/// The last image of one chain.
struct Chain {
    image: ChainRecord,
    /// The number of the last image given (any chain): tells whether an
    /// advancing image was replaced since.
    seq: u64,
}

/// A permission: the value in force and the value to write. A raise is in
/// the image only until its write ends; a lowering is in both at once.
#[derive(Clone, Copy)]
struct Perm {
    state: u8,
    image: u8,
}

impl Perm {
    fn new(v: u8) -> Self {
        Self { state: v, image: v }
    }

    fn set(&mut self, v: u8) -> bool {
        self.image = v;
        if v <= self.state {
            self.state = v;
            false
        } else {
            true
        }
    }

    /// The write that carried `written` ended; `unchanged`: the permissions
    /// of the pair were not set since it started. A raise that failed goes
    /// back to the value in force, unless the person set them again
    /// meanwhile (that choice waits for its own write).
    fn ended(&mut self, written: u8, ok: bool, unchanged: bool) {
        if ok {
            if written > self.state && self.image >= written {
                self.state = written;
            }
        } else if unchanged {
            self.image = self.state;
        }
    }
}

fn screen_level(s: Screen) -> u8 {
    match s {
        Screen::Never => 0,
        Screen::Ask => 1,
        Screen::Always => 2,
    }
}

fn screen_of(v: u8) -> Screen {
    match v {
        0 => Screen::Never,
        1 => Screen::Ask,
        _ => Screen::Always,
    }
}

fn control_level(c: Control) -> u8 {
    match c {
        Control::Never => 0,
        Control::Ask => 1,
        Control::Unattended => 2,
    }
}

fn control_of(v: u8) -> Control {
    match v {
        0 => Control::Never,
        1 => Control::Ask,
        _ => Control::Unattended,
    }
}

fn limit_of(v: u8) -> Limit {
    Limit::from_level(v).unwrap_or(Limit::Unlimited)
}

/// The levels of the four fields, each growing with what it allows:
/// screen, control, limit, bit 0 of byte 791.
fn levels(p: Permissions) -> [u8; 4] {
    [
        screen_level(p.screen),
        control_level(p.control),
        p.limit.level(),
        u8::from(p.while_used),
    ]
}

/// The permissions of four levels, made canonical by lowering (section
/// 6.5): the fields that a lower control does not allow go to their lowest
/// level. Levels taken field by field from canonical states (the minimum
/// of two, or a raise that ended while another choice waited) can hold a
/// limit or bit 0 that the control in force does not use; they never act,
/// and this is how they are told.
fn canonical_of(l: [u8; 4]) -> Permissions {
    let control = control_of(l[1]);
    let mut p = Permissions {
        screen: screen_of(l[0]),
        control,
        limit: limit_of(l[2]),
        while_used: l[3] != 0,
    };
    match control {
        Control::Never => {
            p.limit = Limit::Minutes30;
            p.while_used = false;
        }
        Control::Ask => p.while_used = false,
        Control::Unattended => {}
    }
    p
}

/// One pair of the archive.
struct Slot {
    peer: [u8; 32],
    name: [u8; 32],
    wfas: Secret<WFAS_PAIR_LEN>,
    opens: Chain,
    answers: Chain,
    /// Screen, control, limit, bit 0 of byte 791: the four permissions of
    /// section 6.5, each raised or lowered by itself.
    perms: [Perm; 4],
    /// The number of the last `set_permission` (any modification).
    perm_seq: u64,
}

impl Slot {
    fn chain(&self, side: Side) -> &Chain {
        match side {
            Side::Opens => &self.opens,
            Side::Answers => &self.answers,
        }
    }

    fn chain_mut(&mut self, side: Side) -> &mut Chain {
        match side {
            Side::Opens => &mut self.opens,
            Side::Answers => &mut self.answers,
        }
    }

    /// The record to write: the images of the permissions are always the
    /// last canonical state given to `set_permission`.
    fn record(&self) -> PairRecord {
        let p = canonical_of(self.perms.map(|x| x.image));
        PairRecord {
            peer_pub: self.peer,
            name: self.name,
            opens: self.opens.image.duplicate(),
            answers: self.answers.image.duplicate(),
            screen: p.screen,
            control: p.control,
            limit: p.limit,
            while_used: p.while_used,
        }
    }

    fn perms_new(p: Permissions) -> [Perm; 4] {
        levels(p).map(Perm::new)
    }

    /// Keep the permissions in force and to write canonical (section 6.5):
    /// a field the control does not use goes to its lowest level. This only
    /// lowers, and it keeps each field in force at or below the one to
    /// write, because the lowering is monotone.
    fn canonicalize(&mut self) {
        let state = levels(canonical_of(self.perms.map(|x| x.state)));
        let image = levels(canonical_of(self.perms.map(|x| x.image)));
        for ((p, s), i) in self.perms.iter_mut().zip(state).zip(image) {
            p.state = s;
            p.image = i;
        }
    }
}

/// A chain write to answer.
struct Ask {
    pair: u32,
    /// The peer key of the pair when it was asked.
    peer: [u8; 32],
    side: Side,
    write: u64,
    advancing: bool,
    seq: u64,
}

/// A raise of a permission to answer.
struct Raise {
    pair: u32,
    peer: [u8; 32],
    ticket: u64,
    levels: [u8; 4],
}

/// The permissions a write carries for one pair.
struct Carried {
    pair: u32,
    peer: [u8; 32],
    levels: [u8; 4],
    perm_seq: u64,
}

/// The switch of control without confirmation a write carries.
struct CarriedSwitch {
    level: u8,
    seq: u64,
    tickets: Vec<u64>,
}

/// Where the store the library waits for comes from.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum LibKind {
    /// The record of `wfas3_device_init`.
    Init,
    /// An output with `held`.
    Output,
}

/// The stores the library waits for.
struct Lib {
    kind: LibKind,
    events: u32,
    pair: u32,
    /// The write that carries them, once one started.
    write: Option<u64>,
    /// A new pair of the output that the archive does not take.
    refused: Option<u32>,
}

/// A pair record the library asked to store.
pub(crate) struct PairStore {
    pub(crate) pair: u32,
    /// The peer key the library reads for it.
    pub(crate) peer: [u8; 32],
    pub(crate) wfas: Secret<WFAS_PAIR_LEN>,
    /// The WFSS record of a pair the archive does not have yet; `None` for
    /// such a pair that is suspect (it is not taken).
    pub(crate) new: Option<PairRecord>,
}

/// What one output of the library asks to store, read in its turn.
pub(crate) struct Stores {
    pub(crate) erased: Option<u32>,
    pub(crate) device: Option<Secret<DEVICE_RECORD_LEN>>,
    pub(crate) pair: Option<PairStore>,
}

/// `wfas3_store_done` as `Writer::done_with` calls it: after a failure, the
/// stores the library asks for again.
pub(crate) type StoreDone<'a> = dyn FnMut(&Writer, bool) -> Result<Option<Stores>, Error> + 'a;

/// The write in progress.
struct Flight {
    write: u64,
    started: u64,
    image: SecretBytes,
    asks: Vec<Ask>,
    raises: Vec<Raise>,
    /// The permissions of the image, per pair.
    perms: Vec<Carried>,
    /// The switch of the image, and the raises of it to answer.
    switch: CarriedSwitch,
}

/// The archive writer.
pub struct Writer {
    device: Secret<DEVICE_RECORD_LEN>,
    /// The settings to write; every switch is in force at once except
    /// `unattended`, which follows `switch`.
    settings: Settings,
    /// The switch of control without confirmation (section 6.7, bit 5):
    /// raised only by a write that succeeded, lowered at once.
    switch: Perm,
    /// The number of the last change of `switch`.
    switch_seq: u64,
    /// Raises of the switch not yet carried by a write.
    switch_raises: Vec<u64>,
    slots: BTreeMap<u32, Slot>,
    /// The last image on the disk.
    disk: Option<SecretBytes>,
    next_write: u64,
    next_seq: u64,
    next_ticket: u64,
    pending: bool,
    asks: Vec<Ask>,
    raises: Vec<Raise>,
    flight: Option<Flight>,
    lib: Option<Lib>,
    ready: bool,
    imported: bool,
    failures: u32,
    retry_at: Option<u64>,
    out: Vec<Action>,
}

fn chain_valid(r: &ChainRecord) -> bool {
    ChainRecord::parse(&r.to_bytes()).is_ok()
}

impl Writer {
    /// The writer at start: `image` is the image read from the archive
    /// (`crate::archive::open`), `None` at the first start (no archive: no
    /// pairs, default settings); `device` is the record `wfas3_device_init`
    /// returned. That record is a store: no other call to the library until
    /// `Action::Ready` (section 5.1). Pair `i` of the image goes to slot `i`.
    pub fn start(image: Option<&[u8]>, device: &[u8; DEVICE_RECORD_LEN]) -> Result<Self, Error> {
        let mut slots = BTreeMap::new();
        let mut settings = Settings::default();
        let mut disk = None;
        if let Some(bytes) = image {
            let img = Image::parse(bytes)?;
            settings = img.settings().clone();
            for i in 0..img.pair_count() {
                let p = img.pair(i)?;
                let slot = u32::try_from(i).map_err(|_| Error::State)?;
                slots.insert(
                    slot,
                    Slot {
                        peer: p.wfss.peer_pub,
                        name: p.wfss.name,
                        wfas: Secret::new(*p.wfas),
                        opens: Chain {
                            image: p.wfss.opens.duplicate(),
                            seq: 0,
                        },
                        answers: Chain {
                            image: p.wfss.answers.duplicate(),
                            seq: 0,
                        },
                        perms: Slot::perms_new(p.wfss.permissions()),
                        perm_seq: 0,
                    },
                );
            }
            let mut copy = SecretBytes::zero(bytes.len());
            copy.expose_mut().copy_from_slice(bytes);
            disk = Some(copy);
        }
        let switch = Perm::new(u8::from(settings.unattended));
        Ok(Self {
            device: Secret::new(*device),
            settings,
            switch,
            switch_seq: 0,
            switch_raises: Vec::new(),
            slots,
            disk,
            next_write: 1,
            next_seq: 1,
            next_ticket: 1,
            pending: true,
            asks: Vec::new(),
            raises: Vec::new(),
            flight: None,
            lib: Some(Lib {
                kind: LibKind::Init,
                events: 0,
                pair: NONE,
                write: None,
                refused: None,
            }),
            ready: false,
            imported: false,
            failures: 0,
            retry_at: None,
            out: Vec::new(),
        })
    }

    /// After `Action::Ready`: give every pair of the archive to the library
    /// (`wfas3_pair_import`, slot `i` for pair `i`), check that the peer key
    /// the library reads for it is the first field of its WFSS record
    /// (otherwise the archive is not read: section 6.4), and turn on the
    /// asynchronous stores (`wfas3_store_async`).
    pub fn import(&mut self, dev: &mut Device) -> Result<(), Error> {
        if !self.ready || self.imported {
            return Err(Error::State);
        }
        for (&slot, s) in &self.slots {
            dev.pair_import(slot, s.wfas.expose())?;
            let info = PairInfo::read(dev, slot)?;
            if info.peer != s.peer || info.guest {
                return Err(Error::Format(WireError::Range));
            }
        }
        dev.store_async(true)?;
        self.imported = true;
        Ok(())
    }

    /// An output of the library. If it asks for stores (it must then be
    /// held: asynchronous stores), the records are taken now, in this turn
    /// (section 5.3): `Ok(true)`, and its events wait for `Action::Library`;
    /// until then no call that changes the library. `Ok(false)`: it
    /// asks for nothing, its events may be acted on at once.
    pub fn library(&mut self, dev: &Device, out: &Out) -> Result<bool, Error> {
        if !self.imported {
            return Err(Error::State);
        }
        let events = out.events();
        if events & STORES == 0 {
            return Ok(false);
        }
        if !out.held() || self.lib.is_some() {
            return Err(Error::State);
        }
        let st = self.read_stores(dev, out)?;
        let refused = self.apply_stores(st)?;
        self.hold(events, out.pair(), refused)?;
        Ok(true)
    }

    /// Read the records an output asks to store, now (section 5.3).
    pub(crate) fn read_stores(&self, dev: &Device, out: &Out) -> Result<Stores, Error> {
        let events = out.events();
        let pair = out.pair();
        let mut st = Stores {
            erased: (events & EV_PAIR_ERASED != 0).then_some(pair),
            device: None,
            pair: None,
        };
        if events & EV_STORE_DEVICE != 0 {
            let mut rec = Secret::<DEVICE_RECORD_LEN>::zero();
            dev.export(rec.expose_mut())?;
            st.device = Some(rec);
        }
        if events & EV_STORE_PAIR != 0 {
            let info = PairInfo::read(dev, pair)?;
            if !info.guest {
                let mut rec = Secret::<WFAS_PAIR_LEN>::zero();
                dev.pair_export(pair, rec.expose_mut())?;
                let new = if self.slots.contains_key(&pair) || info.suspect {
                    // A suspect pair the archive does not have: WFAS v3
                    // derives nothing from its keys, so it has no WFSS
                    // record and is not taken (section 6.4).
                    None
                } else {
                    let declared = (events & EV_PAIRED != 0).then(|| out.name());
                    Some(new_pair(dev, pair, declared)?)
                };
                st.pair = Some(PairStore {
                    pair,
                    peer: info.peer,
                    wfas: rec,
                    new,
                });
            }
        }
        Ok(st)
    }

    /// Put stores in the state: they go with the next write. Returns the
    /// slot of a new pair the archive does not take (section 6.4).
    pub(crate) fn apply_stores(&mut self, st: Stores) -> Result<Option<u32>, Error> {
        if let Some(pair) = st.erased {
            // A removed pair holds at once (it restricts).
            self.slots.remove(&pair);
        }
        if let Some(rec) = st.device {
            self.device = rec;
        }
        let mut refused = None;
        if let Some(p) = st.pair {
            if let Some(s) = self.slots.get_mut(&p.pair) {
                if s.peer != p.peer {
                    return Err(Error::State);
                }
                s.wfas = p.wfas;
            } else {
                match p.new {
                    Some(r) if r.peer_pub != p.peer => return Err(Error::State),
                    Some(r)
                        if self.slots.len() < MAX_PAIRS
                            && !self.slots.values().any(|s| s.peer == p.peer) =>
                    {
                        self.add(p.pair, p.wfas, &r);
                    }
                    // The archive cannot take it (section 6.4).
                    _ => refused = Some(p.pair),
                }
            }
        }
        self.pending = true;
        Ok(refused)
    }

    /// The library holds an output whose stores are now in the state.
    pub(crate) fn hold(
        &mut self,
        events: u32,
        pair: u32,
        refused: Option<u32>,
    ) -> Result<(), Error> {
        if self.lib.is_some() {
            return Err(Error::State);
        }
        self.lib = Some(Lib {
            kind: LibKind::Output,
            events: events & !STORES,
            pair,
            write: None,
            refused,
        });
        Ok(())
    }

    /// The stores of the held output are on the disk.
    fn release(&mut self) {
        if let Some(l) = self.lib.take_if(|l| l.kind == LibKind::Output) {
            if let Some(pair) = l.refused {
                self.out.push(Action::PairRefused { pair });
            }
            self.out.push(Action::Library {
                events: l.events,
                pair: l.pair,
            });
        }
    }

    fn add(&mut self, pair: u32, wfas: Secret<WFAS_PAIR_LEN>, r: &PairRecord) {
        let seq = self.seq();
        self.slots.insert(
            pair,
            Slot {
                peer: r.peer_pub,
                name: r.name,
                wfas,
                opens: Chain {
                    image: r.opens.duplicate(),
                    seq,
                },
                answers: Chain {
                    image: r.answers.duplicate(),
                    seq,
                },
                perms: Slot::perms_new(r.permissions()),
                perm_seq: seq,
            },
        );
    }

    fn seq(&mut self) -> u64 {
        let s = self.next_seq;
        self.next_seq = self.next_seq.wrapping_add(1);
        s
    }

    /// `Action::Write` of a machine, at raw instant `now`: `record` is the
    /// whole image of the chain; the write is answered by the first write
    /// that starts after this call. A pair no longer in the archive (removed:
    /// its machine lives until the `Action::Library` of the removal) is
    /// answered at once with ok = false, so no answer for it is left when a
    /// new pair takes its slot. A guest pair is never written: its writes do
    /// not come here (section 6.6).
    pub fn write_chain(
        &mut self,
        pair: u32,
        side: Side,
        write: u64,
        record: &ChainRecord,
        advancing: bool,
        now: u64,
    ) -> Result<(), Error> {
        self.check()?;
        if !chain_valid(record) {
            return Err(Error::Format(WireError::Range));
        }
        let seq = self.seq();
        let Some(s) = self.slots.get_mut(&pair) else {
            self.out.push(Action::ChainDone {
                pair,
                side,
                write,
                ok: false,
                started: now,
                ended: now,
            });
            return Ok(());
        };
        let c = s.chain_mut(side);
        c.image = record.duplicate();
        c.seq = seq;
        let peer = s.peer;
        self.asks.push(Ask {
            pair,
            peer,
            side,
            write,
            advancing,
            seq,
        });
        self.pending = true;
        Ok(())
    }

    /// `Action::Dirty` of a machine: the whole image of the chain, to write
    /// with the next write; nobody waits for it.
    pub fn dirty_chain(
        &mut self,
        pair: u32,
        side: Side,
        record: &ChainRecord,
    ) -> Result<(), Error> {
        self.check()?;
        if !chain_valid(record) {
            return Err(Error::Format(WireError::Range));
        }
        let seq = self.seq();
        if let Some(s) = self.slots.get_mut(&pair) {
            let c = s.chain_mut(side);
            c.image = record.duplicate();
            c.seq = seq;
            self.pending = true;
        }
        Ok(())
    }

    /// New settings (section 6.7), written with the next write. Every
    /// switch is in force at once, except the switch of control without
    /// confirmation when it is turned on: it raises what a peer may do, so
    /// it is in force only when its write succeeded (section 6.6). Then
    /// `Some(ticket)`, answered by `Action::SettingsDone`; turned off it is
    /// in force at once.
    pub fn set_settings(&mut self, settings: &Settings) -> Result<Option<u64>, Error> {
        self.check()?;
        Settings::parse(&settings.to_bytes())?;
        self.settings = settings.clone();
        self.pending = true;
        let seq = self.seq();
        self.switch_seq = seq;
        if !self.switch.set(u8::from(settings.unattended)) {
            return Ok(None);
        }
        let ticket = self.next_ticket;
        self.next_ticket = self.next_ticket.wrapping_add(1);
        self.switch_raises.push(ticket);
        Ok(Some(ticket))
    }

    /// The local name the person gave a pair, cleaned as WFAS v3 13.2 and
    /// zero padded (sections 6.5 and 6.3): in force at once.
    pub fn set_name(&mut self, pair: u32, raw: &[u8; 32]) -> Result<(), Error> {
        self.check()?;
        let name = clean_name(raw);
        if !name_valid(&name) {
            return Err(Error::Format(WireError::Range));
        }
        let s = self.slots.get_mut(&pair).ok_or(Error::State)?;
        s.name = name;
        self.pending = true;
        Ok(())
    }

    /// The permissions of a pair (section 6.5), a canonical state
    /// ([`WireError::Range`] otherwise). Each of the four fields is taken
    /// by itself: a lowered one is in force at once (it restricts); a
    /// raised one only when its write succeeded: then `Some(ticket)`,
    /// answered by `Action::PermissionDone`.
    pub fn set_permission(&mut self, pair: u32, perms: &Permissions) -> Result<Option<u64>, Error> {
        self.check()?;
        if !perms.canonical() {
            return Err(Error::Format(WireError::Range));
        }
        if !self.slots.contains_key(&pair) {
            return Err(Error::State);
        }
        let seq = self.seq();
        let s = self.slots.get_mut(&pair).ok_or(Error::State)?;
        let lv = levels(*perms);
        let mut raised = false;
        for (p, &v) in s.perms.iter_mut().zip(lv.iter()) {
            raised |= p.set(v);
        }
        s.canonicalize();
        s.perm_seq = seq;
        let peer = s.peer;
        self.pending = true;
        if !raised {
            return Ok(None);
        }
        let ticket = self.next_ticket;
        self.next_ticket = self.next_ticket.wrapping_add(1);
        self.raises.push(Raise {
            pair,
            peer,
            ticket,
            levels: lv,
        });
        Ok(Some(ticket))
    }

    fn check(&self) -> Result<(), Error> {
        if self.imported {
            Ok(())
        } else {
            Err(Error::State)
        }
    }

    /// The image of the state now, checked as a reader checks it.
    fn image(&self) -> Result<SecretBytes, Error> {
        let mut records: Vec<(&Secret<WFAS_PAIR_LEN>, PairRecord)> =
            self.slots.values().map(|s| (&s.wfas, s.record())).collect();
        records.sort_by_key(|a| a.1.peer_pub);
        let refs: Vec<(&[u8; WFAS_PAIR_LEN], &PairRecord)> =
            records.iter().map(|(w, r)| (w.expose(), r)).collect();
        let len = image_len(refs.len()).ok_or(Error::State)?;
        let mut image = SecretBytes::zero(len);
        write_image(
            image.expose_mut(),
            self.device.expose(),
            &self.settings,
            &refs,
        )?;
        Image::parse(image.expose())?;
        Ok(image)
    }

    /// Start a write if none runs, something is pending and the wait after
    /// a failure is over: one image with every modification made so far,
    /// sealed with a new salt (`Action::Write`). `k_arch` stays with the
    /// caller.
    pub fn poll(&mut self, now: u64, rng: &mut dyn Rng, k_arch: &[u8; 32]) -> Result<(), Error> {
        if self.flight.is_some() || !self.pending || self.retry_at.is_some_and(|t| now < t) {
            return Ok(());
        }
        let image = self.image()?;
        let mut salt = Secret::<32>::zero();
        rng.fill(salt.expose_mut())?;
        let mut name = [0u8; 8];
        rng.fill(&mut name)?;
        let file = seal(k_arch, salt.expose(), image.expose())?;
        let write = self.next_write;
        self.next_write = self.next_write.wrapping_add(1);
        self.pending = false;
        self.retry_at = None;
        if let Some(l) = self.lib.as_mut()
            && l.write.is_none()
        {
            l.write = Some(write);
        }
        let perms = self
            .slots
            .iter()
            .map(|(&pair, s)| Carried {
                pair,
                peer: s.peer,
                levels: s.perms.map(|x| x.image),
                perm_seq: s.perm_seq,
            })
            .collect();
        let switch = CarriedSwitch {
            level: self.switch.image,
            seq: self.switch_seq,
            tickets: core::mem::take(&mut self.switch_raises),
        };
        self.flight = Some(Flight {
            write,
            started: now,
            image,
            asks: core::mem::take(&mut self.asks),
            raises: core::mem::take(&mut self.raises),
            perms,
            switch,
        });
        self.out.push(Action::Write {
            write,
            file,
            tmp: tmp_name(&name),
        });
        Ok(())
    }

    /// The write `write` ended at raw instant `now`, on the disk (`ok`) or
    /// failed. If it carried the stores the library waits for, the writer
    /// calls `wfas3_store_done` with `out`: after a success `out` carries the
    /// datagram the library kept (`Action::Library`); after a failure the
    /// library asks for the same stores again, and the writer takes them
    /// for the next write.
    pub fn done(
        &mut self,
        write: u64,
        ok: bool,
        now: u64,
        dev: &mut Device,
        out: &mut Out,
    ) -> Result<(), Error> {
        self.done_with(write, ok, now, &mut |w: &Self, ok| {
            dev.store_done(ok, out)?;
            if ok {
                return Ok(None);
            }
            // The same stores, asked again.
            if out.events() & STORES == 0 || !out.held() {
                return Err(Error::State);
            }
            w.read_stores(dev, out).map(Some)
        })
    }

    /// `done`, with `lib` in place of `wfas3_store_done`: it returns the
    /// stores asked again after a failure.
    pub(crate) fn done_with(
        &mut self,
        write: u64,
        ok: bool,
        now: u64,
        lib: &mut StoreDone<'_>,
    ) -> Result<(), Error> {
        match self.finish(write, ok, now)? {
            None => {}
            Some(LibKind::Init) => {
                if ok {
                    self.ready = true;
                    self.out.push(Action::Ready);
                }
            }
            Some(LibKind::Output) => {
                let again = lib(self, ok)?;
                if ok {
                    self.release();
                } else {
                    let refused = self.apply_stores(again.ok_or(Error::State)?)?;
                    if let Some(l) = self.lib.as_mut() {
                        l.refused = l.refused.or(refused);
                    }
                }
            }
        }
        Ok(())
    }

    /// The pairs are in the library (fuzz driver, without a device).
    #[cfg(any(test, feature = "fuzz-api"))]
    pub(crate) fn assume_imported(&mut self) {
        if self.ready {
            self.imported = true;
        }
    }

    /// The end of a write without the library: what it answers, what it
    /// drops. The kind of the stores of the library it carried, if any;
    /// after a failure they stay to be written.
    fn finish(&mut self, write: u64, ok: bool, now: u64) -> Result<Option<LibKind>, Error> {
        let f = self
            .flight
            .take_if(|f| f.write == write)
            .ok_or(Error::State)?;
        let mut drop_from: Vec<(u32, Side)> = Vec::new();
        for a in &f.asks {
            let here = self.slots.get(&a.pair).filter(|s| s.peer == a.peer);
            if !ok && a.advancing && here.is_some_and(|s| s.chain(a.side).seq == a.seq) {
                drop_from.push((a.pair, a.side));
            }
            self.out.push(Action::ChainDone {
                pair: a.pair,
                side: a.side,
                write: a.write,
                ok: ok && here.is_some(),
                started: f.started,
                ended: now,
            });
        }
        if !drop_from.is_empty() {
            self.back_to_disk(&drop_from)?;
        }
        for c in &f.perms {
            if let Some(s) = self.slots.get_mut(&c.pair).filter(|s| s.peer == c.peer) {
                let unchanged = s.perm_seq == c.perm_seq;
                for (p, &v) in s.perms.iter_mut().zip(c.levels.iter()) {
                    p.ended(v, ok, unchanged);
                }
                s.canonicalize();
            }
        }
        for r in &f.raises {
            let in_force = self.slots.get(&r.pair).is_some_and(|s| {
                s.peer == r.peer
                    && s.perms
                        .iter()
                        .zip(r.levels.iter())
                        .all(|(p, &v)| p.state >= v)
            });
            self.out.push(Action::PermissionDone {
                pair: r.pair,
                ticket: r.ticket,
                ok: ok && in_force,
            });
        }
        let unchanged = self.switch_seq == f.switch.seq;
        self.switch.ended(f.switch.level, ok, unchanged);
        if !ok && unchanged {
            // The image goes back to the switch in force: the next write
            // carries the value in force, as for a permission.
            self.settings.unattended = self.switch.image != 0;
        }
        for &ticket in &f.switch.tickets {
            self.out.push(Action::SettingsDone {
                ticket,
                ok: ok && self.switch.state != 0,
            });
        }
        let mut lib = None;
        if let Some(l) = self.lib.as_mut()
            && l.write == Some(write)
        {
            lib = Some(l.kind);
            if ok {
                if l.kind == LibKind::Init {
                    self.lib = None;
                }
            } else {
                l.write = None;
            }
        }
        if ok {
            self.disk = Some(f.image);
            self.failures = 0;
        } else {
            self.failures = self.failures.saturating_add(1);
            let shift = self.failures.saturating_sub(1).min(6);
            let wait = WRITE_RETRY_MS
                .saturating_mul(1u64 << shift)
                .min(WRITE_RETRY_MAX_MS);
            let at = now.saturating_add(wait);
            self.retry_at = Some(at);
            self.pending = true;
            self.out.push(Action::Failed);
            self.out.push(Action::Wake(at));
        }
        Ok(lib)
    }

    /// After a failed write: these chains go back to their image on the
    /// disk, without the advancing change that failed.
    fn back_to_disk(&mut self, chains: &[(u32, Side)]) -> Result<(), Error> {
        let Some(disk) = self.disk.as_ref() else {
            return Ok(());
        };
        let img = Image::parse(disk.expose())?;
        for i in 0..img.pair_count() {
            let p = img.pair(i)?;
            for &(pair, side) in chains {
                if let Some(s) = self.slots.get_mut(&pair)
                    && s.peer == p.wfss.peer_pub
                {
                    s.chain_mut(side).image = match side {
                        Side::Opens => p.wfss.opens.duplicate(),
                        Side::Answers => p.wfss.answers.duplicate(),
                    };
                }
            }
        }
        Ok(())
    }

    /// The outputs since the last call.
    pub fn take(&mut self) -> Vec<Action> {
        core::mem::take(&mut self.out)
    }

    /// The record of `wfas3_device_init` is on the disk.
    #[must_use]
    pub fn ready(&self) -> bool {
        self.ready
    }

    /// The library waits for a store: no call that changes it (section 5.3).
    #[must_use]
    pub fn library_waiting(&self) -> bool {
        self.lib.is_some()
    }

    /// A write runs.
    #[must_use]
    pub fn busy(&self) -> bool {
        self.flight.is_some()
    }

    /// A modification waits for a write.
    #[must_use]
    pub fn pending(&self) -> bool {
        self.pending
    }

    /// The settings to write: in force, except `unattended`
    /// (`unattended_in_force`).
    #[must_use]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// The switch of control without confirmation in force (section 6.7,
    /// bit 5).
    #[must_use]
    pub fn unattended_in_force(&self) -> bool {
        self.switch.state != 0
    }

    /// The pair slots of the archive, in order.
    pub fn pairs(&self) -> impl Iterator<Item = u32> + '_ {
        self.slots.keys().copied()
    }

    /// The last image of a chain: at start, the record to give its machine.
    #[must_use]
    pub fn record(&self, pair: u32, side: Side) -> Option<ChainRecord> {
        self.slots
            .get(&pair)
            .map(|s| s.chain(side).image.duplicate())
    }

    /// The peer static public key of a pair.
    #[must_use]
    pub fn peer(&self, pair: u32) -> Option<[u8; 32]> {
        self.slots.get(&pair).map(|s| s.peer)
    }

    /// The local name of a pair.
    #[must_use]
    pub fn name(&self, pair: u32) -> Option<[u8; 32]> {
        self.slots.get(&pair).map(|s| s.name)
    }

    /// The permissions in force for a pair, canonical (a field the control
    /// in force does not use is told at its lowest level).
    #[must_use]
    pub fn permission(&self, pair: u32) -> Option<Permissions> {
        self.slots
            .get(&pair)
            .map(|s| canonical_of(s.perms.map(|x| x.state)))
    }

    /// The permissions to write for a pair: the last state given.
    #[must_use]
    pub fn permission_image(&self, pair: u32) -> Option<Permissions> {
        self.slots
            .get(&pair)
            .map(|s| canonical_of(s.perms.map(|x| x.image)))
    }
}
