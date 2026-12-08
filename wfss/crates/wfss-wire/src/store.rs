// Stored formats (section 6 of the specification): the WFSS pair
// record (792 bytes), the settings (136), the image (177 + 1212 p) and the
// archive file and key file around it. The image is read in place: parsing
// checks every record once, and the pairs are then read from the checked
// bytes without copies.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Pair records, settings, the archive image and the archive files.

use zeroize::{Zeroize, Zeroizing};

use crate::WireError;
use crate::chain::{CHAIN_LEN, ChainRecord};
use crate::codec::{Reader, Writer};

/// Length of the WFAS v3 device record in the image.
pub const DEVICE_RECORD_LEN: usize = 40;
/// Length of the WFAS v3 pair record in the image.
pub const WFAS_PAIR_LEN: usize = 420;
/// Length of the WFSS pair record.
pub const PAIR_LEN: usize = 792;
/// Length of the settings.
pub const SETTINGS_LEN: usize = 136;
/// One pair in the image: the WFAS v3 record, then the WFSS record.
pub const IMAGE_PAIR_LEN: usize = WFAS_PAIR_LEN + PAIR_LEN;
/// The image before the pairs.
pub const IMAGE_HEAD_LEN: usize = DEVICE_RECORD_LEN + SETTINGS_LEN + 1;
/// Most pairs of a device (WFAS v3).
pub const MAX_PAIRS: usize = 64;
/// Header of the archive file, which is also the associated data.
pub const ARCHIVE_HEADER_LEN: usize = 52;
/// Tag of the archive file.
pub const ARCHIVE_TAG_LEN: usize = 16;
/// The magic of the archive file, "WFSSARCH".
pub const ARCHIVE_MAGIC: [u8; 8] = *b"WFSSARCH";
/// Version of the archive file.
pub const ARCHIVE_VERSION: u8 = 1;
/// Length of `archive.key` (Android).
pub const KEY_FILE_LEN: usize = 68;
/// The magic of `archive.key`, "WFSSKEY1".
pub const KEY_FILE_MAGIC: [u8; 8] = *b"WFSSKEY1";
/// Maximum number of viewers, at most.
pub const MAX_VIEWERS: u8 = 16;
/// Interface names in the settings.
pub const INTERFACES: usize = 8;
/// Bytes of an interface name (`IFNAMSIZ`).
pub const IFNAME_LEN: usize = 16;

/// Length of an image with `p` pairs.
#[must_use]
pub fn image_len(p: usize) -> Option<usize> {
    if p > MAX_PAIRS {
        return None;
    }
    IMAGE_PAIR_LEN.checked_mul(p)?.checked_add(IMAGE_HEAD_LEN)
}

/// Permission to watch this screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    /// 0: never.
    Never,
    /// 1: ask every time.
    Ask,
    /// 2: always.
    Always,
}

/// Permission to control mouse and keyboard (byte 789, section 6.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    /// 0: never.
    Never,
    /// 1: ask every time, with the code of the request (section 31.2).
    Ask,
    /// 2: without confirmation (section 28.1): in force only while the
    /// switch of the device is on (section 6.7, bit 5).
    Unattended,
}

/// The longest a grant of control lasts from its start (byte 790, section
/// 32.1). The levels grow with what they allow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    /// 0: 30 minutes, the default.
    Minutes30,
    /// 1: one hour.
    Hour1,
    /// 2: four hours.
    Hours4,
    /// 3: eight hours.
    Hours8,
    /// 4: no limit of duration (the other ends of section 32.1 remain).
    Unlimited,
}

impl Limit {
    /// The byte of the record.
    #[must_use]
    pub fn level(self) -> u8 {
        match self {
            Self::Minutes30 => 0,
            Self::Hour1 => 1,
            Self::Hours4 => 2,
            Self::Hours8 => 3,
            Self::Unlimited => 4,
        }
    }

