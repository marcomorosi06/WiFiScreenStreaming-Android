// The group of T (section 27 of the specification): its epochs and
// their keys. A new epoch has a new key
// and, for each viewer that receives it, a new key of the tags of its slot,
// given with GROUP before its use; an epoch waits (`pend`) until
// all the members already in the group have answered GROUP_ACK, or 2 s,
// and then is in use (`cur`), and the older ones waiting are dropped; a
// revocation drops every epoch waiting that the revoked viewer received,
// and nothing goes on the group until an epoch it never had is in
// use (`stopped`), also for a viewer that had already left. A normal exit
// drops the epochs waiting that the viewer received too, and the key in use
// lasts at most 2 s after it (`grace`): if the epoch of the exit is dropped
// in the meantime, by a revocation or another exit, nothing goes on the
// group from the end of those 2 s until a new epoch is in use (section 27.8).
// One counter for the group, below 2^60. The membership of
// each viewer (entry, PATH, exit, losses) is in crate::media_t.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! The epochs and the keys of the group of T.

use alloc::vec::Vec;

use zeroize::Zeroizing;

use wfss_wire::media::{GROUP_LEN, GroupAddr, GroupFrame};

use crate::Error;
use crate::consts::{GROUP_OLD_KEY_MS, GROUP_SWITCH_MS};
use crate::ct::ct_eq;
use crate::datagram::GroupTx;
use crate::rng::Rng;
use crate::secret::Secret;

/// The 100 bytes of a GROUP for the session of a viewer; they hold keys, so
/// they erase themselves and are not shown.
#[derive(Clone)]
pub struct GroupRecord(pub Zeroizing<[u8; GROUP_LEN]>);

impl GroupRecord {
    /// The bytes of the frame.
    #[must_use]
    pub fn bytes(&self) -> &[u8; GROUP_LEN] {
        &self.0
    }
}

impl PartialEq for GroupRecord {
    fn eq(&self, other: &Self) -> bool {
        ct_eq(self.0.as_slice(), other.0.as_slice())
    }
}

impl Eq for GroupRecord {}

impl core::fmt::Debug for GroupRecord {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str("GroupRecord(..)")
    }
}

/// The epoch in use.
pub(crate) struct Cur {
    pub(crate) number: u32,
    pub(crate) dg: u16,
    pub(crate) given: u16,
    tx: GroupTx,
}

/// An epoch waiting.
struct Pend {
    number: u32,
    key: Secret<32>,
    tags: Vec<(u8, Secret<32>)>,
    dg: u16,
    given: u16,
    acked: u16,
    created: u64,
}

/// The group of T.
pub(crate) struct Group {
    pub(crate) id: u32,
    pub(crate) addr: GroupAddr,
    /// The group carries the audio (for all its life).
    pub(crate) audio: bool,
    /// The origins of the instants and of the positions of the group
    /// (section 27.8).
    pub(crate) origin: u64,
    pub(crate) position_origin: u64,
    counter: u64,
    ec: u32,
    pub(crate) cur: Option<Cur>,
    pend: Vec<Pend>,
    stopped: bool,
    /// The end of the 2 s of a normal exit of a viewer that has the key in
    /// use.
    grace: Option<u64>,
    /// When the last epoch was created (the 10 minutes).
    pub(crate) created: u64,
}

/// A recipient of a new epoch: its viewer bit and the slot of its tag.
pub(crate) struct To {
    pub(crate) bit: u16,
    pub(crate) slot: u8,
    pub(crate) index: usize,
}

impl Group {
    pub(crate) fn new(rng: &mut dyn Rng, family: u8, audio: bool, now: u64) -> Result<Self, Error> {
        let mut b = [0u8; 4];
        let id = loop {
            rng.fill(&mut b)?;
            let x = u32::from_be_bytes(b);
            if x != 0 {
                break x;
            }
        };
        let addr = random_addr(rng, family)?;
        let mut o = [0u8; 16];
        rng.fill(&mut o)?;
        let (a, p) = o.split_at(8);
        Ok(Self {
            id,
            addr,
            audio,
            origin: u64::from_be_bytes(a.try_into().map_err(|_| Error::State)?),
            position_origin: u64::from_be_bytes(p.try_into().map_err(|_| Error::State)?),
            counter: 0,
            ec: 0,
            cur: None,
            pend: Vec::new(),
            stopped: false,
            grace: None,
            created: now,
        })
    }

