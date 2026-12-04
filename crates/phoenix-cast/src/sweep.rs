//! Discovery without multicast: unicast queries to every address of the local /24.
//!
//! iOS apps may not send multicast without an entitlement Apple grants on request, and
//! some routers and Wi-Fi drivers drop multicast. Devices still answer unicast:
//! DLNA renderers a unicast `M-SEARCH` on port 1900 (UPnP 1.1), Chromecasts a unicast
//! mDNS query on port 5353 (RFC 6762 §6.7, "legacy unicast"), replying to the sender.

use crate::{CastDevice, CastDeviceKind, dlna::is_safe_lan_ip};
use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::time::Duration;
use tokio::net::UdpSocket;

/// DNS-SD service Chromecasts announce.
const GOOGLECAST: &str = "_googlecast._tcp.local";
/// Cast v2 port when a reply has no SRV record.
const DEFAULT_CAST_PORT: u16 = 8009;
const TYPE_PTR: u16 = 12;
const TYPE_TXT: u16 = 16;
const TYPE_SRV: u16 = 33;

/// This machine's private IPv4 address (the interface of the default route).
pub(crate) fn local_ipv4() -> Option<Ipv4Addr> {
    let sock = std::net::UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    // No packet is sent: connect only picks the outgoing interface.
    sock.connect(("10.255.255.255", 9)).ok()?;
    match sock.local_addr().ok()?.ip() {
        IpAddr::V4(v4) if is_safe_lan_ip(IpAddr::V4(v4)) => Some(v4),
        _ => None,
    }
}

/// The other addresses of `own`'s /24 (home networks almost always are one).
pub(crate) fn subnet_hosts(own: Ipv4Addr) -> Vec<Ipv4Addr> {
    let [a, b, c, _] = own.octets();
    (1..=254u8)
        .map(|d| Ipv4Addr::new(a, b, c, d))
        .filter(|ip| *ip != own)
        .collect()
}

/// Sends `payload(host)` to `port` on every host of the local /24, spaced out a little
/// so a busy Wi-Fi link doesn't drop the burst.
pub(crate) async fn send_to_subnet(
    socket: &UdpSocket,
    port: u16,
    payload: impl Fn(Ipv4Addr) -> Vec<u8>,
) {
    let Some(own) = local_ipv4() else {
        return;
    };
    for (i, ip) in subnet_hosts(own).into_iter().enumerate() {
        let _ = socket
            .send_to(&payload(ip), SocketAddr::from((ip, port)))
            .await;
        if i % 32 == 31 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

/// A unicast `M-SEARCH` for `st` (UPnP 1.1: HOST names the target, no MX).
pub(crate) fn unicast_msearch(host: Ipv4Addr, st: &str) -> Vec<u8> {
    format!(
        "M-SEARCH * HTTP/1.1\r\n\
         HOST: {host}:1900\r\n\
         MAN: \"ssdp:discover\"\r\n\
         ST: {st}\r\n\r\n"
    )
    .into_bytes()
}

/// A DNS query for the PTR records of `_googlecast._tcp.local`.
pub(crate) fn googlecast_query() -> Vec<u8> {
    let mut q = vec![0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0]; // id 0, no flags, 1 question
    for label in GOOGLECAST.split('.') {
        q.push(label.len() as u8);
        q.extend_from_slice(label.as_bytes());
    }
    q.push(0);
    q.extend_from_slice(&TYPE_PTR.to_be_bytes());
    q.extend_from_slice(&[0x80, 0x01]); // class IN, unicast response wanted
    q
}

/// Asks every host of the local /24 for Chromecasts and collects the answers.
pub(crate) async fn discover_chromecasts_unicast(timeout: Duration) -> Vec<CastDevice> {
    let Ok(socket) = UdpSocket::bind(("0.0.0.0", 0)).await else {
        return Vec::new();
    };
    let query = googlecast_query();
    send_to_subnet(&socket, 5353, |_| query.clone()).await;
    let mut found = HashMap::new();
    let deadline = tokio::time::Instant::now() + timeout;
    let mut buf = vec![0u8; 9000];
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            break;
        }
        match tokio::time::timeout(left, socket.recv_from(&mut buf)).await {
            Ok(Ok((n, from))) => {
                if let Some(dev) = chromecast_from_reply(&buf[..n], from.ip()) {
                    found.insert(dev.id.clone(), dev);
                }
            }
            // Windows reports an ICMP "port unreachable" from a host as a receive error.
            Ok(Err(e))
                if e.kind() == std::io::ErrorKind::ConnectionReset
                    || e.raw_os_error() == Some(10054) =>
            {
                continue;
            }
            Ok(Err(_)) | Err(_) => break,
        }
    }
    found.into_values().collect()
}