    /// The limit of a byte of the record; `None` above 4.
    #[must_use]
    pub fn from_level(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::Minutes30),
            1 => Some(Self::Hour1),
            2 => Some(Self::Hours4),
            3 => Some(Self::Hours8),
            4 => Some(Self::Unlimited),
            _ => None,
        }
    }
}

/// The permissions of a pair: bytes 788 to 791 of its record (section
/// 6.5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Permissions {
    /// Byte 788.
    pub screen: Screen,
    /// Byte 789.
    pub control: Control,
    /// Byte 790.
    pub limit: Limit,
    /// Byte 791, bit 0: a request without confirmation is granted without
    /// a question even while this device is in use (section 28.1); off, it
    /// is asked as with `Control::Ask` while the device is in use.
    pub while_used: bool,
}

impl Permissions {
    /// A pair made by pairing (section 6.5): screen and control "ask", 30
    /// minutes.
    pub const PAIRED: Self = Self {
        screen: Screen::Ask,
        control: Control::Ask,
        limit: Limit::Minutes30,
        while_used: false,
    };

    /// Nothing allowed: a pair found in an archive written without WFSS.
    pub const NONE: Self = Self {
        screen: Screen::Never,
        control: Control::Never,
        limit: Limit::Minutes30,
        while_used: false,
    };

    /// One way to write each state (section 6.5): with control "never" the
    /// limit is 30 minutes and bit 0 of byte 791 is zero; with control
    /// "ask" that bit is zero.
    #[must_use]
    pub fn canonical(&self) -> bool {
        match self.control {
            Control::Never => self.limit == Limit::Minutes30 && !self.while_used,
            Control::Ask => !self.while_used,
            Control::Unattended => true,
        }
    }
}

/// The WFSS pair record, 792 bytes (section 6.5). It holds the two chains:
/// erased when dropped.
pub struct PairRecord {
    /// Static public key of the peer: binds this record to its WFAS v3
    /// record. Never zero.
    pub peer_pub: [u8; 32],
    /// Local name: UTF-8, zero padded.
    pub name: [u8; 32],
    /// Chain "this device opens": this device is R.
    pub opens: ChainRecord,
    /// Chain "the peer opens": this device is T.
    pub answers: ChainRecord,
    /// Permission screen.
    pub screen: Screen,
    /// Permission control.
    pub control: Control,
    /// The longest a grant of control lasts.
    pub limit: Limit,
    /// A request without confirmation is granted even while this device is
    /// in use.
    pub while_used: bool,
}

impl Drop for PairRecord {
    fn drop(&mut self) {
        self.name.zeroize();
    }
}

/// The local name is valid UTF-8 up to its first zero byte, and every byte
/// after it is zero.
fn name_ok(n: &[u8; 32]) -> bool {
    let end = n.iter().position(|&b| b == 0).unwrap_or(n.len());
    let (text, pad) = n.split_at(end);
    core::str::from_utf8(text).is_ok() && pad.iter().all(|&b| b == 0)
}

/// A local name is valid for a pair record (section 6.5): UTF-8 up to its
/// first zero byte, and every byte after it zero.
#[must_use]
pub fn name_valid(n: &[u8; 32]) -> bool {
    name_ok(n)
}

