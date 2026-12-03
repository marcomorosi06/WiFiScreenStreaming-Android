// Addresses and sources (sections 7.1, 12.1 and 17.5 of the
// specification): an IPv4 address inside IPv6 is turned into IPv4 before any
// check; only the local ranges are accepted, for the peer and for the local
// address; a peer in 169.254/16 only towards a local 169.254 address; a
// source is one address, and an IPv6 source belongs to its /64 for the
// openings; the 16 bytes that T writes in the Resp and that R compares.
//
// SPDX-License-Identifier: MIT (the WFSS project license, file LICENSE).

//! Addresses, sources and the local ranges.

/// An address, after turning an IPv4 address inside IPv6 into IPv4.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Ip {
    /// IPv4.
    V4([u8; 4]),
    /// IPv6.
    V6([u8; 16]),
}

impl Ip {
    /// An IPv6 address as the kernel gives it: `::ffff:a.b.c.d` becomes
    /// IPv4.
    #[must_use]
    pub fn from_v6(b: [u8; 16]) -> Self {
        if let Some((head, tail)) = b.split_first_chunk::<12>()
            && *head == [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xFF]
            && let Ok(v4) = <[u8; 4]>::try_from(tail)
        {
            return Self::V4(v4);
        }
        Self::V6(b)
    }

    /// 169.254/16.
    #[must_use]
    pub fn is_v4_link_local(&self) -> bool {
        matches!(self, Self::V4([169, 254, _, _]))
    }

    /// In the local ranges of section 7.1: `10/8`, `172.16/12`,
    /// `192.168/16`, `169.254/16`, `127/8`, `fe80::/10`, `fc00::/7` and
    /// `::1`.
    #[must_use]
    pub fn is_local(&self) -> bool {
        match *self {
            Self::V4([a, b, _, _]) => {
                a == 10
                    || (a == 172 && (16..=31).contains(&b))
                    || (a == 192 && b == 168)
                    || (a == 169 && b == 254)
                    || a == 127
            }
            Self::V6(v) => {
                let (a, b) = (
                    v.first().copied().unwrap_or(0),
                    v.get(1).copied().unwrap_or(0),
                );
                let loopback = v == [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1];
                (a == 0xFE && b & 0xC0 == 0x80) || a & 0xFE == 0xFC || loopback
            }
        }
    }

    /// The /64 prefix of an IPv6 address; none for IPv4.
    #[must_use]
    pub fn prefix64(&self) -> Option<[u8; 8]> {
        match self {
            Self::V4(_) => None,
            Self::V6(v) => v.first_chunk::<8>().copied(),
        }
    }

    /// The 16 bytes of the Resp: IPv4 in the last 4 bytes with the
    /// first 12 zero; IPv6 as it is, without a scope.
    #[must_use]
    pub fn to_resp(&self) -> [u8; 16] {
        match self {
            Self::V4([a, b, c, d]) => [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, *a, *b, *c, *d],
            Self::V6(v) => *v,
        }
    }
}

/// T accepts a connection from `peer` arrived at `local` (sections 7.1 and
/// 12.1): both local, and a peer in 169.254/16 only towards a local
/// 169.254 address. The interface check is the caller's.
#[must_use]
pub fn accept(peer: Ip, local: Ip) -> bool {
    peer.is_local() && local.is_local() && (!peer.is_v4_link_local() || local.is_v4_link_local())
}

/// R: the address and port that T wrote in the Resp are those towards
/// which R opened the connection.
#[must_use]
pub fn same_as_seen(opened: Ip, port: u16, resp_addr: &[u8; 16], resp_port: u16) -> bool {
    opened.to_resp() == *resp_addr && port == resp_port
}

#[cfg(test)]
mod tests {
    use super::{Ip, accept, same_as_seen};

    #[test]
    fn ranges_and_rules() {
        let v4 = |a, b, c, d| Ip::V4([a, b, c, d]);
        for ip in [
            v4(10, 1, 2, 3),
            v4(172, 16, 0, 1),
            v4(172, 31, 255, 1),
            v4(192, 168, 1, 1),
            v4(169, 254, 3, 4),
            v4(127, 0, 0, 1),
        ] {
            assert!(ip.is_local(), "{ip:?}");
        }
        for ip in [
            v4(172, 15, 0, 1),
            v4(172, 32, 0, 1),
            v4(8, 8, 8, 8),
            v4(192, 169, 0, 1),
            v4(0, 0, 0, 1),
        ] {
            assert!(!ip.is_local(), "{ip:?}");
        }
        let mut ll = [0u8; 16];
        ll[0] = 0xFE;
        ll[1] = 0x80;
        assert!(Ip::V6(ll).is_local());
        ll[1] = 0xC0; // fec0:: is not fe80::/10
        assert!(!Ip::V6(ll).is_local());
        let mut ula = [0u8; 16];
        ula[0] = 0xFD;
        assert!(Ip::V6(ula).is_local());
        let mut one = [0u8; 16];
        one[15] = 1;
        assert!(Ip::V6(one).is_local());
        let mut global = [0u8; 16];
        global[0] = 0x20;
        assert!(!Ip::V6(global).is_local());
        // IPv4 inside IPv6 becomes IPv4.
        let mapped = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xFF, 0xFF, 192, 168, 0, 7];
        assert_eq!(Ip::from_v6(mapped), v4(192, 168, 0, 7));
        // 169.254 only towards 169.254.
        assert!(accept(v4(169, 254, 1, 1), v4(169, 254, 9, 9)));
        assert!(!accept(v4(169, 254, 1, 1), v4(192, 168, 1, 2)));
        assert!(accept(v4(192, 168, 1, 1), v4(169, 254, 9, 9)));
        assert!(!accept(v4(8, 8, 8, 8), v4(192, 168, 1, 2)));
        // The bytes of the Resp.
        assert_eq!(
            v4(10, 0, 0, 2).to_resp(),
            [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 10, 0, 0, 2]
        );
        assert!(same_as_seen(
            v4(10, 0, 0, 2),
            14114,
            &v4(10, 0, 0, 2).to_resp(),
            14114
        ));
        assert!(!same_as_seen(
            v4(10, 0, 0, 2),
            14114,
            &v4(10, 0, 0, 3).to_resp(),
            14114
        ));
        assert!(!same_as_seen(
            v4(10, 0, 0, 2),
            14114,
            &v4(10, 0, 0, 2).to_resp(),
            14115
        ));
        assert_eq!(Ip::V6(ula).prefix64(), Some([0xFD, 0, 0, 0, 0, 0, 0, 0]));
        assert_eq!(v4(10, 0, 0, 1).prefix64(), None);
    }
}
