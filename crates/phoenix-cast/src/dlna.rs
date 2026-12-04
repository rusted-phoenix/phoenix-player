//! Pure-Rust DLNA / UPnP MediaRenderer discovery (SSDP) and AVTransport SOAP control.

use crate::{CastDevice, CastDeviceKind, CastError, CastMedia, DevicePlaybackStatus, DeviceState};
use std::collections::HashSet;
use std::net::IpAddr;
use std::time::Duration;
use tokio::net::UdpSocket;
use url::Url;

const SSDP_MULTICAST: &str = "239.255.255.250:1900";
const AV_TRANSPORT_URN: &str = "urn:schemas-upnp-org:service:AVTransport:1";
/// Maximum unique SSDP device description URLs probed per discovery scan.
const MAX_SSDP_LOCATIONS: usize = 64;
/// Maximum UPnP device description XML size read into memory (stops LAN OOM DoS).
const MAX_DLNA_XML_BYTES: usize = 512 * 1024;
/// Maximum SOAP error response snippet kept in diagnostics.
const MAX_SOAP_ERR_BYTES: usize = 16 * 1024;

/// Returns `true` if `ip` is a valid unicast LAN peer (rejects loopback, unspecified,
/// multicast, broadcast, and IPv4 link-local cloud-metadata addresses).
pub(crate) fn is_safe_lan_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            !v4.is_loopback()
                && !v4.is_unspecified()
                && !v4.is_link_local()
                && !v4.is_multicast()
                && !v4.is_broadcast()
                && (v4.is_private() || (v4.octets()[0] == 100 && (v4.octets()[1] & 0xc0) == 64))
        }
        IpAddr::V6(v6) => {
            !v6.is_loopback()
                && !v6.is_unspecified()
                && !v6.is_multicast()
                && ((v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80)
        }
    }
}

/// Validates that an SSDP `LOCATION` URL uses `http(s)://`, has no embedded credentials,
/// and points to the exact LAN IP that sent the SSDP UDP packet (preventing SSDP-to-SSRF).
pub(crate) fn validate_ssdp_location(raw_url: &str, sender_ip: IpAddr) -> Option<String> {
    if !is_safe_lan_ip(sender_ip) {
        return None;
    }
    let parsed = Url::parse(raw_url).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return None;
    }
    let host_ip = match parsed.host()? {
        url::Host::Ipv4(v4) => IpAddr::V4(v4),
        url::Host::Ipv6(v6) => IpAddr::V6(v6),
        url::Host::Domain(_) => return None,
    };
    if host_ip != sender_ip {
        return None;
    }
    Some(parsed.to_string())
}

/// Validates that a DLNA SOAP control URL uses `http(s)://`, has no credentials,
/// and targets a safe LAN IP (never loopback or cloud metadata).
pub(crate) fn validate_control_url(raw_url: &str) -> Result<Url, CastError> {
    let parsed =
        Url::parse(raw_url).map_err(|_| CastError::Protocol("invalid DLNA control URL".into()))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(CastError::Protocol(
            "DLNA control URL must use http or https".into(),
        ));
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(CastError::Protocol(
            "DLNA control URL must not contain credentials".into(),
        ));
    }
    let host_ip = match parsed.host() {
        Some(url::Host::Ipv4(v4)) => IpAddr::V4(v4),
        Some(url::Host::Ipv6(v6)) => IpAddr::V6(v6),
        _ => {
            return Err(CastError::Protocol(
                "DLNA control URL must target a LAN IP address".into(),
            ));
        }
    };
    if !is_safe_lan_ip(host_ip) {
        return Err(CastError::Protocol(
            "refusing non-LAN DLNA control URL".into(),
        ));
    }
    Ok(parsed)
}

async fn read_bounded_utf8(mut resp: reqwest::Response, max_bytes: usize) -> Option<String> {
    if resp
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        return None;
    }
    let mut buf = Vec::new();
    while let Ok(Some(chunk)) = resp.chunk().await {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return None;
        }
        buf.extend_from_slice(&chunk);
    }
    String::from_utf8(buf).ok()
}

