// Fuzz driver of the archive writer (crate::writer, section 6.6 of the
// specification), without a device: the input plays the library of
// WFAS v3 (the record of wfas3_device_init, then outputs that ask for
// stores: the device record, a pair record, a new pair, also one whose peer
// key is that of another pair, a removal; each held until its stores are
// done, and asked again after a failed write), the machines of the chains
// (writes, advancing or not, and dirty images, also for a pair removed whose
// machine still lives; after a failed advancing write the machine may give
// its state again), the person (settings, local names, permissions raised
// and lowered), the disk (each write ends well or fails, at any instant) and
// the clock. A shadow model keeps what the writer must hold, written apart
// from the writer. After every call these properties must hold:
//
//   W-1 one write at a time: no `Action::Write` while a write runs;
//   W-2 every file opens with K_arch in the order of section 6.3 and holds a
//       valid image; the salts and the names of the temporary files never
//       repeat, and the names have the form of section 6.1;
//   W-3 the last image: every write carries, when it starts, the state of
//       the shadow: the device record and the WFAS v3 records last stored,
//       the settings, the pairs (no pair refused by section 6.4), their
//       names, the permissions to write and the last image of each chain,
//       except a chain whose advancing image failed and was not given again
//       since, which is the one of the last image on the disk (section 6.6);
//   W-4 every chain write is answered once: at once with ok = 0 if its pair
//       is not in the archive, otherwise by the first write that started
//       after it, with the instants of that write, ok only if that write
//       succeeded and the pair is still in the archive;
//   W-5 the events of a held output (`Action::Library`) come once, at
//       the end of a successful write that started after the output was
//       held, and no other; `Action::Ready` once, at the first successful
//       write; `Action::PairRefused` just before the `Action::Library` of the
//       output whose new pair has the peer key of a pair of the archive;
//   W-6 after a failed write, `Action::Failed` and `Action::Wake` at the end
//       of the wait, and no write starts before it (1 s, doubled at every
//       failure in a row, at most 60 s; section 6.6);
//   W-7 each of the four permissions of a pair (screen, control, limit,
//       bit 0 of byte 791) in force is never above the one to write; it
//       rises only at the end of a successful write that carried the new
//       value; after a successful write with no change of the permissions
//       of the pair since it started, it is the one written; a raise is
//       answered once, by the first write after it, ok only if it is then
//       in force; the permissions in force are told canonical (section
//       6.5); the switch of control without confirmation (section 6.7, bit
//       5) follows the same rules, answered by `Action::SettingsDone`;
//   W-8 a modification not yet in a write is in a write at the first poll
//       that may start one, and a poll starts no write without one.
//
// Its unit tests replay on the writer six cases where a writer goes wrong
// easily: writes in parallel, a failed write retried, restricting changes
// lost, a queue of writes, a flood of stores, and stores after a failure.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The fuzz driver of the archive writer, with a shadow model.

use alloc::collections::{BTreeMap, BTreeSet};
use alloc::vec::Vec;

use wfas3_sys::consts::{
    EV_ENTRY_KEYS, EV_PAIR_ERASED, EV_PAIRED, EV_STORE_DEVICE, EV_STORE_PAIR, EV_SUSPECT,
};
use wfss_wire::chain::{CHAIN_LEN, ChainRecord, HISTORY};
use wfss_wire::store::{
    Control, DEVICE_RECORD_LEN, IFNAME_LEN, INTERFACES, Image, Limit, MAX_PAIRS, PairRecord,
    Permissions, Screen, Settings, WFAS_PAIR_LEN, image_len, write_image,
};

use crate::archive::{TMP_NAME_LEN, TMP_PREFIX, clean_name, open};
use crate::fuzz::{Choices, Det};
use crate::rng::Rng;
use crate::secret::Secret;
use crate::writer::{Action, PairStore, Side, Stores, WRITE_RETRY_MAX_MS, WRITE_RETRY_MS, Writer};

/// At most this many choices per stream.
const STEPS: usize = 400;
/// The two store bits of an output.
const STORES: u32 = EV_STORE_PAIR | EV_STORE_DEVICE;
/// The slots of the library.
const LIB_SLOTS: u32 = 64;

/// What a run reached, for the unit tests and the corpus.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WriterReached {
    /// Writes started.
    pub writes: u32,
    /// Writes failed.
    pub failed: u32,
    /// Chain writes answered ok.
    pub chain_ok: u32,
    /// Chain writes answered not ok by a write.
    pub chain_failed: u32,
    /// Chain writes answered at once (pair not in the archive).
    pub at_once: u32,
    /// Chains put back to the disk image (section 6.6).
    pub reverted: u32,
    /// Held outputs released (`Action::Library`).
    pub library: u32,
    /// Stores asked again after a failed write.
    pub again: u32,
    /// New pairs refused (section 6.4).
    pub refused: u32,
    /// Pairs removed.
    pub removed: u32,
    /// Raises in force.
    pub raised: u32,
    /// Raises answered not ok.
    pub raise_failed: u32,
    /// Raises of the switch of control without confirmation in force.
    pub switch_raised: u32,
}

/// One chain of the shadow: its image and the number of the give that set
/// it.
struct ShadowChain {
    bytes: [u8; CHAIN_LEN],
    given: u64,
}

/// One pair of the archive as the writer must hold it.
struct ShadowPair {
    peer: [u8; 32],
    wfas: [u8; WFAS_PAIR_LEN],
    name: [u8; 32],
    opens: ShadowChain,
    answers: ShadowChain,
    /// The permissions to write (screen, control, limit, bit 0 of 791).
    image: Levels,
    /// The permissions in force.
    force: Levels,
    /// The number of the last `set_permission`.
    perm_set: u64,
}

impl ShadowPair {
    fn chain(&self, side: Side) -> &ShadowChain {
        match side {
            Side::Opens => &self.opens,
            Side::Answers => &self.answers,
        }
    }

    fn chain_mut(&mut self, side: Side) -> &mut ShadowChain {
        match side {
            Side::Opens => &mut self.opens,
            Side::Answers => &mut self.answers,
        }
    }
}

/// A chain write waiting for its answer.
struct Asked {
    pair: u32,
    peer: Option<[u8; 32]>,
    side: Side,
    advancing: bool,
    given: u64,
    /// The write that answers it, once one started.
    by: Option<u64>,
}

/// A raise waiting for its answer.
struct Raised {
    pair: u32,
    peer: [u8; 32],
    levels: Levels,
    by: Option<u64>,
}

/// The output the library holds.
struct Held {
    events: u32,
    pair: u32,
    refused: bool,
    by: Option<u64>,
}

/// An output of the library that asks for stores.
struct LibOut {
    events: u32,
    pair: u32,
    erased: Option<u32>,
    /// It asks for a pair store.
    store_pair: bool,
    /// The name the peer declared, with a new pair.
    declared: Option<[u8; 32]>,
}

/// A pair of the library.
struct LibPair {
    peer: [u8; 32],
    wfas: [u8; WFAS_PAIR_LEN],
    /// Marked suspect: WFAS v3 derives nothing from its keys.
    suspect: bool,
}

/// The permissions a write carries for one slot: the peer, the values and
/// the number of the last set.
type Carried = ([u8; 32], Levels, u64);

/// The four permissions of a pair as levels, each growing with what it
/// allows: screen, control, limit, bit 0 of byte 791.
type Levels = [u8; 4];

/// The write in progress, as the shadow saw it start.
struct Flight {
    write: u64,
    started: u64,
    image: Vec<u8>,
    /// Per slot: the peer, the permissions carried and the number of the
    /// last set.
    perms: BTreeMap<u32, Carried>,
    /// The switch carried and the number of its last set.
    switch: (u8, u64),
}

/// The call whose outputs are checked.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Call {
    /// A modification.
    Modify,
    /// `poll`.
    Poll,
    /// The end of a write.
    Done { write: u64, ok: bool, started: u64 },
}

struct Run<'a> {
    ch: Choices<'a>,
    rng: Det,
    wrng: Det,
    k_arch: [u8; 32],
    w: Writer,
    now: u64,
    // The library.
    lib_device: [u8; DEVICE_RECORD_LEN],
    lib_pairs: BTreeMap<u32, LibPair>,
    held: Option<Held>,
    to_remove: Vec<u32>,
    // The machines of the chains: the pairs they belong to.
    live: BTreeMap<u32, [u8; 32]>,
    next_id: u64,
    regive: Vec<(u32, Side)>,
    // The shadow.
    ready: bool,
    imported: bool,
    init_by: Option<u64>,
    device: [u8; DEVICE_RECORD_LEN],
    settings: Settings,
    /// The switch of control without confirmation in force, and the number
    /// of the last `set_settings`.
    switch_force: u8,
    switch_set: u64,
    /// The raises of the switch to answer: ticket, then the write that
    /// carries it.
    switch_raises: BTreeMap<u64, Option<u64>>,
    pairs: BTreeMap<u32, ShadowPair>,
    disk: Option<Vec<u8>>,
    given: u64,
    pending: bool,
    failures: u32,
    retry_at: Option<u64>,
    flight: Option<Flight>,
    asks: BTreeMap<u64, Asked>,
    raises: BTreeMap<u64, Raised>,
    salts: BTreeSet<[u8; 32]>,
    tmps: BTreeSet<[u8; TMP_NAME_LEN]>,
    reached: WriterReached,
}