impl PairRecord {
    /// Parse a WFSS pair record.
    pub fn parse(b: &[u8; PAIR_LEN]) -> Result<Self, WireError> {
        let mut r = Reader::new(b);
        let peer_pub: [u8; 32] = r.arr()?;
        let name: [u8; 32] = r.arr()?;
        let opens = ChainRecord::parse(r.arr_ref::<CHAIN_LEN>()?)?;
        let answers = ChainRecord::parse(r.arr_ref::<CHAIN_LEN>()?)?;
        let screen = match r.u8()? {
            0 => Screen::Never,
            1 => Screen::Ask,
            2 => Screen::Always,
            _ => return Err(WireError::Range),
        };
        let control = match r.u8()? {
            0 => Control::Never,
            1 => Control::Ask,
            2 => Control::Unattended,
            _ => return Err(WireError::Range),
        };
        let limit = Limit::from_level(r.u8()?).ok_or(WireError::Range)?;
        let flags = r.u8()?;
        r.end()?;
        if flags & !1 != 0 {
            return Err(WireError::Reserved);
        }
        let while_used = flags & 1 != 0;
        let perms = Permissions {
            screen,
            control,
            limit,
            while_used,
        };
        if peer_pub.iter().all(|&x| x == 0) || !name_ok(&name) || !perms.canonical() {
            return Err(WireError::Range);
        }
        Ok(Self {
            peer_pub,
            name,
            opens,
            answers,
            screen,
            control,
            limit,
            while_used,
        })
    }

    /// The permissions of the record (bytes 788 to 791).
    #[must_use]
    pub fn permissions(&self) -> Permissions {
        Permissions {
            screen: self.screen,
            control: self.control,
            limit: self.limit,
            while_used: self.while_used,
        }
    }

    /// Set the permissions (bytes 788 to 791); [`WireError::Range`] for a
    /// state that is not canonical, which no record may hold.
    pub fn set_permissions(&mut self, p: &Permissions) -> Result<(), WireError> {
        if !p.canonical() {
            return Err(WireError::Range);
        }
        self.screen = p.screen;
        self.control = p.control;
        self.limit = p.limit;
        self.while_used = p.while_used;
        Ok(())
    }

    /// The 792 bytes, erased when dropped.
    #[must_use]
    pub fn to_bytes(&self) -> Zeroizing<[u8; PAIR_LEN]> {
        let mut out = Zeroizing::new([0u8; PAIR_LEN]);
        let mut w = Writer::new(&mut out[..]);
        self.write(&mut w);
        debug_assert!(w.done());
        out
    }

    /// Write the 792 bytes at the position of `w`, without a copy.
    fn write(&self, w: &mut Writer<'_>) {
        w.bytes(&self.peer_pub);
        w.bytes(&self.name);
        self.opens.write(w);
        self.answers.write(w);
        w.u8(match self.screen {
            Screen::Never => 0,
            Screen::Ask => 1,
            Screen::Always => 2,
        });
        w.u8(match self.control {
            Control::Never => 0,
            Control::Ask => 1,
            Control::Unattended => 2,
        });
        w.u8(self.limit.level());
        w.u8(u8::from(self.while_used));
    }
}

/// Settings, 136 bytes (section 6.7).
#[derive(Clone, Debug, PartialEq, Eq)]
#[allow(
    clippy::struct_excessive_bools,
    reason = "six independent switches of the user, one bit each of byte 1 (section 6.7)"
)]
pub struct Settings {
    /// Maximum number of viewers, 1 to 16.
    pub max_viewers: u8,
    /// Multicast on.
    pub multicast: bool,
    /// DSCP marks on.
    pub dscp: bool,
    /// Super blocked among the combinations.
    pub super_blocked: bool,
    /// Software encoder only.
    pub software_encoder_only: bool,
    /// Sharing on.
    pub sharing: bool,
    /// Control without confirmation allowed on this device (section 28.1).
    pub unattended: bool,
    /// The VPN or tunnel interfaces enabled by hand, at most 8, each 1 to
    /// 15 bytes of printable ASCII (section 6.7), NUL padded to 16.
    pub interfaces: [[u8; IFNAME_LEN]; INTERFACES],
    /// How many of `interfaces` are used.
    pub interface_count: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            max_viewers: 4,
            multicast: false,
            dscp: true,
            super_blocked: false,
            software_encoder_only: true,
            sharing: true,
            unattended: false,
            interfaces: [[0; IFNAME_LEN]; INTERFACES],
            interface_count: 0,
        }
    }
}

