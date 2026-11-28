//! VPN kill switch: watch one network interface and keep torrents paused while it is down.
//!
//! librqbit 8.1 can't bind its sockets to an interface (the peer listener and DHT use
//! `0.0.0.0`), so this doesn't force traffic through the VPN. It watches the chosen
//! interface and pauses every torrent the moment it goes away, then resumes the ones it
//! paused when it is back. New streams and downloads are refused while it is down.

use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::net::IpAddr;
use std::sync::{Mutex, RwLock};

/// A network interface the kill switch can watch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetInterface {
    /// OS name (Windows: the adapter's friendly name, e.g. `"WireGuard Tunnel"`).
    pub name: String,
    /// Routable addresses on it (no loopback / link-local).
    pub addresses: Vec<String>,
    /// The OS reports it operational and it has a routable address.
    pub is_up: bool,
}

/// Kill switch state for the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KillSwitchStatus {
    /// Watched interface, `None` when the kill switch is off.
    pub interface: Option<String>,
    /// The interface is down and torrents are being held paused.
    pub tripped: bool,
}

fn routable(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => !(v4.is_loopback() || v4.is_link_local() || v4.is_unspecified()),
        IpAddr::V6(v6) => {
            !(v6.is_loopback() || v6.is_unspecified() || (v6.segments()[0] & 0xffc0) == 0xfe80)
        }
    }
}

/// Groups raw `(name, ip, oper_up)` rows into one entry per interface, sorted by name.
/// Loopback-only interfaces are dropped.
pub(crate) fn group_interfaces(
    rows: impl IntoIterator<Item = (String, IpAddr, bool)>,
) -> Vec<NetInterface> {
    let mut out: Vec<NetInterface> = Vec::new();
    for (name, ip, oper_up) in rows {
        if ip.is_loopback() {
            continue;
        }
        let idx = match out.iter().position(|i| i.name == name) {
            Some(i) => i,
            None => {
                out.push(NetInterface {
                    name: name.clone(),
                    addresses: Vec::new(),
                    is_up: false,
                });
                out.len() - 1
            }
        };
        let entry = &mut out[idx];
        if routable(ip) {
            entry.addresses.push(ip.to_string());
            entry.is_up |= oper_up;
        }
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

/// Lists this machine's network interfaces (for the kill switch picker).
pub fn list_network_interfaces() -> Vec<NetInterface> {
    match if_addrs::get_if_addrs() {
        Ok(list) => group_interfaces(list.into_iter().map(|i| {
            let up = i.is_oper_up();
            let ip = i.ip();
            (i.name, ip, up)
        })),
        Err(e) => {
            tracing::warn!(error = %e, "couldn't list network interfaces");
            Vec::new()
        }
    }
}

/// True when `name` (case-insensitive) is present, up and has a routable address.
pub(crate) fn interface_online(ifaces: &[NetInterface], name: &str) -> bool {
    ifaces
        .iter()
        .any(|i| i.name.eq_ignore_ascii_case(name) && i.is_up && !i.addresses.is_empty())
}

/// Kill switch configuration and the torrents it paused.
#[derive(Debug, Default)]
pub(crate) struct KillSwitch {
    interface: RwLock<Option<String>>,
    tripped: std::sync::atomic::AtomicBool,
    paused: Mutex<HashSet<usize>>,
}

impl KillSwitch {
    pub(crate) fn set_interface(&self, interface: Option<String>) {
        let clean = interface
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty());
        if let Ok(mut g) = self.interface.write() {
            *g = clean;
        }
    }

    pub(crate) fn interface(&self) -> Option<String> {
        self.interface.read().ok().and_then(|g| g.clone())
    }

    pub(crate) fn is_tripped(&self) -> bool {
        self.tripped.load(std::sync::atomic::Ordering::SeqCst)
    }

    pub(crate) fn set_tripped(&self, v: bool) {
        self.tripped.store(v, std::sync::atomic::Ordering::SeqCst);
    }

    /// Checks the interface right now. `Err(name)` when it is configured and down.
    pub(crate) fn check_now(&self) -> Result<(), String> {
        match self.interface() {
            Some(name) if !interface_online(&list_network_interfaces(), &name) => Err(name),
            _ => Ok(()),
        }
    }

    pub(crate) fn remember_paused(&self, torrent_id: usize) {
        if let Ok(mut g) = self.paused.lock() {
            g.insert(torrent_id);
        }
    }

    /// The user acted on this torrent (paused, stopped, removed): don't auto-resume it.
    pub(crate) fn forget(&self, torrent_id: usize) {
        if let Ok(mut g) = self.paused.lock() {
            g.remove(&torrent_id);
        }
    }

    pub(crate) fn take_paused(&self) -> Vec<usize> {
        self.paused
            .lock()
            .map(|mut g| g.drain().collect())
            .unwrap_or_default()
    }

    pub(crate) fn status(&self) -> KillSwitchStatus {
        KillSwitchStatus {
            interface: self.interface(),
            tripped: self.is_tripped(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{Ipv4Addr, Ipv6Addr};

    fn v4(a: u8, b: u8, c: u8, d: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(a, b, c, d))
    }

    #[test]
    fn groups_addresses_and_ignores_loopback_and_link_local() {
        let rows = vec![
            (
                "Loopback Pseudo-Interface 1".to_owned(),
                v4(127, 0, 0, 1),
                true,
            ),
            ("Ethernet".to_owned(), v4(192, 168, 1, 20), true),
            (
                "Ethernet".to_owned(),
                IpAddr::V6(Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1)),
                true,
            ),
            ("wg0".to_owned(), v4(10, 2, 0, 2), true),
            // Disconnected OpenVPN TAP adapter: APIPA address only.
            ("OpenVPN TAP".to_owned(), v4(169, 254, 3, 4), false),
        ];
        let got = group_interfaces(rows);
        let names: Vec<_> = got.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["Ethernet", "OpenVPN TAP", "wg0"]);
        assert_eq!(got[0].addresses, ["192.168.1.20"]);
        assert!(got[0].is_up);
        assert!(got[1].addresses.is_empty());
        assert!(!got[1].is_up);
    }

    #[test]
    fn online_needs_presence_up_state_and_an_address() {
        let ifaces = group_interfaces(vec![
            ("wg0".to_owned(), v4(10, 2, 0, 2), true),
            ("tun1".to_owned(), v4(10, 8, 0, 6), false),
            ("OpenVPN TAP".to_owned(), v4(169, 254, 3, 4), true),
        ]);
        assert!(interface_online(&ifaces, "wg0"));
        assert!(interface_online(&ifaces, "WG0"));
        assert!(!interface_online(&ifaces, "tun1"));
        assert!(!interface_online(&ifaces, "OpenVPN TAP"));
        assert!(!interface_online(&ifaces, "gone"));
    }

    #[test]
    fn kill_switch_remembers_only_what_it_paused() {
        let ks = KillSwitch::default();
        ks.set_interface(Some("  ".into()));
        assert_eq!(ks.interface(), None);
        assert!(ks.check_now().is_ok());
        ks.set_interface(Some("phoenix-test-iface-that-does-not-exist".into()));
        assert!(ks.check_now().is_err());
        ks.remember_paused(1);
        ks.remember_paused(2);
        ks.forget(2);
        assert_eq!(ks.take_paused(), vec![1]);
        assert!(ks.take_paused().is_empty());
    }
}