fn screen_of(v: u8) -> Screen {
    match v {
        0 => Screen::Never,
        1 => Screen::Ask,
        _ => Screen::Always,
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
    match v {
        0 => Limit::Minutes30,
        1 => Limit::Hour1,
        2 => Limit::Hours4,
        3 => Limit::Hours8,
        _ => Limit::Unlimited,
    }
}

fn levels_of(r: &PairRecord) -> Levels {
    [
        screen_level(r.screen),
        control_level(r.control),
        r.limit.level(),
        u8::from(r.while_used),
    ]
}

/// The levels told as section 6.5 holds them: what the control does not
/// use at its lowest. Written apart from the writer.
fn told(l: Levels) -> Permissions {
    let control = control_of(l[1]);
    let keep = control != Control::Never;
    Permissions {
        screen: screen_of(l[0]),
        control,
        limit: if keep {
            limit_of(l[2])
        } else {
            Limit::Minutes30
        },
        while_used: control == Control::Unattended && l[3] != 0,
    }
}

/// The levels of what `told` tells: canonical.
fn canon(l: Levels) -> Levels {
    let p = told(l);
    [
        screen_level(p.screen),
        control_level(p.control),
        p.limit.level(),
        u8::from(p.while_used),
    ]
}

/// A canonical state from two bytes of the input.
fn canonical_levels(a: u8, b: u8) -> Levels {
    let control = (a >> 2) % 3;
    let limit = if control == 0 { 0 } else { b % 5 };
    let used = u8::from(control == 2 && b & 0x80 != 0);
    [a % 3, control, limit, used]
}

fn screen_level(s: Screen) -> u8 {
    match s {
        Screen::Never => 0,
        Screen::Ask => 1,
        Screen::Always => 2,
    }
}

fn control_level(c: Control) -> u8 {
    match c {
        Control::Never => 0,
        Control::Ask => 1,
        Control::Unattended => 2,
    }
}

/// The wait after `n` failed writes in a row (section 6.6), written apart
/// from the writer.
fn wait(n: u32) -> u64 {
    let mut w = WRITE_RETRY_MS;
    for _ in 1..n {
        w = w.saturating_mul(2);
        if w >= WRITE_RETRY_MAX_MS {
            return WRITE_RETRY_MAX_MS;
        }
    }
    w.min(WRITE_RETRY_MAX_MS)
}

fn chain_of(r: &PairRecord, side: Side) -> [u8; CHAIN_LEN] {
    match side {
        Side::Opens => *r.opens.to_bytes(),
        Side::Answers => *r.answers.to_bytes(),
    }
}

impl<'a> Run<'a> {
    fn new(data: &'a [u8]) -> Option<Self> {
        let mut r = Self {
            ch: Choices { data, at: 0 },
            rng: Det::new(b"wfss fuzz writer").ok()?,
            wrng: Det::new(b"wfss fuzz writer salts").ok()?,
            k_arch: [0; 32],
            w: Writer::start(None, &[0; DEVICE_RECORD_LEN]).ok()?,
            now: 1_000,
            lib_device: [0; DEVICE_RECORD_LEN],
            lib_pairs: BTreeMap::new(),
            held: None,
            to_remove: Vec::new(),
            live: BTreeMap::new(),
            next_id: 0,
            regive: Vec::new(),
            ready: false,
            imported: false,
            init_by: None,
            device: [0; DEVICE_RECORD_LEN],
            settings: Settings::default(),
            switch_force: 0,
            switch_set: 0,
            switch_raises: BTreeMap::new(),
            pairs: BTreeMap::new(),
            disk: None,
            given: 0,
            pending: true,
            failures: 0,
            retry_at: None,
            flight: None,
            asks: BTreeMap::new(),
            raises: BTreeMap::new(),
            salts: BTreeSet::new(),
            tmps: BTreeSet::new(),
            reached: WriterReached::default(),
        };
        let mut k = [0u8; 32];
        r.fill(&mut k);
        r.k_arch = k;
        // The archive read at start, or none (first start).
        let image = if r.ch.byte().is_multiple_of(4) {
            None
        } else {
            Some(r.archive()?)
        };
        // The record of wfas3_device_init.
        let mut dev = [0u8; DEVICE_RECORD_LEN];
        r.fill(&mut dev);
        r.lib_device = dev;
        r.device = dev;
        r.w = Writer::start(image.as_deref(), &dev).ok()?;
        r.disk = image;
        Some(r)
    }

    fn fill(&mut self, out: &mut [u8]) {
        let ok = self.rng.fill(out).is_ok();
        assert!(ok, "the random source of the driver");
    }

    fn key(&mut self) -> [u8; 32] {
        let mut k = [0u8; 32];
        while k.iter().all(|&b| b == 0) {
            self.fill(&mut k);
        }
        k
    }

    fn give(&mut self) -> u64 {
        self.given += 1;
        self.given
    }

    /// A chain record in its ranges.
    fn chain(&mut self) -> ChainRecord {
        let mut c = ChainRecord {
            cur: self.key(),
            cand: [0; 32],
            history: [[0; 16]; HISTORY],
            confirmation: [0; 16],
            anchor: [0; 16],
            errors: 0,
            blocked: false,
            hello_counter: 0,
        };
        let flags = self.ch.byte();
        if flags & 1 != 0 {
            c.cand = self.key();
        }
        let used = self.ch.below(HISTORY + 1);
        let start = HISTORY.saturating_sub(used);
        for h in c.history.iter_mut().skip(start) {
            let mut fp = [0u8; 16];
            while fp.iter().all(|&b| b == 0) {
                self.fill(&mut fp);
            }
            *h = fp;
        }
        if flags & 2 != 0 {
            self.fill(&mut c.confirmation);
        }
        if flags & 4 != 0 {
            self.fill(&mut c.anchor);
        }
        c.errors = self.ch.byte();
        c.blocked = flags & 8 != 0;
        let mut ctr = [0u8; 8];
        self.fill(&mut ctr);
        c.hello_counter = u64::from_be_bytes(ctr) >> (1 + (flags >> 4));
        c
    }

    fn name(&mut self) -> [u8; 32] {
        let mut raw = [0u8; 32];
        if self.ch.byte() & 1 == 0 {
            // Printable ASCII of a random length.
            let len = self.ch.below(33);
            let mut b = [0u8; 32];
            self.fill(&mut b);
            for (d, s) in raw.iter_mut().zip(b.iter()).take(len) {
                *d = 0x20 + s % 0x5F;
            }
        } else {
            self.fill(&mut raw);
        }
        clean_name(&raw)
    }

    fn settings_new(&mut self) -> Settings {
        let mut s = Settings {
            max_viewers: 1 + self.ch.byte() % 16,
            ..Settings::default()
        };
        let flags = self.ch.byte();
        s.multicast = flags & 1 != 0;
        s.dscp = flags & 2 != 0;
        s.super_blocked = flags & 4 != 0;
        s.software_encoder_only = flags & 8 != 0;
        s.sharing = flags & 16 != 0;
        s.unattended = flags & 32 != 0;
        let n = self.ch.below(INTERFACES + 1);
        let mut count = 0u8;
        for i in s.interfaces.iter_mut().take(n) {
            let len = 1 + self.ch.below(IFNAME_LEN - 1);
            let mut b = [0u8; IFNAME_LEN];
            self.fill(&mut b);
            for (d, x) in i.iter_mut().zip(b.iter()).take(len) {
                *d = b'a' + x % 26;
            }
            count += 1;
        }
        s.interface_count = count;
        s
    }

    /// An archive with up to 6 pairs, pair i in slot i.
    fn archive(&mut self) -> Option<Vec<u8>> {
        let n = self.ch.below(7);
        let mut made: Vec<([u8; WFAS_PAIR_LEN], PairRecord)> = Vec::new();
        for _ in 0..n {
            let peer = self.key();
            if made.iter().any(|(_, r)| r.peer_pub == peer) {
                continue;
            }
            let mut wfas = [0u8; WFAS_PAIR_LEN];
            self.fill(&mut wfas);
            let l = canonical_levels(self.ch.byte(), self.ch.byte());
            let p = told(l);
            let rec = PairRecord {
                peer_pub: peer,
                name: self.name(),
                opens: self.chain(),
                answers: self.chain(),
                screen: p.screen,
                control: p.control,
                limit: p.limit,
                while_used: p.while_used,
            };
            made.push((wfas, rec));
        }
        made.sort_by_key(|x| x.1.peer_pub);
        let settings = if self.ch.byte() & 1 == 0 {
            Settings::default()
        } else {
            self.settings_new()
        };
        let mut old = [0u8; DEVICE_RECORD_LEN];
        self.fill(&mut old);
        let rows: Vec<(&[u8; WFAS_PAIR_LEN], &PairRecord)> =
            made.iter().map(|(w, r)| (w, r)).collect();
        let mut image = alloc::vec![0u8; image_len(rows.len())?];
        write_image(&mut image, &old, &settings, &rows).ok()?;
        for (slot, (wfas, rec)) in (0u32..).zip(made.iter()) {
            let g = self.give();
            self.lib_pairs.insert(
                slot,
                LibPair {
                    peer: rec.peer_pub,
                    wfas: *wfas,
                    suspect: false,
                },
            );
            let perms = levels_of(rec);
            self.pairs.insert(
                slot,
                ShadowPair {
                    peer: rec.peer_pub,
                    wfas: *wfas,
                    name: rec.name,
                    opens: ShadowChain {
                        bytes: chain_of(rec, Side::Opens),
                        given: g,
                    },
                    answers: ShadowChain {
                        bytes: chain_of(rec, Side::Answers),
                        given: g,
                    },
                    image: perms,
                    force: perms,
                    perm_set: 0,
                },
            );
        }
        self.switch_force = u8::from(settings.unattended);
        self.settings = settings;
        Some(image)
    }

    // ------------------------------------------------------------------
    // The checks.

    /// W-3: the image a write carries is the shadow.
    fn check_image(&self, bytes: &[u8]) {
        let img = Image::parse(bytes);
        assert!(img.is_ok(), "W-2: the image of a write parses");
        let Ok(img) = img else { return };
        let dev = img.device_record();
        assert!(
            dev.is_ok_and(|d| *d == self.device),
            "W-3: the device record last stored"
        );
        assert!(*img.settings() == self.settings, "W-3: the settings");
        assert_eq!(img.pair_count(), self.pairs.len(), "W-3: the pairs");
        for i in 0..img.pair_count() {
            let p = img.pair(i);
            assert!(p.is_ok(), "W-2: a pair of the image parses");
            let Ok(p) = p else { return };
            let s = self.pairs.values().find(|s| s.peer == p.wfss.peer_pub);
            assert!(s.is_some(), "W-3: a pair of the image is in the shadow");
            let Some(s) = s else { return };
            assert!(*p.wfas == s.wfas, "W-3: the WFAS v3 record last stored");
            assert!(p.wfss.name == s.name, "W-3: the local name");
            assert!(
                chain_of(&p.wfss, Side::Opens) == s.opens.bytes,
                "W-3: the last image of the chain that opens"
            );
            assert!(
                chain_of(&p.wfss, Side::Answers) == s.answers.bytes,
                "W-3: the last image of the chain that answers"
            );
            assert_eq!(levels_of(&p.wfss), s.image, "W-3: the permissions to write");
        }
    }

    /// W-7 and the accessors of the writer against the shadow.
    fn check_state(&self) {
        assert_eq!(self.w.busy(), self.flight.is_some(), "W-1: busy");
        assert_eq!(
            self.w.library_waiting(),
            self.held.is_some() || !self.ready,
            "W-5: the library waits"
        );
        assert_eq!(self.w.ready(), self.ready, "W-5: ready");
        assert!(*self.w.settings() == self.settings, "the settings to write");
        assert_eq!(
            self.w.unattended_in_force(),
            self.switch_force != 0,
            "W-7: the switch in force"
        );
        assert!(
            self.switch_force <= u8::from(self.settings.unattended),
            "W-7: the switch in force above the value to write"
        );
        let slots: Vec<u32> = self.w.pairs().collect();
        let shadow: Vec<u32> = self.pairs.keys().copied().collect();
        assert_eq!(slots, shadow, "the pairs of the archive");
        for (&slot, s) in &self.pairs {
            assert_eq!(self.w.peer(slot), Some(s.peer), "the peer key");
            assert_eq!(self.w.name(slot), Some(s.name), "the local name");
            let force = self.w.permission(slot);
            assert_eq!(force, Some(told(s.force)), "W-7: the permissions in force");
            assert_eq!(
                canon(s.force),
                s.force,
                "W-7: the levels in force canonical"
            );
            assert_eq!(
                canon(s.image),
                s.image,
                "W-7: the levels to write canonical"
            );
            assert!(
                force.is_some_and(|p| p.canonical()),
                "W-7: the permissions in force told canonical"
            );
            assert!(
                s.force.iter().zip(s.image.iter()).all(|(f, i)| f <= i),
                "W-7: in force above the value to write"
            );
            for side in [Side::Opens, Side::Answers] {
                let r = self.w.record(slot, side);
                assert!(
                    r.is_some_and(|r| *r.to_bytes() == s.chain(side).bytes),
                    "W-3: the last image of a chain"
                );
            }
        }
    }

    fn disk_chain(&self, peer: &[u8; 32], side: Side) -> Option<[u8; CHAIN_LEN]> {
        let disk = self.disk.as_ref()?;
        let img = Image::parse(disk).ok()?;
        (0..img.pair_count()).find_map(|i| {
            let p = img.pair(i).ok()?;
            (p.wfss.peer_pub == *peer).then(|| chain_of(&p.wfss, side))
        })
    }

    /// The outputs of the call just made, checked.
    #[allow(
        clippy::too_many_lines,
        reason = "one arm per action, each with its property"
    )]
    fn take(&mut self, call: Call) {
        let mut one = false;
        let mut refused_seen: Option<u32> = None;
        for a in self.w.take() {
            if !matches!(a, Action::Library { .. }) {
                assert!(
                    refused_seen.is_none(),
                    "W-5: PairRefused right before Library"
                );
            }
            match a {
                Action::Write { write, file, tmp } => {
                    assert!(call == Call::Poll, "a write starts only at a poll");
                    assert!(self.flight.is_none() && !one, "W-1: two writes at once");
                    assert!(
                        self.retry_at.is_none_or(|t| self.now >= t),
                        "W-6: a write before the end of the wait"
                    );
                    one = true;
                    let image = open(&self.k_arch, &file);
                    assert!(image.is_ok(), "W-2: the file opens with K_arch");
                    let Ok(image) = image else { return };
                    let salt: Option<[u8; 32]> = file.get(16..48).and_then(|s| s.try_into().ok());
                    assert!(
                        salt.is_some_and(|s| self.salts.insert(s)),
                        "W-2: a salt repeated"
                    );
                    assert!(self.tmps.insert(tmp), "W-2: a temporary name repeated");
                    let (prefix, digits) = tmp.split_at(TMP_PREFIX.len());
                    assert!(
                        prefix == TMP_PREFIX
                            && digits
                                .iter()
                                .all(|&d| d.is_ascii_digit() || (b'a'..=b'f').contains(&d)),
                        "W-2: the name of the temporary file"
                    );
                    self.check_image(image.expose());
                    let perms = self
                        .pairs
                        .iter()
                        .map(|(&slot, s)| (slot, (s.peer, s.image, s.perm_set)))
                        .collect();
                    for ask in self.asks.values_mut() {
                        if ask.by.is_none() {
                            ask.by = Some(write);
                        }
                    }
                    for r in self.raises.values_mut() {
                        if r.by.is_none() {
                            r.by = Some(write);
                        }
                    }
                    for by in self.switch_raises.values_mut() {
                        if by.is_none() {
                            *by = Some(write);
                        }
                    }
                    if let Some(h) = self.held.as_mut()
                        && h.by.is_none()
                    {
                        h.by = Some(write);
                    }
                    if !self.ready && self.init_by.is_none() {
                        self.init_by = Some(write);
                    }
                    self.pending = false;
                    self.retry_at = None;
                    self.reached.writes += 1;
                    self.flight = Some(Flight {
                        write,
                        started: self.now,
                        image: image.expose().to_vec(),
                        perms,
                        switch: (u8::from(self.settings.unattended), self.switch_set),
                    });
                }
                Action::ChainDone {
                    pair,
                    side,
                    write,
                    ok,
                    started,
                    ended,
                } => {
                    let ask = self.asks.remove(&write);
                    assert!(ask.is_some(), "W-4: an answer to no write, or twice");
                    let Some(ask) = ask else { return };
                    assert!(ask.pair == pair && ask.side == side, "W-4: the chain");
                    if let Call::Done {
                        write: w,
                        ok: wok,
                        started: st,
                    } = call
                    {
                        assert!(ask.by == Some(w), "W-4: not the first write after it");
                        assert!(started == st && ended == self.now, "W-4: the instants");
                        let here = self
                            .pairs
                            .get(&pair)
                            .is_some_and(|s| Some(s.peer) == ask.peer);
                        assert_eq!(ok, wok && here, "W-4: ok");
                        if ok {
                            self.reached.chain_ok += 1;
                        } else {
                            self.reached.chain_failed += 1;
                            if ask.advancing && here {
                                self.regive.push((pair, side));
                            }
                        }
                    } else {
                        assert!(
                            call == Call::Modify && ask.peer.is_none(),
                            "W-4: answered at once only for a pair not in the archive"
                        );
                        assert!(
                            !ok && started == self.now && ended == self.now,
                            "W-4: an answer at once"
                        );
                        self.reached.at_once += 1;
                    }
                }
                Action::PermissionDone { pair, ticket, ok } => {
                    let r = self.raises.remove(&ticket);
                    assert!(r.is_some(), "W-7: an answer to no raise, or twice");
                    let Some(r) = r else { return };
                    let (write, wok) = match call {
                        Call::Done { write, ok, .. } => (Some(write), ok),
                        _ => (None, false),
                    };
                    assert!(
                        write.is_some(),
                        "W-7: a raise answered outside the end of a write"
                    );
                    assert!(r.pair == pair && r.by == write, "W-7: the raise");
                    let in_force = self.pairs.get(&pair).is_some_and(|s| {
                        s.peer == r.peer && s.force.iter().zip(r.levels.iter()).all(|(f, v)| f >= v)
                    });
                    assert_eq!(ok, wok && in_force, "W-7: the answer of a raise");
                    if ok {
                        self.reached.raised += 1;
                    } else {
                        self.reached.raise_failed += 1;
                    }
                }
                Action::PairRefused { pair } => {
                    assert!(
                        self.held
                            .as_ref()
                            .is_some_and(|h| h.refused && h.pair == pair),
                        "W-5: a refusal of no new pair"
                    );
                    refused_seen = Some(pair);
                }
                Action::SettingsDone { ticket, ok } => {
                    let by = self.switch_raises.remove(&ticket);
                    assert!(
                        by.is_some(),
                        "W-7: an answer to no raise of the switch, or twice"
                    );
                    let (write, wok) = match call {
                        Call::Done { write, ok, .. } => (Some(write), ok),
                        _ => (None, false),
                    };
                    assert!(
                        write.is_some() && by == Some(write),
                        "W-7: a raise of the switch answered outside the end of its write"
                    );
                    assert_eq!(
                        ok,
                        wok && self.switch_force != 0,
                        "W-7: the answer of a raise of the switch"
                    );
                    if ok {
                        self.reached.switch_raised += 1;
                    }
                }
                Action::Library { events, pair } => {
                    let h = self.held.take();
                    assert!(h.is_some(), "W-5: Library without a held output");
                    let Some(h) = h else { return };
                    let write = match call {
                        Call::Done {
                            write, ok: true, ..
                        } => Some(write),
                        _ => None,
                    };
                    assert!(
                        write.is_some(),
                        "W-5: Library outside the end of a successful write"
                    );
                    assert!(h.by == write, "W-5: a write that started before the hold");
                    assert!(
                        events == h.events & !STORES && pair == h.pair,
                        "W-5: the output"
                    );
                    assert_eq!(refused_seen.take().is_some(), h.refused, "W-5: PairRefused");
                    self.reached.library += 1;
                    if h.refused {
                        self.to_remove.push(pair);
                    } else if h.events & EV_PAIR_ERASED != 0 {
                        self.live.remove(&pair);
                    } else if h.events & EV_STORE_PAIR != 0
                        && let Some(p) = self.pairs.get(&pair)
                    {
                        // The machines of a new pair start now.
                        self.live.entry(pair).or_insert(p.peer);
                    }
                }
                Action::Ready => {
                    assert!(!self.ready, "W-5: Ready twice");
                    let write = match call {
                        Call::Done {
                            write, ok: true, ..
                        } => Some(write),
                        _ => None,
                    };
                    assert!(
                        write.is_some(),
                        "W-5: Ready outside the end of a successful write"
                    );
                    assert!(self.init_by == write, "W-5: Ready");
                    self.ready = true;
                }
                Action::Failed => {
                    assert!(
                        matches!(call, Call::Done { ok: false, .. }),
                        "W-6: Failed without a failure"
                    );
                }
                Action::Wake(at) => {
                    assert!(
                        matches!(call, Call::Done { ok: false, .. }),
                        "W-6: Wake without a failure"
                    );
                    assert_eq!(Some(at), self.retry_at, "W-6: the end of the wait");
                }
            }
        }
        assert!(refused_seen.is_none(), "W-5: PairRefused without Library");
        self.check_state();
    }

    // ------------------------------------------------------------------
    // The calls.

    fn poll(&mut self) {
        let expect =
            self.flight.is_none() && self.pending && self.retry_at.is_none_or(|t| self.now >= t);
        let r = self.w.poll(self.now, &mut self.wrng, &self.k_arch);
        assert!(r.is_ok(), "poll");
        let before = self.reached.writes;
        self.take(Call::Poll);
        assert_eq!(
            self.reached.writes != before,
            expect,
            "W-8: a poll that may start a write"
        );
    }

    /// A successful write: each field carried rises in force if it is
    /// still asked (W-7), field by field, then the levels are canonical;
    /// the same for the switch.
    fn raises_ended(&mut self, f: &Flight) {
        for (slot, (peer, carried, _)) in &f.perms {
            if let Some(s) = self.pairs.get_mut(slot).filter(|s| s.peer == *peer) {
                for ((force, &image), &c) in s.force.iter_mut().zip(s.image.iter()).zip(carried) {
                    if c > *force && image >= c {
                        *force = c;
                    }
                }
                s.force = canon(s.force);
            }
        }
        let (c, _) = f.switch;
        if c > self.switch_force && u8::from(self.settings.unattended) >= c {
            self.switch_force = c;
        }
    }

    /// The end of the write in progress.
    fn done(&mut self, ok: bool) {
        let Some(f) = self.flight.take() else {
            return;
        };
        let carried_lib = self.held.as_ref().is_some_and(|h| h.by == Some(f.write));
        // The shadow first: what the end of the write changes.
        if ok {
            self.raises_ended(&f);
            self.disk = Some(f.image.clone());
            self.failures = 0;
        } else {
            // Section 6.6: an advancing image that failed and was not given
            // again goes back to the disk.
            let mut back = Vec::new();
            for a in self.asks.values() {
                if a.by == Some(f.write)
                    && a.advancing
                    && let Some(peer) = a.peer
                    && let Some(s) = self.pairs.get(&a.pair).filter(|s| s.peer == peer)
                    && s.chain(a.side).given == a.given
                    && let Some(d) = self.disk_chain(&peer, a.side)
                {
                    back.push((a.pair, a.side, d));
                }
            }
            for (pair, side, d) in back {
                if let Some(s) = self.pairs.get_mut(&pair) {
                    s.chain_mut(side).bytes = d;
                    self.reached.reverted += 1;
                }
            }
            for (slot, (peer, _, set)) in &f.perms {
                if let Some(s) = self.pairs.get_mut(slot).filter(|s| s.peer == *peer)
                    && s.perm_set == *set
                {
                    s.image = s.force;
                }
                if let Some(s) = self.pairs.get_mut(slot).filter(|s| s.peer == *peer) {
                    s.force = canon(s.force);
                }
            }
            if self.switch_set == f.switch.1 {
                self.settings.unattended = self.switch_force != 0;
            }
            self.failures += 1;
            self.retry_at = Some(self.now + wait(self.failures));
            self.pending = true;
            self.reached.failed += 1;
            if let Some(h) = self.held.as_mut()
                && h.by == Some(f.write)
            {
                h.by = None;
            }
            if self.init_by == Some(f.write) {
                self.init_by = None;
            }
        }
        // The stores the library asks again after a failure.
        let mut again = if !ok && carried_lib {
            self.reached.again += 1;
            self.again()
        } else {
            None
        };
        let mut called = false;
        let r = self.w.done_with(f.write, ok, self.now, &mut |_, lok| {
            called = true;
            Ok(if lok { None } else { again.take() })
        });
        assert!(r.is_ok(), "done");
        assert_eq!(called, carried_lib, "wfas3_store_done");
        self.take(Call::Done {
            write: f.write,
            ok,
            started: f.started,
        });
        // The machines that lost an advancing write may give their state
        // again.
        for (pair, side) in core::mem::take(&mut self.regive) {
            if self.ch.byte() & 1 == 0 {
                let rec = if self.ch.byte() & 1 == 0 {
                    let peer = self.pairs.get(&pair).map(|s| s.peer);
                    peer.and_then(|p| self.disk_chain(&p, side))
                        .and_then(|b| ChainRecord::parse(&b).ok())
                } else {
                    None
                };
                let rec = match rec {
                    Some(r) => r,
                    None => self.chain(),
                };
                self.dirty(pair, side, &rec);
            }
        }
    }

    /// The stores of the held output, as the library asks them again: only
    /// its store bits (wfas.c, `wfas3_store_done`).
    fn again(&mut self) -> Option<Stores> {
        let h = self.held.as_ref()?;
        let (events, pair) = (h.events, h.pair);
        let mut st = Stores {
            erased: None,
            device: None,
            pair: None,
        };
        if events & EV_STORE_DEVICE != 0 {
            st.device = Some(Secret::new(self.lib_device));
        }
        if events & EV_STORE_PAIR != 0 {
            let p = self.lib_pairs.get(&pair)?;
            let (peer, wfas, suspect) = (p.peer, p.wfas, p.suspect);
            let new = if self.pairs.contains_key(&pair) || suspect {
                None
            } else {
                Some(self.new_record(peer, None))
            };
            st.pair = Some(PairStore {
                pair,
                peer,
                wfas: Secret::new(wfas),
                new,
            });
        }
        Some(st)
    }

    /// A chain at pairing: cur = a psk0, every other field zero.
    fn fresh_chain(&mut self) -> ChainRecord {
        ChainRecord {
            cur: self.key(),
            cand: [0; 32],
            history: [[0; 16]; HISTORY],
            confirmation: [0; 16],
            anchor: [0; 16],
            errors: 0,
            blocked: false,
            hello_counter: 0,
        }
    }

    /// The WFSS record of a new pair, as `crate::archive::new_pair` makes it.
    fn new_record(&mut self, peer: [u8; 32], declared: Option<[u8; 32]>) -> PairRecord {
        let (name, p) = match declared {
            Some(raw) => (clean_name(&raw), Permissions::PAIRED),
            None => ([0u8; 32], Permissions::NONE),
        };
        let opens = self.fresh_chain();
        let answers = self.fresh_chain();
        PairRecord {
            peer_pub: peer,
            name,
            opens,
            answers,
            screen: p.screen,
            control: p.control,
            limit: p.limit,
            while_used: p.while_used,
        }
    }

    /// What the library changes for an output that asks for stores: its
    /// events, its pair, the pair erased, and for a pair store the name the
    /// peer declared (if any).
    fn output(&mut self) -> Option<LibOut> {
        let kind = if self.to_remove.is_empty() {
            self.ch.below(5)
        } else {
            4
        };
        let mut out = LibOut {
            events: 0,
            pair: wfas3_sys::consts::NONE,
            erased: None,
            store_pair: false,
            declared: None,
        };
        match kind {
            0 => {
                out.events = EV_STORE_DEVICE | (EV_ENTRY_KEYS * u32::from(self.ch.byte() & 1));
                let mut d = [0u8; DEVICE_RECORD_LEN];
                self.fill(&mut d);
                self.lib_device = d;
            }
            1 => {
                let slots: Vec<u32> = self.lib_pairs.keys().copied().collect();
                let p = self.ch.pick(&slots)?;
                out.pair = p;
                let suspect = self.ch.byte() & 1 != 0;
                out.events = EV_STORE_PAIR | (EV_SUSPECT * u32::from(suspect));
                let mut wfas = [0u8; WFAS_PAIR_LEN];
                self.fill(&mut wfas);
                if let Some(lp) = self.lib_pairs.get_mut(&p) {
                    lp.wfas = wfas;
                    lp.suspect |= suspect;
                }
                out.store_pair = true;
            }
            2 | 3 => {
                let p = (0..LIB_SLOTS).find(|s| !self.lib_pairs.contains_key(s))?;
                out.pair = p;
                let peers: Vec<[u8; 32]> = self.lib_pairs.values().map(|x| x.peer).collect();
                let peer = if self.ch.byte().is_multiple_of(8) {
                    // A peer that pairs again with the same key.
                    match self.ch.pick(&peers) {
                        Some(k) => k,
                        None => self.key(),
                    }
                } else {
                    self.key()
                };
                let mut wfas = [0u8; WFAS_PAIR_LEN];
                self.fill(&mut wfas);
                self.lib_pairs.insert(
                    p,
                    LibPair {
                        peer,
                        wfas,
                        suspect: false,
                    },
                );
                let declared = if kind == 2 {
                    let mut raw = [0u8; 32];
                    self.fill(&mut raw);
                    out.events = EV_STORE_PAIR | EV_PAIRED | EV_ENTRY_KEYS;
                    Some(raw)
                } else {
                    out.events = EV_STORE_PAIR;
                    None
                };
                out.store_pair = true;
                out.declared = declared;
            }
            _ => {
                let slots: Vec<u32> = self.lib_pairs.keys().copied().collect();
                let p = match self.to_remove.pop() {
                    Some(p) => p,
                    None => self.ch.pick(&slots)?,
                };
                self.lib_pairs.remove(&p)?;
                out.pair = p;
                out.events = EV_STORE_DEVICE | EV_PAIR_ERASED | EV_ENTRY_KEYS;
                let mut d = [0u8; DEVICE_RECORD_LEN];
                self.fill(&mut d);
                self.lib_device = d;
                out.erased = Some(p);
                self.reached.removed += 1;
            }
        }
        Some(out)
    }

    /// A new pair in the shadow.
    fn shadow_add(&mut self, pair: u32, wfas: &[u8; WFAS_PAIR_LEN], r: &PairRecord) {
        let g = self.give();
        let perms = levels_of(r);
        self.pairs.insert(
            pair,
            ShadowPair {
                peer: r.peer_pub,
                wfas: *wfas,
                name: r.name,
                opens: ShadowChain {
                    bytes: chain_of(r, Side::Opens),
                    given: g,
                },
                answers: ShadowChain {
                    bytes: chain_of(r, Side::Answers),
                    given: g,
                },
                image: perms,
                force: perms,
                perm_set: g,
            },
        );
    }

    /// An output of the library that asks for stores, held.
    fn library(&mut self) {
        if !self.imported || self.held.is_some() {
            return;
        }
        let Some(out) = self.output() else {
            return;
        };
        let (events, pair) = (out.events, out.pair);
        // What `Writer::read_stores` would read, in the same turn.
        let mut st = Stores {
            erased: out.erased,
            device: (events & EV_STORE_DEVICE != 0).then(|| Secret::new(self.lib_device)),
            pair: None,
        };
        let mut refused = false;
        if out.store_pair
            && let Some(lp) = self.lib_pairs.get(&pair)
        {
            let (peer, wfas, suspect) = (lp.peer, lp.wfas, lp.suspect);
            let new = if self.pairs.contains_key(&pair) || suspect {
                None
            } else {
                Some(self.new_record(peer, out.declared))
            };
            // The shadow: a pair the archive lacks is refused when it is
            // suspect or has the peer key of another (section 6.4).
            if let Some(s) = self.pairs.get_mut(&pair) {
                s.wfas = wfas;
            } else if let Some(r) = new.as_ref()
                && !self.pairs.values().any(|s| s.peer == peer)
                && self.pairs.len() < MAX_PAIRS
            {
                self.shadow_add(pair, &wfas, r);
            } else {
                refused = true;
                self.reached.refused += 1;
            }
            st.pair = Some(PairStore {
                pair,
                peer,
                wfas: Secret::new(wfas),
                new,
            });
        }
        if let Some(p) = out.erased {
            self.pairs.remove(&p);
        }
        if events & EV_STORE_DEVICE != 0 {
            self.device = self.lib_device;
        }
        let r = self.w.apply_stores(st);
        assert!(r.is_ok(), "the stores of an output");
        let Ok(r) = r else { return };
        assert_eq!(r.is_some(), refused, "section 6.4: a refused pair");
        let h = self.w.hold(events, pair, r);
        assert!(h.is_ok(), "the hold of an output");
        self.held = Some(Held {
            events,
            pair,
            refused,
            by: None,
        });
        self.pending = true;
        self.take(Call::Modify);
    }

    /// A slot with a machine, or none.
    fn machine(&mut self) -> Option<u32> {
        let slots: Vec<u32> = self.live.keys().copied().collect();
        self.ch.pick(&slots)
    }

    fn write_chain(&mut self) {
        let Some(pair) = self.machine() else {
            return;
        };
        let side = if self.ch.byte() & 1 == 0 {
            Side::Opens
        } else {
            Side::Answers
        };
        let advancing = self.ch.byte() & 1 == 0;
        let rec = self.chain();
        self.next_id += 1;
        let id = self.next_id;
        let r = self
            .w
            .write_chain(pair, side, id, &rec, advancing, self.now);
        assert!(r.is_ok(), "write_chain");
        let peer = self.pairs.get(&pair).map(|s| s.peer);
        assert!(
            peer.is_none_or(|p| self.live.get(&pair) == Some(&p)),
            "a machine of another pair"
        );
        let g = self.give();
        if let Some(s) = self.pairs.get_mut(&pair) {
            let c = s.chain_mut(side);
            c.bytes = *rec.to_bytes();
            c.given = g;
            self.pending = true;
        }
        self.asks.insert(
            id,
            Asked {
                pair,
                peer,
                side,
                advancing,
                given: g,
                by: None,
            },
        );
        self.take(Call::Modify);
        if peer.is_none() {
            assert!(!self.asks.contains_key(&id), "W-4: not answered at once");
        }
    }

    fn dirty(&mut self, pair: u32, side: Side, rec: &ChainRecord) {
        let r = self.w.dirty_chain(pair, side, rec);
        assert!(r.is_ok(), "dirty_chain");
        let g = self.give();
        if let Some(s) = self.pairs.get_mut(&pair) {
            let c = s.chain_mut(side);
            c.bytes = *rec.to_bytes();
            c.given = g;
            self.pending = true;
        }
        self.take(Call::Modify);
    }

    fn dirty_chain(&mut self) {
        let Some(pair) = self.machine() else {
            return;
        };
        let side = if self.ch.byte() & 1 == 0 {
            Side::Opens
        } else {
            Side::Answers
        };
        let rec = self.chain();
        self.dirty(pair, side, &rec);
    }

    fn set_settings(&mut self) {
        let s = self.settings_new();
        let r = self.w.set_settings(&s);
        assert!(r.is_ok(), "set_settings");
        let want = u8::from(s.unattended);
        let raised = want > self.switch_force;
        if !raised {
            self.switch_force = want;
        }
        self.switch_set = self.give();
        let ticket = r.ok().flatten();
        assert_eq!(
            ticket.is_some(),
            raised,
            "W-7: a ticket for a raise of the switch only"
        );
        if let Some(t) = ticket {
            let fresh = self.switch_raises.insert(t, None).is_none();
            assert!(fresh, "W-7: a ticket given twice");
        }
        self.settings = s;
        self.pending = true;
        self.take(Call::Modify);
    }

    fn any_slot(&mut self) -> u32 {
        let slots: Vec<u32> = self.pairs.keys().copied().collect();
        match self.ch.pick(&slots) {
            Some(s) if !self.ch.byte().is_multiple_of(16) => s,
            _ => u32::from(self.ch.byte() % 70),
        }
    }

    fn set_name(&mut self) {
        let pair = self.any_slot();
        let raw = self.name();
        let r = self.w.set_name(pair, &raw);
        if let Some(s) = self.pairs.get_mut(&pair) {
            assert!(r.is_ok(), "set_name");
            s.name = clean_name(&raw);
            self.pending = true;
        } else {
            assert!(r.is_err(), "a name for no pair");
        }
        self.take(Call::Modify);
    }

    fn set_permission(&mut self) {
        let pair = self.any_slot();
        let v = self.ch.byte();
        let l = canonical_levels(v, self.ch.byte());
        if v == 0xFF {
            // A state no record may hold: refused, nothing changes.
            let bad = Permissions {
                while_used: true,
                ..Permissions::PAIRED
            };
            assert!(
                self.w.set_permission(pair, &bad).is_err(),
                "a state not canonical"
            );
            self.take(Call::Modify);
            return;
        }
        let r = self.w.set_permission(pair, &told(l));
        let g = self.give();
        if let Some(s) = self.pairs.get_mut(&pair) {
            assert!(r.is_ok(), "set_permission");
            let raised = l.iter().zip(s.force.iter()).any(|(v, f)| v > f);
            s.image = l;
            for (f, v) in s.force.iter_mut().zip(l.iter()) {
                *f = (*f).min(*v);
            }
            s.force = canon(s.force);
            s.perm_set = g;
            self.pending = true;
            let peer = s.peer;
            let ticket = r.ok().flatten();
            assert_eq!(ticket.is_some(), raised, "W-7: a ticket for a raise only");
            if let Some(t) = ticket {
                let fresh = self
                    .raises
                    .insert(
                        t,
                        Raised {
                            pair,
                            peer,
                            levels: l,
                            by: None,
                        },
                    )
                    .is_none();
                assert!(fresh, "W-7: a ticket given twice");
            }
        } else {
            assert!(r.is_err(), "a permission for no pair");
        }
        self.take(Call::Modify);
    }

    /// Before the record of `wfas3_device_init` is on the disk, nothing
    /// changes the writer.
    fn too_early(&mut self) {
        let rec = self.chain();
        let s = Settings::default();
        let name = [0u8; 32];
        assert!(
            self.w
                .write_chain(0, Side::Opens, 0, &rec, true, self.now)
                .is_err()
        );
        assert!(self.w.dirty_chain(0, Side::Opens, &rec).is_err());
        assert!(self.w.set_settings(&s).is_err());
        assert!(self.w.set_name(0, &name).is_err());
        assert!(self.w.set_permission(0, &Permissions::PAIRED).is_err());
        self.take(Call::Modify);
    }

    fn step(&mut self) {
        if self.ready && !self.imported {
            // The application calls `Writer::import` at `Action::Ready`.
            self.w.assume_imported();
            self.imported = true;
            self.live = self.pairs.iter().map(|(&k, s)| (k, s.peer)).collect();
        }
        match self.ch.below(16) {
            0 | 1 => self.now += u64::from(self.ch.byte()),
            2 => self.now += u64::from(self.ch.byte()) * 500,
            3 => {
                if let Some(t) = self.retry_at {
                    self.now = self.now.max(t);
                }
            }
            4..=6 => self.poll(),
            7 | 8 => {
                let ok = !self.ch.byte().is_multiple_of(4);
                self.done(ok);
            }
            9 => self.library(),
            10 | 11 => {
                if self.imported {
                    self.write_chain();
                } else {
                    self.too_early();
                }
            }
            12 => {
                if self.imported {
                    self.dirty_chain();
                }
            }
            13 => {
                if self.imported {
                    self.set_permission();
                }
            }
            14 => {
                if self.imported {
                    self.set_name();
                }
            }
            _ => {
                if self.imported {
                    self.set_settings();
                }
            }
        }
    }

    /// The end of a run: every write ends well, until nothing waits.
    fn settle(&mut self) {
        for _ in 0..16 {
            if self.flight.is_some() {
                self.done(true);
            } else if self.pending {
                if let Some(t) = self.retry_at {
                    self.now = self.now.max(t);
                }
                self.poll();
            } else {
                break;
            }
            if self.ready && !self.imported {
                self.w.assume_imported();
                self.imported = true;
            }
        }
        assert!(self.flight.is_none() && !self.pending, "everything written");
        assert!(self.asks.is_empty(), "W-4: a chain write never answered");
        assert!(self.raises.is_empty(), "W-7: a raise never answered");
        assert!(self.held.is_none(), "W-5: a held output never released");
        assert!(self.ready, "W-5: never ready");
    }
}