/// Sends SSDP M-SEARCH probes and inspects discovered MediaRenderer device XMLs.
pub async fn discover_dlna(
    http: &reqwest::Client,
    timeout: Duration,
) -> Result<Vec<CastDevice>, CastError> {
    let socket = UdpSocket::bind("0.0.0.0:0").await?;
    let _ = socket.set_broadcast(true);

    let targets = [
        "urn:schemas-upnp-org:device:MediaRenderer:1",
        AV_TRANSPORT_URN,
    ];
    for st in targets {
        let msg = format!(
            "M-SEARCH * HTTP/1.1\r\n\
             HOST: {SSDP_MULTICAST}\r\n\
             MAN: \"ssdp:discover\"\r\n\
             MX: 2\r\n\
             ST: {st}\r\n\r\n"
        );
        let _ = socket.send_to(msg.as_bytes(), SSDP_MULTICAST).await;
    }
    // Without multicast (iOS, some routers) renderers still answer a unicast search.
    crate::sweep::send_to_subnet(&socket, 1900, |ip| {
        crate::sweep::unicast_msearch(ip, "urn:schemas-upnp-org:device:MediaRenderer:1")
    })
    .await;

    let mut locations = HashSet::new();
    let deadline = tokio::time::Instant::now() + timeout;
    let mut buf = vec![0u8; 4096];

    loop {
        if locations.len() >= MAX_SSDP_LOCATIONS {
            break;
        }
        let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
        if remaining.is_zero() {
            break;
        }
        match tokio::time::timeout(remaining, socket.recv_from(&mut buf)).await {
            Ok(Ok((n, src_addr))) => {
                let text = String::from_utf8_lossy(&buf[..n]);
                if let Some(raw_loc) = parse_ssdp_location(&text)
                    && let Some(safe_loc) = validate_ssdp_location(&raw_loc, src_addr.ip())
                {
                    locations.insert(safe_loc);
                }
            }
            Ok(Err(e))
                if e.kind() == std::io::ErrorKind::ConnectionReset
                    || e.raw_os_error() == Some(10054) =>
            {
                continue;
            }
            Ok(Err(_)) | Err(_) => break,
        }
    }

    let mut set = tokio::task::JoinSet::new();
    for loc in locations {
        let http = http.clone();
        set.spawn(async move {
            let resp = http
                .get(&loc)
                .timeout(Duration::from_millis(2_500))
                .send()
                .await
                .ok()?;
            if !resp.status().is_success() {
                return None;
            }
            let xml = read_bounded_utf8(resp, MAX_DLNA_XML_BYTES).await?;
            parse_device_description(&loc, &xml)
        });
    }
    let mut devices = Vec::new();
    let mut seen_controls = HashSet::new();
    while let Some(joined) = set.join_next().await {
        if let Ok(Some(dev)) = joined
            && seen_controls.insert(dev.address.clone())
        {
            devices.push(dev);
        }
    }
    Ok(devices)
}

/// Extracts the `LOCATION:` header URL from an SSDP HTTP response.
pub fn parse_ssdp_location(response: &str) -> Option<String> {
    for line in response.lines() {
        let trimmed = line.trim();
        if let Some((k, v)) = trimmed.split_once(':')
            && k.trim().eq_ignore_ascii_case("location")
        {
            let val = v.trim();
            if val.starts_with("http://") || val.starts_with("https://") {
                return Some(val.to_owned());
            }
        }
    }
    None
}

/// Parses a UPnP device description XML and returns a [`CastDevice`] if it exposes
/// an `AVTransport:1` service on the same LAN host as `location_url`.
pub fn parse_device_description(location_url: &str, xml: &str) -> Option<CastDevice> {
    let control_rel = extract_av_transport_control_url(xml)?;
    let base = Url::parse(location_url).ok()?;
    let joined = base.join(control_rel.trim()).ok()?;
    // Prevent a malicious LAN device from redirecting SOAP control requests to another
    // origin (such as localhost, cloud metadata, or an external server).
    if joined.scheme() != base.scheme() || joined.host() != base.host() {
        return None;
    }
    let control_url = validate_control_url(joined.as_str()).ok()?.to_string();
    let name = extract_xml_tag(xml, "friendlyName")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| base.host_str().unwrap_or("DLNA Renderer").to_owned());
    let model = extract_xml_tag(xml, "modelName").filter(|s| !s.trim().is_empty());
    let udn = extract_xml_tag(xml, "UDN")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| control_url.clone());

    Some(CastDevice {
        id: format!("dlna:{udn}"),
        name: xml_unescape(name.trim()),
        kind: CastDeviceKind::Dlna,
        address: control_url,
        model: model.map(|m| xml_unescape(m.trim())),
    })
}