/// A Chromecast from an mDNS reply sent by `from`. The address is always the sender's:
/// a reply naming another host is not trusted.
pub(crate) fn chromecast_from_reply(msg: &[u8], from: IpAddr) -> Option<CastDevice> {
    if !is_safe_lan_ip(from) || !from.is_ipv4() {
        return None;
    }
    let records = parse_records(msg)?;
    let mut is_cast = false;
    let mut port = None;
    let mut txt = HashMap::new();
    let mut instance = None;
    for r in &records {
        match r.rtype {
            TYPE_PTR if r.name.eq_ignore_ascii_case(GOOGLECAST) => {
                is_cast = true;
                instance = read_name(msg, r.data_at).map(|(n, _)| n);
            }
            TYPE_SRV if r.name.to_ascii_lowercase().ends_with(GOOGLECAST) && r.data.len() >= 6 => {
                is_cast = true;
                port = Some(u16::from_be_bytes([r.data[4], r.data[5]]));
            }
            TYPE_TXT if r.name.to_ascii_lowercase().ends_with(GOOGLECAST) => {
                is_cast = true;
                txt.extend(parse_txt(r.data));
            }
            _ => {}
        }
    }
    if !is_cast {
        return None;
    }
    let addr = format!("{from}:{}", port.unwrap_or(DEFAULT_CAST_PORT));
    let name = txt.get("fn").cloned().or_else(|| {
        instance
            .as_deref()
            .and_then(|i| i.split('.').next())
            .map(str::to_owned)
    })?;
    Some(CastDevice {
        id: txt
            .get("id")
            .map(|id| format!("chromecast:{id}"))
            .unwrap_or_else(|| format!("chromecast:{addr}")),
        name,
        kind: CastDeviceKind::Chromecast,
        address: addr,
        model: txt.get("md").cloned(),
    })
}

/// One resource record; `data` is its RDATA, starting at `data_at` in the message.
struct Record<'a> {
    name: String,
    rtype: u16,
    data: &'a [u8],
    data_at: usize,
}

/// Answer, authority and additional records of a DNS response; `None` if malformed.
fn parse_records(msg: &[u8]) -> Option<Vec<Record<'_>>> {
    if msg.len() < 12 || msg[2] & 0x80 == 0 {
        return None; // too short, or a query rather than a response
    }
    let count = |i: usize| usize::from(u16::from_be_bytes([msg[i], msg[i + 1]]));
    let (qd, total) = (count(4), count(6) + count(8) + count(10));
    let mut at = 12;
    for _ in 0..qd {
        at = read_name(msg, at)?.1 + 4;
    }
    let mut out = Vec::new();
    for _ in 0..total.min(64) {
        let (name, next) = read_name(msg, at)?;
        let head = msg.get(next..next + 10)?;
        let rtype = u16::from_be_bytes([head[0], head[1]]);
        let len = usize::from(u16::from_be_bytes([head[8], head[9]]));
        let data_at = next + 10;
        let data = msg.get(data_at..data_at + len)?;
        out.push(Record {
            name,
            rtype,
            data,
            data_at,
        });
        at = data_at + len;
    }
    Some(out)
}

/// A (possibly compressed) domain name at `at`: the dotted name and where it ends.
fn read_name(msg: &[u8], mut at: usize) -> Option<(String, usize)> {
    let mut labels: Vec<String> = Vec::new();
    let mut end = None;
    for _ in 0..32 {
        let len = *msg.get(at)?;
        match len {
            0 => {
                return Some((labels.join("."), end.unwrap_or(at + 1)));
            }
            l if l & 0xc0 == 0xc0 => {
                let ptr = usize::from(u16::from_be_bytes([l & 0x3f, *msg.get(at + 1)?]));
                end.get_or_insert(at + 2);
                at = ptr;
            }
            l => {
                let label = msg.get(at + 1..at + 1 + usize::from(l))?;
                labels.push(String::from_utf8_lossy(label).into_owned());
                at += 1 + usize::from(l);
            }
        }
    }
    None // a pointer loop
}

