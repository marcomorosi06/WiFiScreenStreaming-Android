// Tests of the archive writer (section 6.6 of the specification)
// with real devices of WFAS v3: the first start, a start with an archive and
// its import, the peer key that does not match, the last image during a
// write, a failed advancing write, restricting changes after a failure,
// a real store of the library after a failed write (`wfas3_ext_suspect`), the
// removal of a pair, the permissions, and the order of section 5.1.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

#![allow(
    clippy::unwrap_used,
    clippy::indexing_slicing,
    clippy::panic,
    missing_docs,
    reason = "test code"
)]

mod common;

use common::{TestRng, paired};
use wfas3_sys::consts::{
    DEVICE_RECORD_LEN, EV_ENTRY_KEYS, EV_PAIR_ERASED, EV_STORE_DEVICE, EV_STORE_PAIR, EV_SUSPECT,
    EXT_HANDSHAKE, PAIR_RECORD_LEN, SEED_LEN,
};
use wfas3_sys::{Device, Out};
use wfss_core::Error;
use wfss_core::archive::{new_pair, open, seal};
use wfss_core::keys::PairInfo;
use wfss_core::writer::{Action, Side, Writer};
use wfss_wire::WireError;
use wfss_wire::chain::ChainRecord;
use wfss_wire::store::{
    Control, Image, Limit, PairRecord, Permissions, Screen, Settings, image_len, write_image,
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

const K: [u8; 32] = [0x4B; 32];

/// The application around one writer: its device, its random source, the
/// raw clock, and the files written.
struct App {
    w: Writer,
    dev: Device,
    out: Out,
    rng: TestRng,
    now: u64,
}

/// One write, opened.
struct Wrote {
    write: u64,
    image: Vec<u8>,
}

impl App {
    fn poll(&mut self) -> Vec<Action> {
        self.w.poll(self.now, &mut self.rng, &K).unwrap();
        self.w.take()
    }

    fn write(&mut self) -> Wrote {
        let mut a = self.poll();
        assert_eq!(a.len(), 1, "one write");
        let Some(Action::Write { write, file, .. }) = a.pop() else {
            panic!("no write");
        };
        Wrote {
            write,
            image: open(&K, &file).unwrap().expose().to_vec(),
        }
    }

    fn done(&mut self, write: u64, ok: bool) -> Vec<Action> {
        self.w
            .done(write, ok, self.now, &mut self.dev, &mut self.out)
            .unwrap();
        self.w.take()
    }

    /// A write that succeeds; its actions.
    fn write_ok(&mut self) -> (Wrote, Vec<Action>) {
        let w = self.write();
        let a = self.done(w.write, true);
        (w, a)
    }
}

fn chain(n: u8) -> ChainRecord {
    ChainRecord::new(&[n; 32]).unwrap()
}

fn bytes(c: &ChainRecord) -> Vec<u8> {
    c.to_bytes().to_vec()
}

fn image_chain(image: &[u8], side: Side) -> Vec<u8> {
    let img = Image::parse(image).unwrap();
    let p = img.pair(0).unwrap();
    match side {
        Side::Opens => bytes(&p.wfss.opens),
        Side::Answers => bytes(&p.wfss.answers),
    }
}

fn answers(a: &[Action]) -> Vec<(u64, bool)> {
    a.iter()
        .filter_map(|x| match x {
            Action::ChainDone { write, ok, .. } => Some((*write, *ok)),
            _ => None,
        })
        .collect()
}

/// The archive of device A of `paired()`: its device record, its pair 0
/// and the WFSS record of that pair, with `peer` in place of its peer key
/// if given.
fn archive_of_a(peer: Option<[u8; 32]>) -> (Vec<u8>, [u8; 32], ChainRecord) {
    let p = paired();
    let mut drec = [0u8; DEVICE_RECORD_LEN];
    p.a.export(&mut drec).unwrap();
    let mut prec = [0u8; PAIR_RECORD_LEN];
    p.a.pair_export(0, &mut prec).unwrap();
    let mut name = [0u8; 32];
    name[..5].copy_from_slice(b"Tower");
    let mut wfss = new_pair(&p.a, 0, Some(&name)).unwrap();
    let opens = wfss.opens.duplicate();
    if let Some(k) = peer {
        wfss.peer_pub = k;
    }
    let settings = Settings {
        max_viewers: 2,
        ..Settings::default()
    };
    let rows: Vec<(&[u8; PAIR_RECORD_LEN], &PairRecord)> = vec![(&prec, &wfss)];
    let mut image = vec![0u8; image_len(1).unwrap()];
    write_image(&mut image, &drec, &settings, &rows).unwrap();
    (seal(&K, &[0x53; 32], &image).unwrap(), p.pub_b, opens)
}

/// A device started from the archive `file` (or the first start), with
/// its writer: the record of `wfas3_device_init` written first.
fn start(file: Option<&[u8]>) -> App {
    wfas3_sys::selftest().unwrap();
    let image = file.map(|f| open(&K, f).unwrap());
    let mut rec = [0u8; DEVICE_RECORD_LEN];
    if let Some(img) = image.as_ref() {
        rec = *Image::parse(img.expose()).unwrap().device_record().unwrap();
    }
    let mut dev = Device::new().unwrap();
    dev.init(&[0x5Eu8; SEED_LEN], &mut rec, image.is_some(), 5_000_000)
        .unwrap();
    let w = Writer::start(
        image.as_ref().map(wfss_core::secret::SecretBytes::expose),
        &rec,
    )
    .unwrap();
    App {
        w,
        dev,
        out: Out::new(),
        rng: TestRng::new(b"writer app"),
        now: 5_000,
    }
}

/// `start`, then the first write and the import.
fn started(file: Option<&[u8]>) -> App {
    let mut app = start(file);
    let (_, a) = app.write_ok();
    assert!(matches!(a.as_slice(), [Action::Ready]));
    app.w.import(&mut app.dev).unwrap();
    app
}

#[test]
fn the_first_start_writes_the_device_record_first() {
    let mut app = start(None);
    let mut rec = [0u8; DEVICE_RECORD_LEN];
    app.dev.export(&mut rec).unwrap();
    // Section 5.1: nothing else before the record is written.
    assert_eq!(app.w.import(&mut app.dev), Err(Error::State));
    assert_eq!(app.w.library(&app.dev, &app.out), Err(Error::State));
    assert_eq!(app.w.set_settings(&Settings::default()), Err(Error::State));
    let w1 = app.write();
    let img = Image::parse(&w1.image).unwrap();
    assert_eq!(img.device_record().unwrap(), &rec);
    assert_eq!(img.pair_count(), 0);
    assert_eq!(*img.settings(), Settings::default());
    // A failure: nothing is ready, the same record is written again.
    let a = app.done(w1.write, false);
    assert!(matches!(a.as_slice(), [Action::Failed, Action::Wake(_)]));
    assert!(!app.w.ready());
    app.now += 1_000;
    let (w2, a) = app.write_ok();
    assert_eq!(
        Image::parse(&w2.image).unwrap().device_record().unwrap(),
        &rec
    );
    assert!(matches!(a.as_slice(), [Action::Ready]));
    app.w.import(&mut app.dev).unwrap();
    assert_eq!(app.w.import(&mut app.dev), Err(Error::State));
    assert!(!app.w.pending());
}

#[test]
fn a_start_with_an_archive_imports_its_pairs() {
    let (file, pub_b, opens) = archive_of_a(None);
    let mut app = start(Some(&file));
    assert_eq!(app.w.pairs().collect::<Vec<_>>(), vec![0]);
    assert_eq!(app.w.peer(0), Some(pub_b));
    assert_eq!(app.w.settings().max_viewers, 2);
    assert_eq!(app.w.permission(0), Some(perm(Screen::Ask, Control::Ask)));
    let mut name = [0u8; 32];
    name[..5].copy_from_slice(b"Tower");
    assert_eq!(app.w.name(0), Some(name));
    assert_eq!(bytes(&app.w.record(0, Side::Opens).unwrap()), bytes(&opens));
    // The library has no pair before the import.
    assert!(PairInfo::read(&app.dev, 0).is_err());
    let (w1, _) = app.write_ok();
    let mut rec = [0u8; DEVICE_RECORD_LEN];
    app.dev.export(&mut rec).unwrap();
    assert_eq!(
        Image::parse(&w1.image).unwrap().device_record().unwrap(),
        &rec
    );
    app.w.import(&mut app.dev).unwrap();
    assert_eq!(PairInfo::read(&app.dev, 0).unwrap().peer, pub_b);
    // The stores of the library are asynchronous now (section 5.1).
    app.dev.ext_suspect(0, &mut app.out).unwrap();
    assert!(app.out.held());
}

#[test]
fn a_peer_key_that_does_not_match_stops_the_import() {
    let (file, _, _) = archive_of_a(Some([0x77; 32]));
    let mut app = start(Some(&file));
    let _ = app.write_ok();
    assert_eq!(
        app.w.import(&mut app.dev),
        Err(Error::Format(WireError::Range))
    );
    // Nothing else is taken: the archive is not read (section 6.4).
    assert_eq!(app.w.set_settings(&Settings::default()), Err(Error::State));
}

#[test]
fn each_write_takes_the_last_image_when_it_starts() {
    let (file, _, opens) = archive_of_a(None);
    let mut app = started(Some(&file));
    app.w
        .write_chain(0, Side::Answers, 1, &chain(50), true, app.now)
        .unwrap();
    let w1 = app.write();
    assert_eq!(image_chain(&w1.image, Side::Answers), bytes(&chain(50)));
    // Changes during the write wait for the next one.
    let mut blocked = opens.duplicate();
    blocked.blocked = true;
    app.w
        .write_chain(0, Side::Opens, 2, &blocked, false, app.now)
        .unwrap();
    let s = Settings {
        max_viewers: 9,
        ..Settings::default()
    };
    app.w.set_settings(&s).unwrap();
    assert!(app.poll().is_empty());
    let a = app.done(w1.write, true);
    assert_eq!(answers(&a), vec![(1, true)]);
    assert_eq!(image_chain(&w1.image, Side::Opens), bytes(&opens));
    let (w2, a) = app.write_ok();
    assert_eq!(answers(&a), vec![(2, true)]);
    assert_eq!(image_chain(&w2.image, Side::Opens), bytes(&blocked));
    assert_eq!(image_chain(&w2.image, Side::Answers), bytes(&chain(50)));
    assert_eq!(*Image::parse(&w2.image).unwrap().settings(), s);
    // Nothing more to write.
    assert!(app.poll().is_empty());
}

#[test]
fn a_failed_advancing_write_goes_back_to_the_disk() {
    let (file, _, _) = archive_of_a(None);
    let mut app = started(Some(&file));
    app.w
        .write_chain(0, Side::Answers, 1, &chain(50), true, app.now)
        .unwrap();
    let _ = app.write_ok();
    app.w
        .write_chain(0, Side::Answers, 2, &chain(60), true, app.now)
        .unwrap();
    let w2 = app.write();
    let a = app.done(w2.write, false);
    assert_eq!(answers(&a), vec![(2, false)]);
    // Section 6.6: the chain is the one on the disk, until its machine
    // gives its state again.
    assert_eq!(
        bytes(&app.w.record(0, Side::Answers).unwrap()),
        bytes(&chain(50))
    );
    app.now += 1_000;
    let w3 = app.write();
    assert_eq!(image_chain(&w3.image, Side::Answers), bytes(&chain(50)));
    // A non-advancing image given after the failed one is kept.
    let _ = app.done(w3.write, true);
    app.w
        .write_chain(0, Side::Answers, 3, &chain(70), true, app.now)
        .unwrap();
    let w4 = app.write();
    app.w.dirty_chain(0, Side::Answers, &chain(71)).unwrap();
    let a = app.done(w4.write, false);
    assert_eq!(answers(&a), vec![(3, false)]);
    assert_eq!(
        bytes(&app.w.record(0, Side::Answers).unwrap()),
        bytes(&chain(71))
    );
}

#[test]
fn restricting_changes_stay_after_a_failure() {
    let (file, _, opens) = archive_of_a(None);
    let mut app = started(Some(&file));
    let mut blocked = opens.duplicate();
    blocked.blocked = true;
    blocked.hello_counter = 1 << 40;
    app.w.dirty_chain(0, Side::Opens, &blocked).unwrap();
    assert_eq!(
        app.w
            .set_permission(0, &perm(Screen::Never, Control::Never))
            .unwrap(),
        None
    );
    let w1 = app.write();
    let a = app.done(w1.write, false);
    assert!(a.iter().any(|x| matches!(x, Action::Failed)));
    assert_eq!(
        app.w.permission(0),
        Some(perm(Screen::Never, Control::Never))
    );
    assert_eq!(
        bytes(&app.w.record(0, Side::Opens).unwrap()),
        bytes(&blocked)
    );
    app.now += 1_000;
    let w2 = app.write();
    assert_eq!(image_chain(&w2.image, Side::Opens), bytes(&blocked));
    let p = Image::parse(&w2.image).unwrap().pair(0).unwrap().wfss;
    assert_eq!((p.screen, p.control), (Screen::Never, Control::Never));
}

#[test]
fn a_store_of_the_library_after_a_failed_write() {
    let (file, _, _) = archive_of_a(None);
    let mut app = started(Some(&file));
    // A store of the library (the pair marked suspect), held.
    app.dev.ext_suspect(0, &mut app.out).unwrap();
    assert!(app.out.held());
    assert_eq!(
        app.out.events() & (EV_STORE_PAIR | EV_SUSPECT),
        EV_STORE_PAIR | EV_SUSPECT
    );
    let out = std::mem::replace(&mut app.out, Out::new());
    assert_eq!(app.w.library(&app.dev, &out), Ok(true));
    app.out = out;
    assert!(app.w.library_waiting());
    // While it waits the library refuses every call that changes it.
    let mut other = Out::new();
    assert!(app.dev.pair_remove(0, &mut other).is_err());
    // The write fails: wfas3_store_done(0) asks for the same stores again,
    // and nothing that depends on them leaves.
    let w1 = app.write();
    let a = app.done(w1.write, false);
    assert!(!a.iter().any(|x| matches!(x, Action::Library { .. })));
    assert!(app.w.library_waiting() && app.out.held());
    assert!(app.dev.pair_remove(0, &mut other).is_err());
    // The next write carries the record of the suspect pair.
    app.now += 1_000;
    let w2 = app.write();
    let img = Image::parse(&w2.image).unwrap();
    assert_eq!(img.pair(0).unwrap().wfas[1] & 0x02, 0x02, "suspect");
    let a = app.done(w2.write, true);
    assert!(matches!(
        a.as_slice(),
        [Action::Library { events, pair: 0 }] if *events & EV_SUSPECT != 0
            && *events & (EV_STORE_PAIR | EV_STORE_DEVICE) == 0
    ));
    assert!(!app.w.library_waiting() && !app.out.held());
    // The library takes calls again.
    assert!(app.dev.pair_remove(0, &mut other).is_ok());
}

#[test]
fn a_removed_pair_holds_at_once() {
    let (file, _, _) = archive_of_a(None);
    let mut app = started(Some(&file));
    app.w
        .write_chain(0, Side::Opens, 1, &chain(40), true, app.now)
        .unwrap();
    app.dev.pair_remove(0, &mut app.out).unwrap();
    assert!(app.out.held());
    let ev = app.out.events();
    assert_eq!(
        ev & (EV_STORE_DEVICE | EV_PAIR_ERASED),
        EV_STORE_DEVICE | EV_PAIR_ERASED
    );
    let out = std::mem::replace(&mut app.out, Out::new());
    assert_eq!(app.w.library(&app.dev, &out), Ok(true));
    app.out = out;
    // Out of the archive at once (it restricts); its machine still lives
    // until the Library of the removal, and its writes are answered at
    // once.
    assert_eq!(app.w.peer(0), None);
    assert!(
        app.w
            .set_permission(0, &perm(Screen::Always, Control::Ask))
            .is_err()
    );
    app.w
        .write_chain(0, Side::Opens, 2, &chain(41), true, app.now)
        .unwrap();
    assert_eq!(answers(&app.w.take()), vec![(2, false)]);
    let (w1, a) = app.write_ok();
    let mut rec = [0u8; DEVICE_RECORD_LEN];
    app.dev.export(&mut rec).unwrap();
    let img = Image::parse(&w1.image).unwrap();
    assert_eq!(img.pair_count(), 0);
    assert_eq!(img.device_record().unwrap(), &rec);
    assert_eq!(answers(&a), vec![(1, false)]);
    assert!(matches!(
        a.last(),
        Some(Action::Library { events, pair: 0 })
            if *events & EV_PAIR_ERASED != 0 && *events & EV_ENTRY_KEYS != 0
    ));
}

#[test]
fn permissions_raised_lowered_and_failed() {
    let (file, _, _) = archive_of_a(None);
    let mut app = started(Some(&file));
    // A raise: in force only after its write.
    let t = app
        .w
        .set_permission(0, &perm(Screen::Always, Control::Ask))
        .unwrap()
        .unwrap();
    assert_eq!(app.w.permission(0), Some(perm(Screen::Ask, Control::Ask)));
    let (w1, a) = app.write_ok();
    let p = Image::parse(&w1.image).unwrap().pair(0).unwrap().wfss;
    assert_eq!(p.screen, Screen::Always);
    assert!(a.iter().any(|x| matches!(
        x,
        Action::PermissionDone { ticket, ok: true, pair: 0 } if *ticket == t
    )));
    assert_eq!(
        app.w.permission(0),
        Some(perm(Screen::Always, Control::Ask))
    );
    // A lowering: in force at once, no answer.
    assert_eq!(
        app.w
            .set_permission(0, &perm(Screen::Never, Control::Ask))
            .unwrap(),
        None
    );
    assert_eq!(app.w.permission(0), Some(perm(Screen::Never, Control::Ask)));
    let _ = app.write_ok();
    // A raise whose write fails is dropped, and the next write carries the
    // value in force.
    let t = app
        .w
        .set_permission(0, &perm(Screen::Ask, Control::Ask))
        .unwrap()
        .unwrap();
    let w = app.write();
    let a = app.done(w.write, false);
    assert!(a.iter().any(|x| matches!(
        x,
        Action::PermissionDone { ticket, ok: false, .. } if *ticket == t
    )));
    assert_eq!(app.w.permission(0), Some(perm(Screen::Never, Control::Ask)));
    app.now += 1_000;
    let w = app.write();
    let p = Image::parse(&w.image).unwrap().pair(0).unwrap().wfss;
    assert_eq!((p.screen, p.control), (Screen::Never, Control::Ask));
    // A raise lowered again before its write ends is not in force.
    let _ = app.done(w.write, true);
    let t = app
        .w
        .set_permission(0, &perm(Screen::Always, Control::Ask))
        .unwrap()
        .unwrap();
    let w = app.write();
    app.w
        .set_permission(0, &perm(Screen::Never, Control::Never))
        .unwrap();
    let a = app.done(w.write, true);
    assert!(a.iter().any(|x| matches!(
        x,
        Action::PermissionDone { ticket, ok: false, .. } if *ticket == t
    )));
    assert_eq!(
        app.w.permission(0),
        Some(perm(Screen::Never, Control::Never))
    );
}

#[test]
fn local_names_are_cleaned() {
    let (file, _, _) = archive_of_a(None);
    let mut app = started(Some(&file));
    let mut raw = [0u8; 32];
    raw[..7].copy_from_slice(b"Den\x1b[2J");
    app.w.set_name(0, &raw).unwrap();
    let mut want = [0u8; 32];
    want[..6].copy_from_slice(b"Den[2J");
    assert_eq!(app.w.name(0), Some(want));
    let (w, _) = app.write_ok();
    assert_eq!(
        Image::parse(&w.image).unwrap().pair(0).unwrap().wfss.name,
        want
    );
    assert_eq!(app.w.set_name(3, &raw), Err(Error::State));
}

/// A copy of pair 0 of the library in `slot`, with `peer` as its peer key
/// (the same key for a peer that paired again with it): a pair the library
/// has and the archive does not.
fn library_pair(app: &mut App, slot: u32, peer: Option<[u8; 32]>) -> [u8; 32] {
    let mut rec = [0u8; PAIR_RECORD_LEN];
    app.dev.pair_export(0, &mut rec).unwrap();
    if let Some(k) = peer {
        rec[36..68].copy_from_slice(&k);
    }
    app.dev.pair_import(slot, &rec).unwrap();
    PairInfo::read(&app.dev, slot).unwrap().peer
}

#[test]
fn a_store_of_a_pair_the_archive_lacks_adds_it() {
    // Sections 5.3 and 5.4: a store of a pair the archive does not have, without
    // WFAS3_EV_PAIRED, adds its WFSS record with no name and "never".
    let (file, pub_b, _) = archive_of_a(None);
    let mut app = started(Some(&file));
    let mut other = [0u8; 32];
    wfas3_sys::tp::x25519_public(&[0x66; 32], &mut other);
    let peer = library_pair(&mut app, 1, Some(other));
    assert_ne!(peer, pub_b);
    // The first handshake of another protocol on it asks for its store.
    app.dev.ext_session(1, EXT_HANDSHAKE, &mut app.out).unwrap();
    assert!(app.out.held() && app.out.events() & EV_STORE_PAIR != 0);
    let out = std::mem::replace(&mut app.out, Out::new());
    assert_eq!(app.w.library(&app.dev, &out), Ok(true));
    app.out = out;
    assert_eq!(app.w.peer(1), Some(peer));
    assert_eq!(app.w.name(1), Some([0; 32]));
    assert_eq!(
        app.w.permission(1),
        Some(perm(Screen::Never, Control::Never))
    );
    let info = PairInfo::read(&app.dev, 1).unwrap();
    let p0 = wfss_core::keys::psk0(&app.dev, 1, &info.opens()).unwrap();
    assert_eq!(
        bytes(&app.w.record(1, Side::Opens).unwrap()),
        bytes(&ChainRecord::new(p0.expose()).unwrap())
    );
    let (w, a) = app.write_ok();
    let img = Image::parse(&w.image).unwrap();
    assert_eq!(img.pair_count(), 2);
    assert!(matches!(a.as_slice(), [Action::Library { pair: 1, .. }]));
}

#[test]
fn a_new_pair_with_the_key_of_another_is_not_written() {
    let (file, pub_b, _) = archive_of_a(None);
    let mut app = started(Some(&file));
    // The library has the same peer key in slot 2 (WFAS v3 does not refuse
    // it); its first store does not reach the archive.
    assert_eq!(library_pair(&mut app, 2, None), pub_b);
    app.dev.ext_session(2, EXT_HANDSHAKE, &mut app.out).unwrap();
    let out = std::mem::replace(&mut app.out, Out::new());
    assert_eq!(app.w.library(&app.dev, &out), Ok(true));
    app.out = out;
    assert_eq!(app.w.peer(2), None);
    let w = app.write();
    assert_eq!(Image::parse(&w.image).unwrap().pair_count(), 1);
    // A failure: the stores asked again are refused again.
    let a = app.done(w.write, false);
    assert!(!a.iter().any(|x| matches!(x, Action::Library { .. })));
    app.now += 1_000;
    let (w, a) = app.write_ok();
    assert_eq!(Image::parse(&w.image).unwrap().pair_count(), 1);
    assert!(matches!(
        a.as_slice(),
        [
            Action::PairRefused { pair: 2 },
            Action::Library { pair: 2, .. }
        ]
    ));
    // The application removes it: nothing changes in the archive but the
    // device record.
    app.dev.pair_remove(2, &mut app.out).unwrap();
    let out = std::mem::replace(&mut app.out, Out::new());
    assert_eq!(app.w.library(&app.dev, &out), Ok(true));
    app.out = out;
    let (w, _) = app.write_ok();
    let img = Image::parse(&w.image).unwrap();
    assert_eq!(img.pair_count(), 1);
    assert_eq!(app.w.peer(0), Some(pub_b));
}

#[test]
fn a_suspect_pair_the_archive_lacks_is_not_written() {
    // WFAS v3 derives nothing from the keys of a suspect pair, so it has no
    // WFSS record: refused, and removed by the application.
    let (file, _, _) = archive_of_a(None);
    let mut app = started(Some(&file));
    let mut other = [0u8; 32];
    wfas3_sys::tp::x25519_public(&[0x67; 32], &mut other);
    library_pair(&mut app, 3, Some(other));
    app.dev.ext_suspect(3, &mut app.out).unwrap();
    let out = std::mem::replace(&mut app.out, Out::new());
    assert_eq!(app.w.library(&app.dev, &out), Ok(true));
    app.out = out;
    assert_eq!(app.w.peer(3), None);
    let (w, a) = app.write_ok();
    assert_eq!(Image::parse(&w.image).unwrap().pair_count(), 1);
    assert!(matches!(
        a.as_slice(),
        [Action::PairRefused { pair: 3 }, Action::Library { pair: 3, events }]
            if *events & EV_SUSPECT != 0
    ));
}

#[test]
fn records_and_settings_out_of_their_ranges_are_refused() {
    // Section 6.3: nothing that a reader would refuse enters the state.
    let (file, _, opens) = archive_of_a(None);
    let mut app = started(Some(&file));
    let mut bad = opens.duplicate();
    bad.hello_counter = 1 << 63;
    assert!(
        app.w
            .write_chain(0, Side::Opens, 1, &bad, true, app.now)
            .is_err()
    );
    assert!(app.w.dirty_chain(0, Side::Opens, &bad).is_err());
    let mut bad = opens.duplicate();
    bad.history[0] = [1; 16];
    assert!(app.w.dirty_chain(0, Side::Answers, &bad).is_err());
    for s in [
        Settings {
            max_viewers: 0,
            ..Settings::default()
        },
        Settings {
            max_viewers: 17,
            ..Settings::default()
        },
        Settings {
            interface_count: 1,
            ..Settings::default()
        },
    ] {
        assert!(app.w.set_settings(&s).is_err());
    }
    assert!(app.w.take().is_empty());
    assert!(!app.w.pending());
    assert_eq!(bytes(&app.w.record(0, Side::Opens).unwrap()), bytes(&opens));
    assert_eq!(
        *app.w.settings(),
        Settings {
            max_viewers: 2,
            ..Settings::default()
        }
    );
}

#[test]
fn the_fields_of_control_each_by_itself() {
    let (file, _, _) = archive_of_a(None);
    let mut app = started(Some(&file));
    let free = Permissions {
        screen: Screen::Always,
        control: Control::Unattended,
        limit: Limit::Hours8,
        while_used: true,
    };
    // A state that is not canonical is refused and changes nothing.
    let ask_used = Permissions {
        while_used: true,
        ..perm(Screen::Ask, Control::Ask)
    };
    assert!(app.w.set_permission(0, &ask_used).is_err());
    let never_long = Permissions {
        limit: Limit::Hour1,
        ..perm(Screen::Ask, Control::Never)
    };
    assert!(app.w.set_permission(0, &never_long).is_err());
    assert!(!app.w.pending());
    // Every field raised: in force only after the write.
    let t = app.w.set_permission(0, &free).unwrap().unwrap();
    assert_eq!(app.w.permission(0), Some(perm(Screen::Ask, Control::Ask)));
    assert_eq!(app.w.permission_image(0), Some(free));
    let (w1, a) = app.write_ok();
    let p = Image::parse(&w1.image).unwrap().pair(0).unwrap().wfss;
    assert_eq!(p.permissions(), free);
    assert!(a.iter().any(|x| matches!(
        x,
        Action::PermissionDone { ticket, ok: true, .. } if *ticket == t
    )));
    assert_eq!(app.w.permission(0), Some(free));
    // A lowering of the control to 1 with a longer nothing: at once, and
    // bit 0 goes with it (canonical).
    let ask_8 = Permissions {
        limit: Limit::Hours8,
        ..perm(Screen::Always, Control::Ask)
    };
    assert_eq!(app.w.set_permission(0, &ask_8).unwrap(), None);
    assert_eq!(app.w.permission(0), Some(ask_8));
    let _ = app.write_ok();
    // A mixed change: the control raised again, the limit lowered. The
    // lowering holds at once, the raise waits; a failed write drops only
    // the raise.
    let mixed = Permissions {
        limit: Limit::Minutes30,
        ..free
    };
    let t = app.w.set_permission(0, &mixed).unwrap().unwrap();
    let now = Permissions {
        limit: Limit::Minutes30,
        ..ask_8
    };
    assert_eq!(app.w.permission(0), Some(now));
    let w = app.write();
    let a = app.done(w.write, false);
    assert!(a.iter().any(|x| matches!(
        x,
        Action::PermissionDone { ticket, ok: false, .. } if *ticket == t
    )));
    assert_eq!(app.w.permission(0), Some(now));
    assert_eq!(app.w.permission_image(0), Some(now));
    // The next write carries what is in force.
    app.now += 2_000;
    let (w2, _) = app.write_ok();
    let p = Image::parse(&w2.image).unwrap().pair(0).unwrap().wfss;
    assert_eq!(p.permissions(), now);
}

#[test]
fn the_switch_of_control_without_confirmation() {
    let (file, _, _) = archive_of_a(None);
    let mut app = started(Some(&file));
    assert!(!app.w.unattended_in_force());
    let on = Settings {
        unattended: true,
        ..app.w.settings().clone()
    };
    // Turned on: in force only after its write.
    let t = app.w.set_settings(&on).unwrap().unwrap();
    assert!(!app.w.unattended_in_force());
    assert!(app.w.settings().unattended);
    let (w1, a) = app.write_ok();
    assert!(Image::parse(&w1.image).unwrap().settings().unattended);
    assert!(a.iter().any(|x| matches!(
        x,
        Action::SettingsDone { ticket, ok: true } if *ticket == t
    )));
    assert!(app.w.unattended_in_force());
    // Another setting changed while it is on: no ticket.
    let more = Settings {
        dscp: false,
        ..on.clone()
    };
    assert_eq!(app.w.set_settings(&more).unwrap(), None);
    // Turned off: at once.
    let off = Settings {
        unattended: false,
        ..more.clone()
    };
    assert_eq!(app.w.set_settings(&off).unwrap(), None);
    assert!(!app.w.unattended_in_force());
    let _ = app.write_ok();
    // Turned on, and the write fails: it stays off, and so does the image.
    let t = app.w.set_settings(&more).unwrap().unwrap();
    let w = app.write();
    let a = app.done(w.write, false);
    assert!(a.iter().any(|x| matches!(
        x,
        Action::SettingsDone { ticket, ok: false } if *ticket == t
    )));
    assert!(!app.w.unattended_in_force());
    assert!(!app.w.settings().unattended);
    app.now += 2_000;
    let (w2, a) = app.write_ok();
    assert!(!Image::parse(&w2.image).unwrap().settings().unattended);
    assert!(!a.iter().any(|x| matches!(x, Action::SettingsDone { .. })));
}