fn extract_av_transport_control_url(xml: &str) -> Option<String> {
    let mut rest = xml;
    while let Some(start) = find_tag_open(rest, "service") {
        let after_start = &rest[start..];
        let Some(end_rel) = find_tag_close(after_start, "service") else {
            break;
        };
        let block = &after_start[..end_rel];
        if let Some(st) = extract_xml_tag(block, "serviceType")
            && st.contains("AVTransport")
            && let Some(ctrl) = extract_xml_tag(block, "controlURL")
        {
            return Some(ctrl);
        }
        rest = &after_start[end_rel..];
    }
    None
}

fn find_tag_open(xml: &str, tag: &str) -> Option<usize> {
    let needle = format!("<{tag}");
    let mut offset = 0;
    while let Some(pos) = xml[offset..].find(&needle) {
        let idx = offset + pos;
        let next_ch = xml[idx + needle.len()..].chars().next();
        if matches!(next_ch, Some('>' | ' ' | '\t' | '\r' | '\n')) {
            return Some(idx);
        }
        offset = idx + needle.len();
    }
    None
}

fn find_tag_close(xml: &str, tag: &str) -> Option<usize> {
    let close = format!("</{tag}>");
    xml.find(&close).map(|i| i + close.len())
}

pub(crate) fn extract_xml_tag(xml: &str, tag: &str) -> Option<String> {
    let start = find_tag_open(xml, tag)?;
    let after_open = &xml[start..];
    let gt = after_open.find('>')?;
    let content_start = &after_open[gt + 1..];
    let close = format!("</{tag}>");
    let end = content_start.find(&close)?;
    Some(content_start[..end].trim().to_owned())
}

