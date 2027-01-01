//! Which addresses a paired computer could have on the networks this one is on.
//! Used when discovery is blocked, as it often is by a firewall.

use std::net::Ipv4Addr;

use if_addrs::{IfAddr, get_if_addrs};

/// Only the closest 254 addresses are tried, even on a larger network.
const SMALLEST_PREFIX: u8 = 24;

/// This computer's private addresses, with the length of each network's prefix.
pub(crate) fn networks() -> Vec<(Ipv4Addr, u8)> {
    let mut networks: Vec<_> = get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|interface| match interface.addr {
            IfAddr::V4(v4) if v4.ip.is_private() => Some((v4.ip, v4.prefixlen)),
            _ => None,
        })
        .collect();
    networks.sort();
    networks
}

/// Every other address on these networks.
pub(crate) fn hosts(networks: &[(Ipv4Addr, u8)]) -> Vec<Ipv4Addr> {
    let mut hosts: Vec<_> = networks
        .iter()
        // The last two sizes have no room for others, as on most VPNs.
        .filter(|(_, prefix)| *prefix <= 30)
        .flat_map(|(own, prefix)| {
            let others = u32::MAX >> (*prefix).max(SMALLEST_PREFIX);
            let first = own.to_bits() & !others;
            // Without the network's own address and the one for everybody.
            (first + 1..first + others).map(Ipv4Addr::from_bits)
        })
        .filter(|host| networks.iter().all(|(own, _)| own != host))
        .collect();
    hosts.sort();
    hosts.dedup();
    hosts
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> Ipv4Addr {
        text.parse().unwrap()
    }

    #[test]
    fn tries_the_same_network_only() {
        // Home Wi-Fi, listed twice as with a cable and Wi-Fi together.
        let home = hosts(&[(ip("192.168.1.7"), 24), (ip("192.168.1.9"), 24)]);
        assert_eq!(home.len(), 252);
        assert_eq!(home[0], ip("192.168.1.1"));
        assert_eq!(home[251], ip("192.168.1.254"));
        assert!(!home.contains(&ip("192.168.1.7")) && !home.contains(&ip("192.168.1.9")));

        // An iPhone hotspot has 14 addresses.
        let hotspot = hosts(&[(ip("172.20.10.3"), 28)]);
        assert_eq!(hotspot.len(), 13);
        assert_eq!(hotspot[12], ip("172.20.10.14"));

        // A large office network is cut down to the closest part.
        let office = hosts(&[(ip("10.1.2.3"), 8)]);
        assert_eq!(office.len(), 253);
        assert_eq!(office[252], ip("10.1.2.254"));

        assert!(hosts(&[(ip("10.8.0.2"), 32), (ip("10.8.0.4"), 31)]).is_empty());
        assert!(hosts(&[]).is_empty());
    }
}
