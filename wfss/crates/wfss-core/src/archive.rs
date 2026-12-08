// The archive file and the records around it (sections 6.1 to 6.5 of the
// specification): the file sealed with the key of one write, its
// reading in the order of section 6.3, the name of the temporary file of a
// write, the local name cleaned as WFAS v3 13.2, the WFSS record of a new
// pair and the pair code. The writer (crate::writer) uses them; the
// application uses `open` at start and `pair_code` to show a pair.
//
// K_arch never stays here: every function takes it by reference from the
// caller, which keeps it in locked memory (section 6.2). Every key and image
// made here is erased before return or when dropped.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The archive file of section 6.3.

use alloc::vec;
use alloc::vec::Vec;

use wfas3_sys::Device;
use wfas3_sys::consts::NAME_TEXT_LEN;
use wfas3_sys::tp;
use wfss_wire::WireError;
use wfss_wire::chain::ChainRecord;
use wfss_wire::store::{
    ARCHIVE_HEADER_LEN, ARCHIVE_TAG_LEN, ArchiveHeader, Image, PairRecord, Permissions,
};

use crate::Error;
use crate::consts::{LABEL_ARCHIVE, LABEL_PAIR_CODE};
use crate::crypto::{open as aead_open, seal as aead_seal, sha256};
use crate::keys::{PairInfo, psk0};
use crate::secret::{Secret, SecretBytes};

/// The name of the temporary file of a write: `archive.tmp.` and 16
/// lower-case hexadecimal digits (section 6.1).
pub const TMP_PREFIX: &[u8] = b"archive.tmp.";
/// Its length in bytes.
pub const TMP_NAME_LEN: usize = 28;
/// The length of the label of `K_w`.
const LABEL_ARCHIVE_LEN: usize = 13;

/// `K_w = HKDF-Expand(PRK = K_arch, info = "wfss1 archive" || salt, 32)`.
fn write_key(k_arch: &[u8; 32], salt: &[u8; 32]) -> Result<Secret<32>, Error> {
    let mut info = [0u8; LABEL_ARCHIVE_LEN + 32];
    let (label, tail) = info.split_at_mut(LABEL_ARCHIVE_LEN);
    label.copy_from_slice(LABEL_ARCHIVE);
    tail.copy_from_slice(salt);
    let mut k = Secret::<32>::zero();
    tp::hkdf_expand(k_arch, &info, k.expose_mut())?;
    Ok(k)
}

/// The archive file of `image` with `salt`: header, then
/// `Seal(K_w, 0, header, image)`. The image is checked first: a file that
/// a reader would refuse is never made.
pub fn seal(k_arch: &[u8; 32], salt: &[u8; 32], image: &[u8]) -> Result<Vec<u8>, Error> {
    Image::parse(image)?;
    let image_len = u32::try_from(image.len()).map_err(|_| Error::State)?;
    let header = ArchiveHeader {
        salt: *salt,
        image_len,
    }
    .to_bytes()?;
    let total = image
        .len()
        .checked_add(ARCHIVE_HEADER_LEN + ARCHIVE_TAG_LEN)
        .ok_or(Error::State)?;
    let mut file = vec![0u8; total];
    let (head, body) = file.split_at_mut(ARCHIVE_HEADER_LEN);
    head.copy_from_slice(&header);
    let k = write_key(k_arch, salt)?;
    aead_seal(k.expose(), 0, &header, image, body)?;
    Ok(file)
}

/// Read an archive file in the order of section 6.3: the length (52 + n +
/// 16 with n the length of an image), the magic, the version and the
/// reserved bytes, the tag, then the image. The image, erased when dropped;
/// any failure means the archive cannot be read, and the application stops
/// (it never starts with an empty archive in its place).
pub fn open(k_arch: &[u8; 32], file: &[u8]) -> Result<SecretBytes, Error> {
    let parts = ArchiveHeader::split(file)?;
    let sealed = file.get(ARCHIVE_HEADER_LEN..).ok_or(Error::State)?;
    let k = write_key(k_arch, &parts.header.salt)?;
    let mut image = SecretBytes::zero(parts.ciphertext.len());
    aead_open(k.expose(), 0, parts.aad, sealed, image.expose_mut())?;
    Image::parse(image.expose())?;
    Ok(image)
}