/// Run the stream and return what it reached.
///
/// # Panics
///
/// When a property fails: that is the finding of the fuzzer.
#[must_use]
pub fn run(data: &[u8]) -> WriterReached {
    let r = Run::new(data);
    assert!(r.is_some(), "the writer starts");
    let Some(mut r) = r else {
        return WriterReached::default();
    };
    let mut steps = 0;
    while r.ch.left() && steps < STEPS {
        r.step();
        steps += 1;
    }
    r.settle();
    r.reached
}

/// The fuzz target.
///
/// # Panics
///
/// When a property fails: that is the finding of the fuzzer.
pub fn writer(data: &[u8]) {
    let _ = run(data);
}

#[cfg(test)]
#[allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    reason = "test code"
)]
mod tests {
    extern crate std;

    use alloc::vec;
    use alloc::vec::Vec;

    use wfas3_sys::consts::{EV_ENTRY_KEYS, EV_PAIRED, EV_STORE_DEVICE, EV_STORE_PAIR};
    use wfas3_sys::tp;
    use wfss_wire::chain::{CHAIN_LEN, ChainRecord};
    use wfss_wire::store::{
        Control, DEVICE_RECORD_LEN, Image, Limit, PairRecord, Permissions, Screen, Settings,
        WFAS_PAIR_LEN, image_len, write_image,
    };