/// An interface name: 1 to 15 printable ASCII bytes other than '/' and ':',
/// not "." or "..", then zero bytes (section 6.7, section 6.7: what
/// `dev_valid_name` of Linux accepts, restricted to printable ASCII).
fn ifname_ok(n: &[u8; IFNAME_LEN]) -> bool {
    let end = n.iter().position(|&b| b == 0).unwrap_or(n.len());
    let (text, pad) = n.split_at(end);
    (1..IFNAME_LEN).contains(&text.len())
        && text
            .iter()
            .all(|&b| (0x21..=0x7E).contains(&b) && b != b'/' && b != b':')
        && text != b"."
        && text != b".."
        && pad.iter().all(|&b| b == 0)
}

impl Settings {
    /// Parse the settings.
    pub fn parse(b: &[u8; SETTINGS_LEN]) -> Result<Self, WireError> {
        let mut r = Reader::new(b);
        let max_viewers = r.u8()?;
        let flags = r.u8()?;
        let count = r.u8()?;
        r.zeros(5)?;
        let mut interfaces = [[0u8; IFNAME_LEN]; INTERFACES];
        for i in &mut interfaces {
            *i = r.arr()?;
        }
        r.end()?;
        if flags & !0x3F != 0 {
            return Err(WireError::Reserved);
        }
        let n = usize::from(count);
        if !(1..=MAX_VIEWERS).contains(&max_viewers) || n > INTERFACES {
            return Err(WireError::Range);
        }
        let (used, unused) = interfaces.split_at(n);
        if !used.iter().all(ifname_ok) || !unused.iter().all(|x| x.iter().all(|&b| b == 0)) {
            return Err(WireError::Range);
        }
        Ok(Self {
            max_viewers,
            multicast: flags & 1 != 0,
            dscp: flags & 2 != 0,
            super_blocked: flags & 4 != 0,
            software_encoder_only: flags & 8 != 0,
            sharing: flags & 16 != 0,
            unattended: flags & 32 != 0,
            interfaces,
            interface_count: count,
        })
    }

    /// The 136 bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; SETTINGS_LEN] {
        let mut out = [0u8; SETTINGS_LEN];
        let mut w = Writer::new(&mut out);
        w.u8(self.max_viewers);
        w.u8(u8::from(self.multicast)
            | (u8::from(self.dscp) << 1)
            | (u8::from(self.super_blocked) << 2)
            | (u8::from(self.software_encoder_only) << 3)
            | (u8::from(self.sharing) << 4)
            | (u8::from(self.unattended) << 5));
        w.u8(self.interface_count);
        w.zeros(5);
        for i in &self.interfaces {
            w.bytes(i);
        }
        debug_assert!(w.done());
        out
    }
}

/// An image, checked, read in place (section 6.4).
pub struct Image<'a> {
    bytes: &'a [u8],
    pairs: usize,
    settings: Settings,
}

/// One pair of an image: the opaque WFAS v3 record and the WFSS record.
pub struct ImagePair<'a> {
    /// The WFAS v3 pair record, for `wfas3_pair_import`.
    pub wfas: &'a [u8; WFAS_PAIR_LEN],
    /// The WFSS pair record.
    pub wfss: PairRecord,
}

/// The two records of one pair of an image, in place.
fn split_pair(chunk: &[u8]) -> Result<(&[u8; WFAS_PAIR_LEN], &[u8; PAIR_LEN]), WireError> {
    let (v3_record, rest) = chunk
        .split_first_chunk::<WFAS_PAIR_LEN>()
        .ok_or(WireError::Length)?;
    let own_record: &[u8; PAIR_LEN] = rest.try_into().map_err(|_| WireError::Length)?;
    Ok((v3_record, own_record))
}

