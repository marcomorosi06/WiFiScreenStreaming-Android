// The records of the control channel (section 18.1 of the
// specification): 256 bytes, 240 of ciphertext and 16 of tag, sealed with
// ChaCha20-Poly1305 under the key of the direction, the nonce `00 00 00 00`
// || the counter as u64 big-endian, and no associated data. The counter
// starts at 0 in each direction and again at 0 after every rekey; at 2^60
// records in a direction the session closes. A record that fails its tag
// leaves the counter where it was: the caller closes, or (T during a rekey)
// tries the other key. The key is a Secret and is erased with the channel.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Sealing and opening the records of one direction.

use wfss_wire::ctl::PLAIN_LEN;
use zeroize::Zeroizing;

use crate::Error;
use crate::consts::{RECORD_LEN, RECORD_LIMIT};
use crate::crypto::{open, seal};
use crate::secret::Secret;

/// One direction of the control channel: its key and its counter.
pub struct Channel {
    key: Secret<32>,
    n: u64,
}

impl Channel {
    /// A direction with this key, counter 0.
    #[must_use]
    pub fn new(key: &[u8; 32]) -> Self {
        Self {
            key: Secret::new(*key),
            n: 0,
        }
    }

    /// The records sealed or opened so far.
    #[must_use]
    pub fn count(&self) -> u64 {
        self.n
    }

    /// Seal the next record. At 2^60 records: [`Error::Exhausted`].
    pub fn seal(&mut self, pt: &[u8; PLAIN_LEN]) -> Result<[u8; RECORD_LEN], Error> {
        if self.n >= RECORD_LIMIT {
            return Err(Error::Exhausted);
        }
        let mut out = [0u8; RECORD_LEN];
        seal(self.key.expose(), self.n, &[], pt, &mut out)?;
        self.n = self.n.checked_add(1).ok_or(Error::Exhausted)?;
        Ok(out)
    }

    /// Open the next record: the plaintext, and the counter moves on; a
    /// wrong tag is [`Error::Auth`] and the counter stays.
    pub fn open(&mut self, rec: &[u8; RECORD_LEN]) -> Result<Zeroizing<[u8; PLAIN_LEN]>, Error> {
        if self.n >= RECORD_LIMIT {
            return Err(Error::Exhausted);
        }
        let mut pt = Zeroizing::new([0u8; PLAIN_LEN]);
        open(self.key.expose(), self.n, &[], rec, pt.as_mut_slice())?;
        self.n = self.n.checked_add(1).ok_or(Error::Exhausted)?;
        Ok(pt)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "test code")]
mod tests {
    use super::Channel;
    use crate::Error;

    #[test]
    fn counters_order_and_tags() {
        let key = [7u8; 32];
        let mut tx = Channel::new(&key);
        let mut rx = Channel::new(&key);
        let a = tx.seal(&[1; 240]).unwrap();
        let b = tx.seal(&[2; 240]).unwrap();
        // Out of order: the tag fails and the counter stays.
        assert_eq!(rx.open(&b).err(), Some(Error::Auth));
        assert_eq!(rx.count(), 0);
        assert_eq!(*rx.open(&a).unwrap(), [1; 240]);
        // Repeated: fails.
        assert_eq!(rx.open(&a).err(), Some(Error::Auth));
        assert_eq!(*rx.open(&b).unwrap(), [2; 240]);
        // One bit of the tag.
        let mut c = tx.seal(&[3; 240]).unwrap();
        c[255] ^= 1;
        assert_eq!(rx.open(&c).err(), Some(Error::Auth));
        // The same plaintext twice gives two records.
        assert_ne!(tx.seal(&[0; 240]).unwrap(), tx.seal(&[0; 240]).unwrap());
    }

    #[test]
    fn the_limit_closes() {
        let mut tx = Channel::new(&[1; 32]);
        tx.n = crate::consts::RECORD_LIMIT - 1;
        assert!(tx.seal(&[0; 240]).is_ok());
        assert_eq!(tx.seal(&[0; 240]).err(), Some(Error::Exhausted));
    }

    #[test]
    fn the_nonce_is_the_counter_big_endian() {
        // The record with counter 1 is ChaCha20-Poly1305 with the nonce
        // 00000000 0000000000000001 and no associated data.
        let key = [9u8; 32];
        let mut tx = Channel::new(&key);
        let _ = tx.seal(&[0; 240]).unwrap();
        let rec = tx.seal(&[5; 240]).unwrap();
        let mut nonce = [0u8; 12];
        nonce[11] = 1;
        let mut ct = [0u8; 240];
        let mut tag = [0u8; 16];
        wfas3_sys::tp::aead_seal(&key, &nonce, &[], &[5; 240], &mut ct, &mut tag).unwrap();
        assert_eq!(rec[..240], ct);
        assert_eq!(rec[240..], tag);
    }
}