    /// Screen and control, with the limit at 30 minutes.
    fn perm(screen: Screen, control: Control) -> Permissions {
        Permissions {
            screen,
            control,
            limit: Limit::Minutes30,
            while_used: false,
        }
    }

    use super::{WriterReached, chain_of, run};
    use crate::archive::{TMP_NAME_LEN, open};
    use crate::fuzz::Det;
    use crate::secret::Secret;
    use crate::writer::{Action, PairStore, Side, Stores, Writer};

    /// Stream `i`: SHA-256 blocks, 1,200 bytes.
    pub(super) fn stream(i: u32) -> Vec<u8> {
        let mut out = Vec::new();
        let mut j = 0u32;
        let mut d = [0u8; 32];
        while out.len() < 1200 {
            let mut m = [0u8; 14];
            m[..6].copy_from_slice(b"writer");
            m[6..10].copy_from_slice(&i.to_be_bytes());
            m[10..].copy_from_slice(&j.to_be_bytes());
            tp::sha256(&m, &mut d).unwrap();
            out.extend_from_slice(&d);
            j += 1;
        }
        out
    }

    /// A chain whose cur is `n` repeated.
    fn chain(n: u8) -> ChainRecord {
        ChainRecord::new(&[n; 32]).unwrap()
    }

    fn peer(i: u8) -> [u8; 32] {
        [i + 1; 32]
    }