/// The name of the temporary file of a write from 8 random bytes.
#[must_use]
pub fn tmp_name(random: &[u8; 8]) -> [u8; TMP_NAME_LEN] {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = [0u8; TMP_NAME_LEN];
    let (prefix, digits) = out.split_at_mut(TMP_PREFIX.len());
    prefix.copy_from_slice(TMP_PREFIX);
    for (pair, b) in digits.chunks_exact_mut(2).zip(random) {
        if let [hi, lo] = pair {
            *hi = HEX.get(usize::from(b >> 4)).copied().unwrap_or(b'0');
            *lo = HEX.get(usize::from(b & 0x0F)).copied().unwrap_or(b'0');
        }
    }
    out
}

/// A name cleaned as WFAS v3 13.2 (`wfas3_name_clean`: invalid UTF-8
/// becomes '?', control, format and direction characters are removed), zero
/// padded to 32 bytes: the local name of a pair record (section 6.5).
#[must_use]
pub fn clean_name(raw: &[u8; 32]) -> [u8; 32] {
    let mut text = [0u8; NAME_TEXT_LEN];
    wfas3_sys::name_clean(raw, &mut text);
    let end = text.iter().position(|&b| b == 0).unwrap_or(32).min(32);
    let mut out = [0u8; 32];
    if let (Some(dst), Some(src)) = (out.get_mut(..end), text.get(..end)) {
        dst.copy_from_slice(src);
    }
    out
}

/// The WFSS record of a pair the library has and the archive has not
/// (section 6.5): both chains with cur = psk0 of their direction and every
/// other field zero. `declared` is the name the peer declared at a pairing
/// made by this application (`WFAS3_EV_PAIRED`): it is proposed as the local
/// name, cleaned, and the permissions start at "ask every time" with a
/// limit of 30 minutes (`Permissions::PAIRED`); `None` is a pair found
/// without WFSS, which starts with "never" for both (`Permissions::NONE`).
/// Nothing is ever inherited from a pair replaced or removed before. A
/// guest pair is never written: refused.
pub fn new_pair(dev: &Device, pair: u32, declared: Option<&[u8; 32]>) -> Result<PairRecord, Error> {
    let info = PairInfo::read(dev, pair)?;
    if info.guest {
        return Err(Error::State);
    }
    let opens = ChainRecord::new(psk0(dev, pair, &info.opens())?.expose())?;
    let answers = ChainRecord::new(psk0(dev, pair, &info.answers())?.expose())?;
    let (name, perms) = match declared {
        Some(raw) => (clean_name(raw), Permissions::PAIRED),
        None => ([0u8; 32], Permissions::NONE),
    };
    Ok(PairRecord {
        peer_pub: info.peer,
        name,
        opens,
        answers,
        screen: perms.screen,
        control: perms.control,
        limit: perms.limit,
        while_used: perms.while_used,
    })
}

/// The pair code (section 6.5): the first 4 bytes of SHA-256(`wfss1 pair
/// code` || low || high), with low and high the two static public keys of
/// the pair in ascending order, as "3F9A-07C2". Both devices of a pair show
/// the same code.
pub fn pair_code(a: &[u8; 32], b: &[u8; 32]) -> Result<[u8; 9], Error> {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    if a == b {
        return Err(Error::Format(WireError::Range));
    }
    let (low, high) = if a < b { (a, b) } else { (b, a) };
    let h = sha256(&[LABEL_PAIR_CODE, low, high])?;
    let mut out = [b'-'; 9];
    let (first, rest) = out.split_at_mut(4);
    let (_, second) = rest.split_at_mut(1);
    let digits = first.iter_mut().chain(second.iter_mut());
    let nibbles = h.iter().take(4).flat_map(|&x| [x >> 4, x & 0x0F]);
    for (d, n) in digits.zip(nibbles) {
        *d = HEX.get(usize::from(n)).copied().unwrap_or(b'0');
    }
    Ok(out)
}