    /// A new epoch for `to`, with Dg `dg`: the GROUP of each recipient.
    pub(crate) fn new_epoch(
        &mut self,
        rng: &mut dyn Rng,
        now: u64,
        to: &[To],
        dg: u16,
    ) -> Result<Vec<(usize, GroupRecord)>, Error> {
        let number = self.ec.checked_add(1).ok_or(Error::Exhausted)?;
        let mut key = Secret::new([0u8; 32]);
        rng.fill(key.expose_mut())?;
        let mut tags = Vec::new();
        let mut out = Vec::new();
        let mut given = 0u16;
        for r in to {
            let mut tag = Secret::new([0u8; 32]);
            rng.fill(tag.expose_mut())?;
            let frame = GroupFrame {
                group: self.id,
                epoch: number,
                next: self.counter,
                key: key.expose(),
                tag_key: tag.expose(),
                slot: r.slot,
                addr: self.addr,
                dg,
            }
            .encode()
            .map_err(|_| Error::State)?;
            out.push((r.index, GroupRecord(frame)));
            tags.push((r.slot, tag));
            given |= r.bit;
        }
        self.ec = number;
        self.created = now;
        self.pend.push(Pend {
            number,
            key,
            tags,
            dg,
            given,
            acked: 0,
            created: now,
        });
        Ok(out)
    }

    /// `GROUP_ACK` of the viewer of `bit`.
    pub(crate) fn ack(&mut self, bit: u16, epoch: u32) {
        for p in &mut self.pend {
            if p.number == epoch && p.given & bit != 0 {
                p.acked |= bit;
            }
        }
    }

    /// A revocation drops every epoch waiting that the revoked
    /// viewer received, and stops the group until an epoch it never had is
    /// in use.
    ///
    /// Whether it dropped or stopped anything.
    pub(crate) fn revoke(&mut self, bit: u16) -> bool {
        let before = self.pend.len();
        self.pend.retain(|p| p.given & bit == 0);
        let stop = self.cur.as_ref().is_some_and(|c| c.given & bit != 0);
        if stop {
            self.stopped = true;
        }
        stop || self.pend.len() != before
    }

    /// A normal exit (27.7): the epochs waiting that the viewer received
    /// are dropped, and the key in use, if it has it, lasts 2 s more at
    /// most.
    pub(crate) fn exit(&mut self, bit: u16, now: u64) {
        self.pend.retain(|p| p.given & bit == 0);
        if self.cur.as_ref().is_some_and(|c| c.given & bit != 0) {
            let end = now.saturating_add(GROUP_OLD_KEY_MS);
            self.grace = Some(self.grace.map_or(end, |g| g.min(end)));
        }
    }

    /// Something can go on the group now.
    pub(crate) fn live(&self, now: u64) -> bool {
        self.cur.is_some() && !self.stopped && self.grace.is_none_or(|e| now < e)
    }

    /// The switch (27.7): to the newest epoch waiting that all the members
    /// already in the group (`inside`) answered, or that waits for 2 s.
    pub(crate) fn switch(&mut self, now: u64, inside: u16) -> Option<u32> {
        let at = self.pend.iter().rposition(|p| {
            p.acked & inside == inside || now >= p.created.saturating_add(GROUP_SWITCH_MS)
        })?;
        let p = self.pend.get(at)?;
        let mut tx = GroupTx::new(self.id, p.number, p.key.expose(), self.counter);
        for (slot, tag) in &p.tags {
            tx.set_slot(*slot, Some(tag.expose())).ok()?;
        }
        let number = p.number;
        self.cur = Some(Cur {
            number,
            dg: p.dg,
            given: p.given,
            tx,
        });
        self.pend.retain(|x| x.number > number);
        // Every epoch waiting after an exit or a revocation was made without
        // that viewer, so the new key is clean.
        self.stopped = false;
        self.grace = None;
        Some(number)
    }

    /// When the oldest epoch waiting reaches its 2 s.
    pub(crate) fn deadline(&self) -> Option<u64> {
        self.pend
            .iter()
            .map(|p| p.created.saturating_add(GROUP_SWITCH_MS))
            .min()
    }

    /// Seal a plaintext of the epoch in use: the whole datagram of the
    /// group.
    pub(crate) fn seal(&mut self, pt: &[u8], rng: &mut dyn Rng) -> Option<Vec<u8>> {
        let c = self.cur.as_mut()?;
        let mut dg = alloc::vec![0u8; pt.len() + wfss_wire::media::GROUP_HEADER_LEN + 16 + 128];
        c.tx.seal(pt, rng, &mut dg).ok()?;
        self.counter = c.tx.next();
        Some(dg)
    }
}

/// A random address of section 27.4: 239.255.0.0 to 239.255.254.255, or
/// `ff12::` with the low 32 bits from `8000:0000` to `ffff:ffff`.
fn random_addr(rng: &mut dyn Rng, family: u8) -> Result<GroupAddr, Error> {
    if family == 6 {
        let mut a = [0u8; 16];
        a[0] = 0xFF;
        a[1] = 0x12;
        let low = a.get_mut(12..).ok_or(Error::State)?;
        rng.fill(low)?;
        a[12] |= 0x80;
        Ok(GroupAddr::V6(a))
    } else {
        // The third byte uniform in 0 to 254, the fourth in 0 to 255.
        let third = u8::try_from(crate::rng::below(rng, 255)?).map_err(|_| Error::State)?;
        let mut fourth = [0u8; 1];
        rng.fill(&mut fourth)?;
        Ok(GroupAddr::V4([239, 255, third, fourth[0]]))
    }
}