    /// A writer that read an archive of `n` pairs (slot i, peer i + 1,
    /// chains i + 1 and i + 101, "ask every time"), wrote the record of
    /// `wfas3_device_init` and imported them.
    struct Bed {
        w: Writer,
        rng: Det,
        k: [u8; 32],
        now: u64,
    }

    /// One `Action::Write`, opened.
    struct Wrote {
        write: u64,
        image: Vec<u8>,
        tmp: [u8; TMP_NAME_LEN],
        salt: [u8; 32],
    }

    fn bed(n: u8) -> Bed {
        let mut rows = Vec::new();
        for i in 0..n {
            rows.push((
                [i; WFAS_PAIR_LEN],
                PairRecord {
                    peer_pub: peer(i),
                    name: [0; 32],
                    opens: chain(i + 1),
                    answers: chain(i + 101),
                    screen: Screen::Ask,
                    control: Control::Ask,
                    limit: Limit::Minutes30,
                    while_used: false,
                },
            ));
        }
        let refs: Vec<(&[u8; WFAS_PAIR_LEN], &PairRecord)> =
            rows.iter().map(|(w, r)| (w, r)).collect();
        let mut image = vec![0u8; image_len(refs.len()).unwrap()];
        write_image(
            &mut image,
            &[9; DEVICE_RECORD_LEN],
            &Settings::default(),
            &refs,
        )
        .unwrap();
        let w = Writer::start(Some(&image), &[7; DEVICE_RECORD_LEN]).unwrap();
        let mut b = Bed {
            w,
            rng: Det::new(b"bed").unwrap(),
            k: [0x42; 32],
            now: 10_000,
        };
        assert!(!b.w.ready() && b.w.library_waiting());
        let first = b.write();
        // Section 5.1: the record of wfas3_device_init is the first store.
        assert_eq!(
            Image::parse(&first.image).unwrap().device_record().unwrap(),
            &[7; DEVICE_RECORD_LEN]
        );
        let a = b.done(first.write, true);
        assert!(matches!(a.as_slice(), [Action::Ready]));
        b.w.assume_imported();
        b
    }