impl<'a> Image<'a> {
    /// Check an image: exact length for its number of pairs, settings and
    /// every WFSS pair record valid, pairs in strictly ascending order of
    /// the peer static public key (big-endian), so one state has one image.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, WireError> {
        let mut r = Reader::new(bytes);
        // The WFAS v3 device record holds the entry key: skipped, not copied.
        r.skip(DEVICE_RECORD_LEN)?;
        let settings = Settings::parse(&r.arr::<SETTINGS_LEN>()?)?;
        let p = usize::from(r.u8()?);
        if image_len(p) != Some(bytes.len()) {
            return Err(WireError::Length);
        }
        let mut prev: Option<[u8; 32]> = None;
        for _ in 0..p {
            let (_, own_record) = split_pair(r.slice(IMAGE_PAIR_LEN)?)?;
            let rec = PairRecord::parse(own_record)?;
            if prev.is_some_and(|q| q >= rec.peer_pub) {
                return Err(WireError::Order);
            }
            prev = Some(rec.peer_pub);
        }
        r.end()?;
        Ok(Self {
            bytes,
            pairs: p,
            settings,
        })
    }

    /// The WFAS v3 device record.
    pub fn device_record(&self) -> Result<&'a [u8; DEVICE_RECORD_LEN], WireError> {
        self.bytes
            .first_chunk::<DEVICE_RECORD_LEN>()
            .ok_or(WireError::Length)
    }

    /// The settings.
    #[must_use]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }

    /// Number of pairs.
    #[must_use]
    pub fn pair_count(&self) -> usize {
        self.pairs
    }

    /// Pair `i`, 0 to `pair_count() - 1`.
    pub fn pair(&self, i: usize) -> Result<ImagePair<'a>, WireError> {
        if i >= self.pairs {
            return Err(WireError::Range);
        }
        let off = i
            .checked_mul(IMAGE_PAIR_LEN)
            .and_then(|x| x.checked_add(IMAGE_HEAD_LEN))
            .ok_or(WireError::Length)?;
        let end = off.checked_add(IMAGE_PAIR_LEN).ok_or(WireError::Length)?;
        let chunk = self.bytes.get(off..end).ok_or(WireError::Length)?;
        let (v3_record, own_record) = split_pair(chunk)?;
        Ok(ImagePair {
            wfas: v3_record,
            wfss: PairRecord::parse(own_record)?,
        })
    }
}

/// Write an image into `out`, which must be exactly `image_len(pairs.len())`
/// bytes. The pairs must be in strictly ascending order of their peer
/// static public key; otherwise nothing valid is written and the result is
/// `WireError::Order`. On any error `out` is all zero. The records are
/// written in place, without copies; erasing `out` is the caller's task.
pub fn write_image(
    out: &mut [u8],
    device: &[u8; DEVICE_RECORD_LEN],
    settings: &Settings,
    pairs: &[(&[u8; WFAS_PAIR_LEN], &PairRecord)],
) -> Result<(), WireError> {
    if image_len(pairs.len()) != Some(out.len()) {
        out.zeroize();
        return Err(WireError::Length);
    }
    for win in pairs.windows(2) {
        if let [(_, a), (_, b)] = win
            && a.peer_pub >= b.peer_pub
        {
            out.zeroize();
            return Err(WireError::Order);
        }
    }
    let Ok(count) = u8::try_from(pairs.len()) else {
        out.zeroize();
        return Err(WireError::Length);
    };
    let mut w = Writer::new(out);
    w.bytes(device);
    w.bytes(&settings.to_bytes());
    w.u8(count);
    for (v3_record, rec) in pairs {
        w.bytes(*v3_record);
        rec.write(&mut w);
    }
    if w.done() {
        Ok(())
    } else {
        out.zeroize();
        Err(WireError::Length)
    }
}

/// The header of the archive file (section 6.3), also its associated data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArchiveHeader {
    /// Salt, random, new for every write.
    pub salt: [u8; 32],
    /// Length of the image.
    pub image_len: u32,
}