/// `key=value` strings of a TXT record.
fn parse_txt(mut data: &[u8]) -> Vec<(String, String)> {
    let mut out = Vec::new();
    while let Some((&len, rest)) = data.split_first() {
        let Some(entry) = rest.get(..usize::from(len)) else {
            break;
        };
        let text = String::from_utf8_lossy(entry);
        if let Some((k, v)) = text.split_once('=') {
            out.push((k.to_ascii_lowercase(), v.to_owned()));
        }
        data = &rest[usize::from(len)..];
    }
    out
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn name(out: &mut Vec<u8>, dotted: &str) {
        for label in dotted.split('.') {
            out.push(label.len() as u8);
            out.extend_from_slice(label.as_bytes());
        }
        out.push(0);
    }

    fn record(out: &mut Vec<u8>, owner: &[u8], rtype: u16, data: &[u8]) {
        out.extend_from_slice(owner);
        out.extend_from_slice(&rtype.to_be_bytes());
        out.extend_from_slice(&[0x80, 1, 0, 0, 0x11, 0x94]);
        out.extend_from_slice(&(data.len() as u16).to_be_bytes());
        out.extend_from_slice(data);
    }

    /// A Chromecast's answer: PTR to its instance (compressed names), SRV, TXT, A.
    fn reply() -> Vec<u8> {
        let mut m = vec![0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 3];
        // PTR: owner written in full at offset 12, the instance name points back to it.
        let service_at = m.len() as u8;
        name(&mut m, GOOGLECAST);
        let mut ptr_data = vec![13];
        ptr_data.extend_from_slice(b"Chromecast-ab");
        ptr_data.extend_from_slice(&[0xc0, service_at]);
        m.extend_from_slice(&TYPE_PTR.to_be_bytes());
        m.extend_from_slice(&[0, 1, 0, 0, 0x11, 0x94]);
        m.extend_from_slice(&(ptr_data.len() as u16).to_be_bytes());
        let instance = [0xc0, m.len() as u8];
        m.extend_from_slice(&ptr_data);
        let mut srv = vec![0, 0, 0, 0, 0x1f, 0x49]; // port 8009
        name(&mut srv, "ab-host.local");
        record(&mut m, &instance, TYPE_SRV, &srv);
        let mut txt = Vec::new();
        for kv in [
            "id=0123456789abcdef",
            "md=Chromecast Ultra",
            "fn=Living Room TV",
        ] {
            txt.push(kv.len() as u8);
            txt.extend_from_slice(kv.as_bytes());
        }
        record(&mut m, &instance, TYPE_TXT, &txt);
        record(&mut m, &instance, 1, &[192, 168, 1, 99]); // A: never trusted
        m
    }

    #[test]
    fn reads_a_chromecast_from_its_unicast_mdns_reply() {
        let dev = chromecast_from_reply(&reply(), "192.168.1.40".parse().unwrap()).unwrap();
        assert_eq!(dev.name, "Living Room TV");
        assert_eq!(dev.model.as_deref(), Some("Chromecast Ultra"));
        assert_eq!(dev.id, "chromecast:0123456789abcdef");
        // The address is the sender's, never the A record's.
        assert_eq!(dev.address, "192.168.1.40:8009");
        assert_eq!(dev.kind, CastDeviceKind::Chromecast);
    }

    #[test]
    fn ignores_queries_garbage_and_public_senders() {
        let lan: IpAddr = "192.168.1.40".parse().unwrap();
        assert!(chromecast_from_reply(&googlecast_query(), lan).is_none());
        assert!(chromecast_from_reply(&[0xff; 7], lan).is_none());
        let mut cut = reply();
        cut.truncate(cut.len() - 3);
        assert!(chromecast_from_reply(&cut, lan).is_none());
        assert!(chromecast_from_reply(&reply(), "8.8.8.8".parse().unwrap()).is_none());
        // A pointer loop must not hang.
        let looped = [0, 0, 0x84, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0xc0, 12];
        assert!(chromecast_from_reply(&looped, lan).is_none());
    }

    /// Prints what answers the unicast sweeps on this network (no multicast sent).
    #[tokio::test]
    #[ignore = "sends unicast discovery to the local /24 and waits 3 s"]
    async fn finds_devices_on_this_network_without_multicast() {
        println!("local ipv4: {:?}", local_ipv4());
        let multicast = crate::chromecast::discover_chromecasts(Duration::from_secs(3)).await;
        println!("chromecasts by multicast mDNS: {multicast:?}");
        let http = reqwest::Client::new();
        let dlna = crate::dlna::discover_dlna(&http, Duration::from_secs(3)).await;
        println!("dlna (multicast + unicast): {dlna:?}");
        let ccs = discover_chromecasts_unicast(Duration::from_secs(3)).await;
        println!("chromecasts by unicast: {ccs:#?}");
        let socket = UdpSocket::bind(("0.0.0.0", 0)).await.unwrap();
        send_to_subnet(&socket, 1900, |ip| {
            unicast_msearch(ip, "urn:schemas-upnp-org:device:MediaRenderer:1")
        })
        .await;
        let mut buf = vec![0u8; 4096];
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        while let Ok(r) = tokio::time::timeout(
            deadline.saturating_duration_since(tokio::time::Instant::now()),
            socket.recv_from(&mut buf),
        )
        .await
        {
            if let Ok((n, from)) = r {
                let text = String::from_utf8_lossy(&buf[..n]);
                let loc = text
                    .lines()
                    .find(|l| l.to_ascii_lowercase().starts_with("location"));
                println!("renderer {from}: {loc:?}");
            }
        }
    }

    #[test]
    fn the_sweep_covers_the_rest_of_the_subnet() {
        let hosts = subnet_hosts(Ipv4Addr::new(192, 168, 1, 23));
        assert_eq!(hosts.len(), 253);
        assert!(!hosts.contains(&Ipv4Addr::new(192, 168, 1, 23)));
        assert!(hosts.contains(&Ipv4Addr::new(192, 168, 1, 1)));
        assert!(!hosts.contains(&Ipv4Addr::new(192, 168, 1, 255)));
        let q = googlecast_query();
        assert_eq!(&q[q.len() - 4..], &[0, 12, 0x80, 1]);
        let search = unicast_msearch(Ipv4Addr::new(192, 168, 1, 7), "x");
        assert!(search.starts_with(b"M-SEARCH * HTTP/1.1\r\nHOST: 192.168.1.7:1900\r\n"));
    }
}