    impl Bed {
        fn poll(&mut self) -> Vec<Action> {
            self.w.poll(self.now, &mut self.rng, &self.k).unwrap();
            self.w.take()
        }

        /// A poll that starts one write.
        fn write(&mut self) -> Wrote {
            let mut a = self.poll();
            assert_eq!(a.len(), 1);
            let Some(Action::Write { write, file, tmp }) = a.pop() else {
                panic!("no write");
            };
            let image = open(&self.k, &file).unwrap().expose().to_vec();
            Wrote {
                write,
                image,
                tmp,
                salt: file[16..48].try_into().unwrap(),
            }
        }

        fn done(&mut self, write: u64, ok: bool) -> Vec<Action> {
            self.w
                .done_with(write, ok, self.now, &mut |_, _| Ok(None))
                .unwrap();
            self.w.take()
        }

        fn ask(&mut self, pair: u32, side: Side, id: u64, rec: &ChainRecord, adv: bool) {
            self.w
                .write_chain(pair, side, id, rec, adv, self.now)
                .unwrap();
        }
    }

    /// The chain writes answered: (number, ok).
    fn answers(a: &[Action]) -> Vec<(u64, bool)> {
        a.iter()
            .filter_map(|x| match x {
                Action::ChainDone { write, ok, .. } => Some((*write, *ok)),
                _ => None,
            })
            .collect()
    }