/// The parts of an archive file.
pub struct ArchiveFile<'a> {
    /// The header.
    pub header: ArchiveHeader,
    /// The 52 bytes of the header, the associated data of the encryption.
    pub aad: &'a [u8; ARCHIVE_HEADER_LEN],
    /// The ciphertext of the image.
    pub ciphertext: &'a [u8],
    /// The tag.
    pub tag: &'a [u8; ARCHIVE_TAG_LEN],
}

fn image_len_ok(n: usize) -> bool {
    n.checked_sub(IMAGE_HEAD_LEN)
        .is_some_and(|x| x % IMAGE_PAIR_LEN == 0 && x / IMAGE_PAIR_LEN <= MAX_PAIRS)
}

impl ArchiveHeader {
    /// Split an archive file and check its header: length exactly 52 + n +
    /// 16 with n the length of an image, magic, version, reserved zero.
    pub fn split(file: &[u8]) -> Result<ArchiveFile<'_>, WireError> {
        let (aad, rest) = file
            .split_first_chunk::<ARCHIVE_HEADER_LEN>()
            .ok_or(WireError::Length)?;
        let mut r = Reader::new(aad);
        if r.arr::<8>()? != ARCHIVE_MAGIC || r.u8()? != ARCHIVE_VERSION {
            return Err(WireError::Header);
        }
        r.zeros(7)?;
        let salt: [u8; 32] = r.arr()?;
        let n = r.u32()?;
        r.end()?;
        let nl = usize::try_from(n).map_err(|_| WireError::Length)?;
        if !image_len_ok(nl) {
            return Err(WireError::Length);
        }
        let (ciphertext, tail) = rest.split_at_checked(nl).ok_or(WireError::Length)?;
        let tag: &[u8; ARCHIVE_TAG_LEN] = tail.try_into().map_err(|_| WireError::Length)?;
        Ok(ArchiveFile {
            header: ArchiveHeader { salt, image_len: n },
            aad,
            ciphertext,
            tag,
        })
    }

    /// The 52 bytes of the header.
    pub fn to_bytes(&self) -> Result<[u8; ARCHIVE_HEADER_LEN], WireError> {
        let nl = usize::try_from(self.image_len).map_err(|_| WireError::Length)?;
        if !image_len_ok(nl) {
            return Err(WireError::Length);
        }
        let mut out = [0u8; ARCHIVE_HEADER_LEN];
        let mut w = Writer::new(&mut out);
        w.bytes(&ARCHIVE_MAGIC);
        w.u8(ARCHIVE_VERSION);
        w.zeros(7);
        w.bytes(&self.salt);
        w.u32(self.image_len);
        if w.done() {
            Ok(out)
        } else {
            Err(WireError::Length)
        }
    }
}

/// `archive.key` (Android, section 6.2): the archive key wrapped by the
/// Keystore.
pub struct KeyFile {
    /// The GCM IV the Keystore chose.
    pub iv: [u8; 12],
    /// The wrapped key.
    pub ciphertext: [u8; 32],
    /// The GCM tag.
    pub tag: [u8; 16],
}

impl KeyFile {
    /// Parse the 68 bytes.
    pub fn parse(b: &[u8; KEY_FILE_LEN]) -> Result<Self, WireError> {
        let mut r = Reader::new(b);
        if r.arr::<8>()? != KEY_FILE_MAGIC {
            return Err(WireError::Header);
        }
        let k = Self {
            iv: r.arr()?,
            ciphertext: r.arr()?,
            tag: r.arr()?,
        };
        r.end()?;
        Ok(k)
    }

    /// The 68 bytes.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; KEY_FILE_LEN] {
        let mut out = [0u8; KEY_FILE_LEN];
        let mut w = Writer::new(&mut out);
        w.bytes(&KEY_FILE_MAGIC);
        w.bytes(&self.iv);
        w.bytes(&self.ciphertext);
        w.bytes(&self.tag);
        debug_assert!(w.done());
        out
    }
}