/// Escapes special XML characters for SOAP / DIDL-Lite payloads.
pub fn xml_escape(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn xml_unescape(input: &str) -> String {
    input
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
}

/// Formats seconds as UPnP `HH:MM:SS`.
pub fn format_rel_time(seconds: f32) -> String {
    let total = seconds.max(0.0).floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

/// DLNA fourth field for the video `<res>`: byte seeking, not transcoded, streaming
/// transfer. Matches the `contentFeatures.dlna.org` header the stream server sends; some
/// TVs refuse an item whose metadata and HTTP answer disagree.
const DLNA_VIDEO_FEATURES: &str =
    "DLNA.ORG_OP=01;DLNA.ORG_CI=0;DLNA.ORG_FLAGS=01700000000000000000000000000000";

/// DLNA fourth field for a converted stream: time seeking only, transcoded (matches the
/// conversion server's `contentFeatures.dlna.org` header).
const DLNA_CONVERTED_FEATURES: &str =
    "DLNA.ORG_OP=10;DLNA.ORG_CI=1;DLNA.ORG_FLAGS=01700000000000000000000000000000";

/// MIME types to offer for one file. Matroska goes by two names: most renderers list
/// `video/x-matroska`, but some (several Samsung models among them) only accept
/// `video/x-mkv`, so an MKV gets one `<res>` per name and the TV takes the one it knows.
fn didl_mime_types(content_type: &str) -> Vec<&str> {
    match content_type {
        "video/x-matroska" | "video/x-mkv" => vec!["video/x-matroska", "video/x-mkv"],
        // Converted streams are MPEG-TS, which TVs list under either name.
        "video/mpeg" => vec!["video/mpeg", "video/mp2t"],
        other => vec![other],
    }
}

/// Builds a DIDL-Lite XML metadata document for `SetAVTransportURI`.
pub fn build_didl_metadata(media: &CastMedia) -> String {
    let title = xml_escape(&media.title);
    let url = xml_escape(&media.url);
    let duration = media
        .duration_secs
        .map(|d| format!(" duration=\"{}.000\"", format_rel_time(d as f32)))
        .unwrap_or_default();
    // Only conversions are cast as `video/mpeg` (MPEG-TS from ffmpeg's stdout).
    let features = if media.content_type == "video/mpeg" {
        DLNA_CONVERTED_FEATURES
    } else {
        DLNA_VIDEO_FEATURES
    };
    let video_res: String = didl_mime_types(&media.content_type)
        .into_iter()
        .map(|mime| {
            let mime = xml_escape(mime);
            format!("<res protocolInfo=\"http-get:*:{mime}:{features}\"{duration}>{url}</res>")
        })
        .collect();
    let sub_tag = media
        .subtitle_url
        .as_deref()
        .map(subtitle_didl)
        .unwrap_or_default();
    let art_tag = media
        .poster_url
        .as_deref()
        .map(|u| format!("<upnp:albumArtURI>{}</upnp:albumArtURI>", xml_escape(u)))
        .unwrap_or_default();

    format!(
        "<DIDL-Lite xmlns=\"urn:schemas-upnp-org:metadata-1-0/DIDL-Lite/\" \
         xmlns:dc=\"http://purl.org/dc/elements/1.1/\" \
         xmlns:upnp=\"urn:schemas-upnp-org:metadata-1-0/upnp/\" \
         xmlns:sec=\"http://www.sec.co.kr/\" \
         xmlns:pv=\"http://www.pv.com/pvns/\">\
         <item id=\"0\" parentID=\"-1\" restricted=\"1\">\
         <dc:title>{title}</dc:title>\
         <upnp:class>object.item.videoItem</upnp:class>\
         {art_tag}\
         {video_res}\
         {sub_tag}\
         </item></DIDL-Lite>"
    )
}

/// The subtitle in every form TVs look for: SRT (most read only that) and WebVTT, as
/// extra `<res>` entries, Samsung's `sec:CaptionInfo(Ex)` and LG's `pv:subtitleFileUri`.
/// Both stream servers serve a `.vtt` subtitle URL as SRT under `.srt`.
fn subtitle_didl(vtt_url: &str) -> String {
    let vtt = xml_escape(vtt_url);
    let srt = vtt_url
        .strip_suffix(".vtt")
        .map(|base| xml_escape(&format!("{base}.srt")));
    match srt {
        Some(srt) => format!(
            "<res protocolInfo=\"http-get:*:text/srt:*\">{srt}</res>\
             <res protocolInfo=\"http-get:*:application/x-subrip:*\">{srt}</res>\
             <res protocolInfo=\"http-get:*:text/vtt:*\">{vtt}</res>\
             <sec:CaptionInfoEx sec:type=\"srt\">{srt}</sec:CaptionInfoEx>\
             <sec:CaptionInfo sec:type=\"srt\">{srt}</sec:CaptionInfo>\
             <pv:subtitleFileUri>{srt}</pv:subtitleFileUri>\
             <pv:subtitleFileType>SRT</pv:subtitleFileType>"
        ),
        None => format!(
            "<res protocolInfo=\"http-get:*:text/vtt:*\">{vtt}</res>\
             <sec:CaptionInfoEx sec:type=\"vtt\">{vtt}</sec:CaptionInfoEx>"
        ),
    }
}

async fn soap_action(
    http: &reqwest::Client,
    control_url: &str,
    action: &str,
    body_xml: &str,
) -> Result<(), CastError> {
    soap_request(http, control_url, action, body_xml)
        .await
        .map(|_| ())
}

/// Sends one AVTransport SOAP action and returns the response body.
async fn soap_request(
    http: &reqwest::Client,
    control_url: &str,
    action: &str,
    body_xml: &str,
) -> Result<String, CastError> {
    let validated = validate_control_url(control_url)?;
    let envelope = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\
         <s:Envelope xmlns:s=\"http://schemas.xmlsoap.org/soap/envelope/\" \
         s:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\">\
         <s:Body><u:{action} xmlns:u=\"{AV_TRANSPORT_URN}\">{body_xml}</u:{action}></s:Body>\
         </s:Envelope>"
    );
    let resp = http
        .post(validated)
        .header("Content-Type", "text/xml; charset=\"utf-8\"")
        .header("SOAPACTION", format!("\"{AV_TRANSPORT_URN}#{action}\""))
        .body(envelope)
        .send()
        .await
        .map_err(|e| CastError::Network(e.to_string()))?;
    if !resp.status().is_success() {
        let status = resp.status();
        let text = read_bounded_utf8(resp, MAX_SOAP_ERR_BYTES)
            .await
            .unwrap_or_default();
        return Err(CastError::Protocol(format!(
            "DLNA {action} failed ({status}): {text}"
        )));
    }
    read_bounded_utf8(resp, MAX_SOAP_ERR_BYTES)
        .await
        .ok_or_else(|| CastError::Protocol(format!("DLNA {action}: unreadable response")))
}

/// Loads `media` on a DLNA renderer and starts playback.
pub async fn play(
    http: &reqwest::Client,
    control_url: &str,
    media: &CastMedia,
) -> Result<(), CastError> {
    let didl = build_didl_metadata(media);
    let set_uri_body = format!(
        "<InstanceID>0</InstanceID>\
         <CurrentURI>{}</CurrentURI>\
         <CurrentURIMetaData>{}</CurrentURIMetaData>",
        xml_escape(&media.url),
        xml_escape(&didl),
    );
    soap_action(http, control_url, "SetAVTransportURI", &set_uri_body)
        .await
        .map_err(|e| match e {
            // A SOAP fault here (714 illegal MIME type, 716 resource not found…) means
            // the TV won't take this media.
            CastError::Protocol(msg) if msg.contains("(500") => CastError::Unplayable(msg),
            other => other,
        })?;
    resume(http, control_url).await
}

/// Resumes playback on a DLNA renderer.
pub async fn resume(http: &reqwest::Client, control_url: &str) -> Result<(), CastError> {
    soap_action(
        http,
        control_url,
        "Play",
        "<InstanceID>0</InstanceID><Speed>1</Speed>",
    )
    .await
}

/// Pauses playback on a DLNA renderer.
pub async fn pause(http: &reqwest::Client, control_url: &str) -> Result<(), CastError> {
    soap_action(http, control_url, "Pause", "<InstanceID>0</InstanceID>").await
}

/// Stops playback on a DLNA renderer.
pub async fn stop(http: &reqwest::Client, control_url: &str) -> Result<(), CastError> {
    soap_action(http, control_url, "Stop", "<InstanceID>0</InstanceID>").await
}

/// Seeks a DLNA renderer to `position_secs`.
pub async fn seek(
    http: &reqwest::Client,
    control_url: &str,
    position_secs: f32,
) -> Result<(), CastError> {
    let target = format_rel_time(position_secs);
    let body = format!("<InstanceID>0</InstanceID><Unit>REL_TIME</Unit><Target>{target}</Target>");
    soap_action(http, control_url, "Seek", &body).await
}

/// Asks a DLNA renderer where it is (`GetPositionInfo`) and whether it plays
/// (`GetTransportInfo`).
pub async fn status(
    http: &reqwest::Client,
    control_url: &str,
) -> Result<DevicePlaybackStatus, CastError> {
    let instance = "<InstanceID>0</InstanceID>";
    let transport = soap_request(http, control_url, "GetTransportInfo", instance).await?;
    let position = soap_request(http, control_url, "GetPositionInfo", instance).await?;
    Ok(parse_status(&transport, &position))
}

/// Builds a status from `GetTransportInfo` and `GetPositionInfo` responses.
pub fn parse_status(transport_xml: &str, position_xml: &str) -> DevicePlaybackStatus {
    let state = match extract_xml_tag(transport_xml, "CurrentTransportState")
        .unwrap_or_default()
        .to_ascii_uppercase()
        .as_str()
    {
        "PLAYING" => DeviceState::Playing,
        "PAUSED_PLAYBACK" | "PAUSED_RECORDING" => DeviceState::Paused,
        "TRANSITIONING" => DeviceState::Loading,
        "STOPPED" | "NO_MEDIA_PRESENT" => DeviceState::Stopped,
        _ => DeviceState::Unknown,
    };
    DevicePlaybackStatus {
        state,
        position_secs: extract_xml_tag(position_xml, "RelTime")
            .as_deref()
            .and_then(parse_rel_time),
        duration_secs: extract_xml_tag(position_xml, "TrackDuration")
            .as_deref()
            .and_then(parse_rel_time)
            .filter(|d| *d > 0),
        finished: false,
        failed: false,
    }
}

/// Parses a UPnP time (`H+:MM:SS`, optionally `.fff` or `.F/F`) into whole
/// seconds. `NOT_IMPLEMENTED` and other junk give `None`.
pub fn parse_rel_time(text: &str) -> Option<u64> {
    let text = text.trim().trim_start_matches('+');
    let whole = text.split('.').next()?;
    let mut parts = whole.split(':');
    let (h, m, s) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let h: u64 = h.parse().ok()?;
    let m: u64 = m.parse().ok()?;
    let s: u64 = s.parse().ok()?;
    if m >= 60 || s >= 60 {
        return None;
    }
    Some(h * 3600 + m * 60 + s)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn parses_ssdp_location_case_insensitively() {
        let resp = "HTTP/1.1 200 OK\r\nCACHE-CONTROL: max-age=1800\r\nLocation: http://192.168.1.50:8060/dial/dd.xml\r\nST: urn:schemas-upnp-org:device:MediaRenderer:1\r\n\r\n";
        assert_eq!(
            parse_ssdp_location(resp).as_deref(),
            Some("http://192.168.1.50:8060/dial/dd.xml")
        );
    }

    #[test]
    fn parses_upnp_description_and_resolves_relative_control_url() {
        let xml = r#"
        <root xmlns="urn:schemas-upnp-org:device-1-0">
          <device>
            <friendlyName>Living Room &amp; TV</friendlyName>
            <modelName>LG OLED C3</modelName>
            <UDN>uuid:1234-5678</UDN>
            <serviceList>
              <service>
                <serviceType>urn:schemas-upnp-org:service:RenderingControl:1</serviceType>
                <controlURL>/upnp/control/render</controlURL>
              </service>
              <service>
                <serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType>
                <controlURL>/upnp/control/avtransport</controlURL>
              </service>
            </serviceList>
          </device>
        </root>"#;
        let dev = parse_device_description("http://192.168.1.50:1990/desc.xml", xml).unwrap();
        assert_eq!(dev.name, "Living Room & TV");
        assert_eq!(dev.model.as_deref(), Some("LG OLED C3"));
        assert_eq!(
            dev.address,
            "http://192.168.1.50:1990/upnp/control/avtransport"
        );
        assert_eq!(dev.kind, CastDeviceKind::Dlna);
    }

    #[test]
    fn formats_rel_time_and_escapes_didl() {
        assert_eq!(format_rel_time(3665.8), "01:01:05");
        assert_eq!(format_rel_time(-5.0), "00:00:00");
        let didl = build_didl_metadata(&CastMedia {
            url: "http://192.168.1.10:5000/stream/0/0?a=1&b=2".into(),
            title: "Tom & Jerry <HD>".into(),
            content_type: "video/mp4".into(),
            poster_url: None,
            subtitle_url: Some("http://192.168.1.10:5000/subtitle/sub-1.vtt".into()),
            subtitle_path: None,
            subtitle_language: None,
            start_position_secs: None,
            source_url: None,
            duration_secs: None,
            hls_fmp4: false,
        });
        assert!(didl.contains("Tom &amp; Jerry &lt;HD&gt;"));
        assert!(didl.contains("a=1&amp;b=2"));
        let srt = "http://192.168.1.10:5000/subtitle/sub-1.srt";
        assert!(didl.contains(&format!("<sec:CaptionInfoEx sec:type=\"srt\">{srt}<")));
        assert!(didl.contains(&format!("<sec:CaptionInfo sec:type=\"srt\">{srt}<")));
        assert!(didl.contains(&format!("<pv:subtitleFileUri>{srt}<")));
        assert!(didl.contains(&format!("http-get:*:text/srt:*\">{srt}<")));
        assert!(
            didl.contains("http-get:*:text/vtt:*\">http://192.168.1.10:5000/subtitle/sub-1.vtt<")
        );
        assert!(didl.contains("xmlns:pv="));
        assert_eq!(didl.matches("http-get:*:video/mp4:").count(), 1);
        assert!(didl.contains("DLNA.ORG_FLAGS=0170"));
    }

    #[test]
    fn mkv_is_offered_under_both_mime_names() {
        let didl = build_didl_metadata(&CastMedia {
            url: "http://192.168.1.10:5000/stream/0/0".into(),
            title: "Sintel".into(),
            content_type: "video/x-matroska".into(),
            poster_url: None,
            subtitle_url: None,
            subtitle_path: None,
            subtitle_language: None,
            start_position_secs: None,
            source_url: None,
            duration_secs: None,
            hls_fmp4: false,
        });
        let matroska = didl.find("http-get:*:video/x-matroska:");
        let mkv = didl.find("http-get:*:video/x-mkv:");
        assert!(
            matches!((matroska, mkv), (Some(a), Some(b)) if a < b),
            "{didl}"
        );
    }

    #[test]
    fn reads_position_and_state_from_soap_responses() {
        // Shapes as a typical renderer answers; values synthetic.
        let transport = r#"<?xml version="1.0"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body>
            <u:GetTransportInfoResponse xmlns:u="urn:schemas-upnp-org:service:AVTransport:1">
            <CurrentTransportState>PAUSED_PLAYBACK</CurrentTransportState>
            <CurrentTransportStatus>OK</CurrentTransportStatus><CurrentSpeed>1</CurrentSpeed>
            </u:GetTransportInfoResponse></s:Body></s:Envelope>"#;
        let position = r#"<?xml version="1.0"?><s:Envelope xmlns:s="http://schemas.xmlsoap.org/soap/envelope/"><s:Body>
            <u:GetPositionInfoResponse xmlns:u="urn:schemas-upnp-org:service:AVTransport:1">
            <Track>1</Track><TrackDuration>0:14:48.000</TrackDuration>
            <TrackMetaData>NOT_IMPLEMENTED</TrackMetaData><TrackURI>http://192.168.1.10:5000/stream/0/0</TrackURI>
            <RelTime>0:07:21.512</RelTime><AbsTime>NOT_IMPLEMENTED</AbsTime>
            <RelCount>2147483647</RelCount><AbsCount>2147483647</AbsCount>
            </u:GetPositionInfoResponse></s:Body></s:Envelope>"#;
        let st = parse_status(transport, position);
        assert_eq!(st.state, DeviceState::Paused);
        assert_eq!(st.position_secs, Some(441));
        assert_eq!(st.duration_secs, Some(888));

        // Renderers that know nothing yet.
        let idle = parse_status(
            "<CurrentTransportState>TRANSITIONING</CurrentTransportState>",
            "<TrackDuration>00:00:00</TrackDuration><RelTime>NOT_IMPLEMENTED</RelTime>",
        );
        assert_eq!(idle.state, DeviceState::Loading);
        assert_eq!(idle.position_secs, None);
        assert_eq!(idle.duration_secs, None);

        assert_eq!(parse_rel_time("01:01:05"), Some(3665));
        assert_eq!(parse_rel_time("10:00:00.5/2"), Some(36000));
        assert_eq!(parse_rel_time("0:61:00"), None);
        assert_eq!(parse_rel_time("12:34"), None);
    }

    #[test]
    fn ssdp_and_control_url_reject_ssrf_targets() {
        use std::net::Ipv4Addr;
        let lan = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 50));
        assert!(validate_ssdp_location("http://192.168.1.50:8060/dd.xml", lan).is_some());
        // Mismatched host IP (spoofed SSDP packet pointing to localhost or metadata).
        assert!(validate_ssdp_location("http://127.0.0.1:8080/dd.xml", lan).is_none());
        assert!(validate_ssdp_location("http://169.254.169.254/latest", lan).is_none());
        assert!(validate_ssdp_location("http://192.168.1.99:8060/dd.xml", lan).is_none());
        // Cross-origin controlURL inside XML must be rejected.
        let evil_xml = r#"<root><device><serviceList><service>
            <serviceType>urn:schemas-upnp-org:service:AVTransport:1</serviceType>
            <controlURL>http://127.0.0.1:9999/admin</controlURL>
        </service></serviceList></device></root>"#;
        assert!(parse_device_description("http://192.168.1.50:1990/desc.xml", evil_xml).is_none());
        assert!(validate_control_url("http://127.0.0.1:9999/admin").is_err());
        assert!(validate_control_url("http://169.254.169.254/latest").is_err());
        assert!(validate_control_url("http://192.168.1.50:1990/upnp/control").is_ok());
    }
}