    /// The chain of `peer` on `side` in an image.
    fn in_image(image: &[u8], key: &[u8; 32], side: Side) -> Option<[u8; CHAIN_LEN]> {
        let img = Image::parse(image).unwrap();
        (0..img.pair_count()).find_map(|i| {
            let p = img.pair(i).unwrap();
            (p.wfss.peer_pub == *key).then(|| chain_of(&p.wfss, side))
        })
    }

    fn bytes(c: &ChainRecord) -> [u8; CHAIN_LEN] {
        *c.to_bytes()
    }

    /// A pair store held by the library: a new pair (with `peer` and a
    /// declared name) or a store of an existing one.
    fn hold_pair(w: &mut Writer, pair: u32, key: [u8; 32], new: bool) -> Option<u32> {
        let rec = new.then(|| PairRecord {
            peer_pub: key,
            name: *b"phone\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            opens: chain(200),
            answers: chain(201),
            screen: Screen::Ask,
            control: Control::Ask,
            limit: Limit::Minutes30,
            while_used: false,
        });
        let st = Stores {
            erased: None,
            device: Some(Secret::new([5; DEVICE_RECORD_LEN])),
            pair: Some(PairStore {
                pair,
                peer: key,
                wfas: Secret::new([0xAB; WFAS_PAIR_LEN]),
                new: rec,
            }),
        };
        let refused = w.apply_stores(st).unwrap();
        let events =
            EV_STORE_PAIR | EV_STORE_DEVICE | if new { EV_PAIRED | EV_ENTRY_KEYS } else { 0 };
        w.hold(events, pair, refused).unwrap();
        refused
    }

    // ------------------------------------------------------------------
    /// Two writes in parallel would let the second take its image before
    /// session S and rename last, after the Resp of S has left: one write
    /// at a time, each with the last image; the write of S is answered only
    /// by a write that started after it and holds it.
    #[test]
    fn one_write_at_a_time() {
        let mut b = bed(2);
        // modadv, start
        b.ask(0, Side::Answers, 1, &chain(50), true);
        let w1 = b.write();
        // hs, step6: S asks for its chain while w1 runs; start: nothing.
        b.ask(1, Side::Answers, 2, &chain(60), true);
        assert!(b.poll().is_empty(), "a second write while one runs");
        assert!(b.w.busy() && b.w.pending());
        // done: only the first write is answered; the Resp of S waits.
        let a = b.done(w1.write, true);
        assert_eq!(answers(&a), vec![(1, true)]);
        assert_eq!(
            in_image(&w1.image, &peer(1), Side::Answers),
            Some(bytes(&chain(102)))
        );
        // The next write holds S, and only then S is answered.
        let w2 = b.write();
        assert_eq!(
            in_image(&w2.image, &peer(1), Side::Answers),
            Some(bytes(&chain(60)))
        );
        assert_eq!(
            in_image(&w2.image, &peer(0), Side::Answers),
            Some(bytes(&chain(50)))
        );
        let a = b.done(w2.write, true);
        assert_eq!(answers(&a), vec![(2, true)]);
        assert!(!b.w.pending() && !b.w.busy());
    }

    /// The fsync of the write of S fails and must not be retried on that
    /// file: a failed write answers no, the chain goes back to the disk, and
    /// the next write is a new file with a new name and salt, after the
    /// wait.
    #[test]
    fn a_failed_write_is_never_retried_on_its_file() {
        let mut b = bed(1);
        b.ask(0, Side::Answers, 1, &chain(50), true);
        let w1 = b.write();
        let a = b.done(w1.write, false);
        assert_eq!(answers(&a), vec![(1, false)]);
        assert!(matches!(a[1], Action::Failed));
        assert!(matches!(a[2], Action::Wake(t) if t == b.now + 1_000));
        // Section 6.6: the chain is the one on the disk again.
        assert_eq!(
            bytes(&b.w.record(0, Side::Answers).unwrap()),
            bytes(&chain(101))
        );
        assert!(b.poll().is_empty(), "a write before the wait");
        b.now += 999;
        assert!(b.poll().is_empty(), "a write before the wait");
        b.now += 1;
        let w2 = b.write();
        assert_ne!(w2.tmp, w1.tmp);
        assert_ne!(w2.salt, w1.salt);
        assert_eq!(
            in_image(&w2.image, &peer(0), Side::Answers),
            Some(bytes(&chain(101)))
        );
        assert!(answers(&b.done(w2.write, true)).is_empty());
    }

    /// A failed write must not take the restricting changes out of RAM: a
    /// blocked chain and a lowered permission hold after a failed write and
    /// go in the next one.
    #[test]
    fn a_restricting_change_stays_after_a_failed_write() {
        let mut b = bed(1);
        let mut blocked = chain(101);
        blocked.blocked = true;
        blocked.hello_counter = 77;
        b.w.dirty_chain(0, Side::Answers, &blocked).unwrap();
        assert_eq!(
            b.w.set_permission(0, &perm(Screen::Never, Control::Never))
                .unwrap(),
            None
        );
        assert_eq!(b.w.permission(0), Some(perm(Screen::Never, Control::Never)));
        let w1 = b.write();
        let _ = b.done(w1.write, false);
        assert_eq!(
            bytes(&b.w.record(0, Side::Answers).unwrap()),
            bytes(&blocked)
        );
        assert_eq!(b.w.permission(0), Some(perm(Screen::Never, Control::Never)));
        b.now += 1_000;
        let w2 = b.write();
        assert_eq!(
            in_image(&w2.image, &peer(0), Side::Answers),
            Some(bytes(&blocked))
        );
        let img = Image::parse(&w2.image).unwrap();
        let p = img.pair(0).unwrap();
        assert_eq!(
            (p.wfss.screen, p.wfss.control),
            (Screen::Never, Control::Never)
        );
    }

    /// One write per change, in a queue, would make the fourth Resp wait
    /// four writes: four handshakes that come back together are in one
    /// write, and all four are answered by it.
    #[test]
    fn one_write_for_all_waiting() {
        let mut b = bed(4);
        for i in 0..4u8 {
            b.ask(
                u32::from(i),
                Side::Answers,
                u64::from(i) + 1,
                &chain(50 + i),
                true,
            );
        }
        let w1 = b.write();
        for i in 0..4u8 {
            assert_eq!(
                in_image(&w1.image, &peer(i), Side::Answers),
                Some(bytes(&chain(50 + i)))
            );
        }
        let a = b.done(w1.write, true);
        assert_eq!(
            answers(&a),
            vec![(1, true), (2, true), (3, true), (4, true)]
        );
    }

    /// A paired device can make WFAS v3 ask for a store in every packet:
    /// the write of a chain does not wait for the library; under a flood of
    /// stores it is answered by the first write after it.
    #[test]
    fn a_flood_of_stores_never_delays_a_chain_write() {
        let mut b = bed(1);
        assert_eq!(hold_pair(&mut b.w, 0, peer(0), false), None);
        assert!(b.w.library_waiting());
        // Step 6 of S (es and ss are calls that change nothing) and its
        // write, while the library waits.
        b.ask(0, Side::Answers, 1, &chain(50), true);
        let w1 = b.write();
        let a = b.done(w1.write, true);
        assert_eq!(answers(&a), vec![(1, true)]);
        assert!(matches!(
            a.last(),
            Some(Action::Library { events: 0, pair: 0 })
        ));
        for _ in 0..3 {
            hold_pair(&mut b.w, 0, peer(0), false);
            let w = b.write();
            let a = b.done(w.write, true);
            assert!(matches!(a.as_slice(), [Action::Library { .. }]));
        }
    }

    /// A store is asked and its write fails; the `ENTRY_KEY_ACK` of the
    /// library must not leave: after the failure the same stores are asked
    /// again and stay in the writer, the library still waits, and the
    /// events of the output come only after a write with them succeeds.
    #[test]
    fn stores_asked_again_after_a_failure() {
        let mut b = bed(1);
        hold_pair(&mut b.w, 0, peer(0), false);
        let w1 = b.write();
        let mut called = 0;
        b.w.done_with(w1.write, false, b.now, &mut |_, ok| {
            called += 1;
            assert!(!ok);
            // wfas3_store_done(0): the same stores, asked again.
            Ok(Some(Stores {
                erased: None,
                device: Some(Secret::new([5; DEVICE_RECORD_LEN])),
                pair: Some(PairStore {
                    pair: 0,
                    peer: peer(0),
                    wfas: Secret::new([0xAB; WFAS_PAIR_LEN]),
                    new: None,
                }),
            }))
        })
        .unwrap();
        assert_eq!(called, 1);
        let a = b.w.take();
        assert!(!a.iter().any(|x| matches!(x, Action::Library { .. })));
        assert!(b.w.library_waiting());
        b.now += 1_000;
        let w2 = b.write();
        let img = Image::parse(&w2.image).unwrap();
        assert_eq!(img.device_record().unwrap(), &[5; DEVICE_RECORD_LEN]);
        assert_eq!(img.pair(0).unwrap().wfas, &[0xAB; WFAS_PAIR_LEN]);
        let a = b.done(w2.write, true);
        assert!(matches!(
            a.as_slice(),
            [Action::Library { events: 0, pair: 0 }]
        ));
        assert!(!b.w.library_waiting());
    }

    // ------------------------------------------------------------------
    // The rules of the writer that the traces do not cover.

    /// Section 6.4: a new pair whose peer key is that of a pair of the
    /// archive is not written; the writer says so just before the events of
    /// its output, and the next write is a valid image.
    #[test]
    fn a_new_pair_with_the_key_of_another_is_refused() {
        let mut b = bed(2);
        assert_eq!(hold_pair(&mut b.w, 5, peer(1), true), Some(5));
        assert_eq!(b.w.peer(5), None);
        let w1 = b.write();
        assert_eq!(Image::parse(&w1.image).unwrap().pair_count(), 2);
        let a = b.done(w1.write, true);
        assert!(matches!(
            a.as_slice(),
            [
                Action::PairRefused { pair: 5 },
                Action::Library { pair: 5, .. }
            ]
        ));
        // A new pair with a new key is taken.
        assert_eq!(hold_pair(&mut b.w, 6, peer(9), true), None);
        let w2 = b.write();
        assert_eq!(Image::parse(&w2.image).unwrap().pair_count(), 3);
        let a = b.done(w2.write, true);
        assert!(matches!(a.as_slice(), [Action::Library { pair: 6, .. }]));
        assert_eq!(b.w.permission(6), Some(perm(Screen::Ask, Control::Ask)));
    }

    /// A raise is in force only after its write; if that write fails it
    /// goes back, but a raise set again while it ran waits for its own
    /// write and is not dropped by the failure of the first.
    #[test]
    fn a_raise_set_again_during_a_failed_write_waits_for_its_own() {
        let mut b = bed(1);
        let t1 =
            b.w.set_permission(0, &perm(Screen::Always, Control::Ask))
                .unwrap()
                .unwrap();
        assert_eq!(b.w.permission(0), Some(perm(Screen::Ask, Control::Ask)));
        let w1 = b.write();
        // The person lowers it and raises it again during the write.
        assert_eq!(
            b.w.set_permission(0, &perm(Screen::Ask, Control::Ask))
                .unwrap(),
            None
        );
        let t2 =
            b.w.set_permission(0, &perm(Screen::Always, Control::Ask))
                .unwrap()
                .unwrap();
        let a = b.done(w1.write, false);
        assert!(a.iter().any(|x| matches!(
            x,
            Action::PermissionDone { ticket, ok: false, .. } if *ticket == t1
        )));
        assert_eq!(b.w.permission(0), Some(perm(Screen::Ask, Control::Ask)));
        b.now += 1_000;
        let w2 = b.write();
        assert_eq!(
            Image::parse(&w2.image)
                .unwrap()
                .pair(0)
                .unwrap()
                .wfss
                .screen,
            Screen::Always
        );
        let a = b.done(w2.write, true);
        assert!(a.iter().any(|x| matches!(
            x,
            Action::PermissionDone { ticket, ok: true, .. } if *ticket == t2
        )));
        assert_eq!(b.w.permission(0), Some(perm(Screen::Always, Control::Ask)));
        // A raise whose write fails with no change since goes back.
        assert!(
            b.w.set_permission(0, &perm(Screen::Ask, Control::Never))
                .unwrap()
                .is_none()
        );
        let t3 =
            b.w.set_permission(0, &perm(Screen::Always, Control::Ask))
                .unwrap()
                .unwrap();
        let w3 = b.write();
        let a = b.done(w3.write, false);
        assert!(a.iter().any(|x| matches!(
            x,
            Action::PermissionDone { ticket, ok: false, .. } if *ticket == t3
        )));
        b.now += 2_000;
        let w4 = b.write();
        let p = Image::parse(&w4.image).unwrap().pair(0).unwrap().wfss;
        assert_eq!((p.screen, p.control), (Screen::Ask, Control::Never));
    }

    /// A chain write of a pair no longer in the archive is answered at once,
    /// without a write; one asked before the removal is answered by its
    /// write, with ok = 0.
    #[test]
    fn a_chain_write_of_a_removed_pair_is_answered_at_once() {
        let mut b = bed(2);
        b.ask(1, Side::Opens, 1, &chain(70), true);
        let st = Stores {
            erased: Some(1),
            device: Some(Secret::new([6; DEVICE_RECORD_LEN])),
            pair: None,
        };
        assert_eq!(b.w.apply_stores(st).unwrap(), None);
        b.w.hold(EV_STORE_DEVICE | super::EV_PAIR_ERASED, 1, None)
            .unwrap();
        b.ask(1, Side::Opens, 2, &chain(71), true);
        assert!(matches!(
            b.w.take().as_slice(),
            [Action::ChainDone {
                write: 2,
                ok: false,
                pair: 1,
                ..
            }]
        ));
        let w1 = b.write();
        assert_eq!(Image::parse(&w1.image).unwrap().pair_count(), 1);
        let a = b.done(w1.write, true);
        assert_eq!(answers(&a), vec![(1, false)]);
        assert!(matches!(a.last(), Some(Action::Library { pair: 1, .. })));
        assert_eq!(b.w.record(1, Side::Opens).map(|_| ()), None);
    }

    /// Section 6.6: 1 s after a failed write, doubled at every failure in a
    /// row up to 60 s; a success ends the wait.
    #[test]
    fn the_waits_after_failed_writes() {
        let mut b = bed(0);
        b.w.set_settings(&Settings::default()).unwrap();
        for want in [1_000, 2_000, 4_000, 8_000, 16_000, 32_000, 60_000, 60_000] {
            let w = b.write();
            let a = b.done(w.write, false);
            assert!(
                matches!(a.as_slice(), [Action::Failed, Action::Wake(t)] if *t == b.now + want)
            );
            b.now += want - 1;
            assert!(b.poll().is_empty());
            b.now += 1;
        }
        let w = b.write();
        assert!(b.done(w.write, true).is_empty());
        b.w.set_settings(&Settings::default()).unwrap();
        let w = b.write();
        let a = b.done(w.write, false);
        assert!(matches!(a.as_slice(), [Action::Failed, Action::Wake(t)] if *t == b.now + 1_000));
    }

    /// Before the record of `wfas3_device_init` is on the disk nothing else
    /// is taken, and a failed first write is tried again.
    #[test]
    fn nothing_before_the_record_of_the_device_is_written() {
        let mut w = Writer::start(None, &[7; DEVICE_RECORD_LEN]).unwrap();
        let mut rng = Det::new(b"early").unwrap();
        let k = [1u8; 32];
        assert!(w.set_settings(&Settings::default()).is_err());
        assert!(
            w.write_chain(0, Side::Opens, 1, &chain(1), true, 0)
                .is_err()
        );
        assert!(w.set_name(0, &[0; 32]).is_err());
        w.poll(0, &mut rng, &k).unwrap();
        let Some(Action::Write { write, file, .. }) = w.take().pop() else {
            panic!("no first write");
        };
        let img = open(&k, &file).unwrap();
        let img = Image::parse(img.expose()).unwrap();
        assert_eq!(img.pair_count(), 0);
        assert_eq!(*img.settings(), Settings::default());
        w.done_with(write, false, 5, &mut |_, _| panic!("not an output"))
            .unwrap();
        assert!(!w.ready() && w.library_waiting());
        w.assume_imported();
        assert!(w.set_settings(&Settings::default()).is_err());
        w.poll(1_005, &mut rng, &k).unwrap();
        let Some(Action::Write { write, .. }) = w.take().pop() else {
            panic!("no second write");
        };
        w.done_with(write, true, 1_010, &mut |_, _| panic!("not an output"))
            .unwrap();
        assert!(matches!(w.take().as_slice(), [Action::Ready]));
        assert!(w.ready() && !w.library_waiting());
    }

    #[test]
    fn deterministic_streams() {
        let mut all = WriterReached::default();
        for i in 0..300 {
            let r = run(&stream(i));
            all.writes += r.writes;
            all.failed += r.failed;
            all.chain_ok += r.chain_ok;
            all.chain_failed += r.chain_failed;
            all.at_once += r.at_once;
            all.reverted += r.reverted;
            all.library += r.library;
            all.again += r.again;
            all.refused += r.refused;
            all.removed += r.removed;
            all.raised += r.raised;
            all.raise_failed += r.raise_failed;
        }
        // The streams reach every part of the writer.
        assert!(all.writes > 3_000, "{all:?}");
        assert!(all.failed > 500, "{all:?}");
        assert!(all.chain_ok > 2_000 && all.chain_failed > 500, "{all:?}");
        assert!(all.at_once > 100 && all.reverted > 100, "{all:?}");
        assert!(all.library > 1_000 && all.again > 200, "{all:?}");
        assert!(all.refused > 30 && all.removed > 100, "{all:?}");
        assert!(all.raised > 500 && all.raise_failed > 300, "{all:?}");
    }

    /// The seeds of `tools/fuzz_seeds.py` (the first streams).
    #[test]
    fn the_seeds_reach_their_paths() {
        let r = run(&stream(0));
        assert!(r.writes > 5 && r.chain_ok > 0, "{r:?}");
    }
}
