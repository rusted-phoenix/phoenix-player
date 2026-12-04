//! Google Chromecast mDNS discovery (`_googlecast._tcp.local.`) and Cast v2 control.

use crate::{CastDevice, CastDeviceKind, CastError, CastMedia, DevicePlaybackStatus, DeviceState};
use mdns_sd::{ServiceDaemon, ServiceEvent};
use rust_cast::channels::media::{
    GenericMediaMetadata, IdleReason, Image, LoadOptions, Media, Metadata, PlayerState,
    StatusEntry, StreamType, TextTrack,
};
use rust_cast::channels::receiver::CastDeviceApp;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const GOOGLECAST_SERVICE: &str = "_googlecast._tcp.local.";

/// Active Chromecast session identifiers needed for pause/resume/seek/stop.
#[derive(Debug, Clone)]
pub struct ChromecastSession {
    /// Receiver application session ID.
    pub session_id: String,
    /// Application transport ID.
    pub transport_id: String,
    /// Active media session ID inside the Default Media Receiver.
    pub media_session_id: i32,
}

/// Discovers Google Cast / Chromecast devices on the LAN via mDNS.
pub async fn discover_chromecasts(timeout: Duration) -> Result<Vec<CastDevice>, CastError> {
    tokio::task::spawn_blocking(move || discover_blocking(timeout))
        .await
        .map_err(|e| CastError::Discovery(format!("mDNS task failed: {e}")))?
}

fn discover_blocking(timeout: Duration) -> Result<Vec<CastDevice>, CastError> {
    let mdns = ServiceDaemon::new().map_err(|e| CastError::Discovery(e.to_string()))?;
    let rx = mdns
        .browse(GOOGLECAST_SERVICE)
        .map_err(|e| CastError::Discovery(e.to_string()))?;

    let mut found: HashMap<String, CastDevice> = HashMap::new();
    let deadline = Instant::now() + timeout;

    while let Some(rem) = deadline.checked_duration_since(Instant::now()) {
        if rem.is_zero() {
            break;
        }
        match rx.recv_timeout(rem.min(Duration::from_millis(250))) {
            Ok(ServiceEvent::ServiceResolved(info)) => {
                let Some(ip) = info.get_addresses_v4().into_iter().next() else {
                    continue;
                };
                let port = info.get_port();
                let addr = format!("{ip}:{port}");
                let friendly = info
                    .get_property_val_str("fn")
                    .map(str::to_owned)
                    .unwrap_or_else(|| {
                        info.get_fullname()
                            .split('.')
                            .next()
                            .unwrap_or("Chromecast")
                            .to_owned()
                    });
                let model = info.get_property_val_str("md").map(str::to_owned);
                let dev_id = info
                    .get_property_val_str("id")
                    .map(|id| format!("chromecast:{id}"))
                    .unwrap_or_else(|| format!("chromecast:{addr}"));

                found.insert(
                    dev_id.clone(),
                    CastDevice {
                        id: dev_id,
                        name: friendly,
                        kind: CastDeviceKind::Chromecast,
                        address: addr,
                        model,
                    },
                );
            }
            Ok(_) => {}
            Err(flume_err) => {
                let msg = flume_err.to_string();
                if msg.contains("disconnected") {
                    break;
                }
            }
        }
    }

    let _ = mdns.shutdown();
    Ok(found.into_values().collect())
}

/// Opens a Cast v2 TLS connection (Chromecasts use self-signed certificates).
///
/// rust_cast builds its TLS config from rustls's process-wide crypto provider. Our
/// dependencies switch on both of rustls's backends (`ring` via reqwest, `aws-lc-rs` via
/// rust_cast's defaults), so rustls cannot pick one by itself and panics. Install `ring`
/// first; `install_default` only fails when a provider is already installed, which is fine.
fn connect(host: String, port: u16) -> Result<rust_cast::CastDevice<'static>, CastError> {
    let _ = rustls::crypto::ring::default_provider().install_default();
    rust_cast::CastDevice::connect_without_host_verification(host, port)
        .map_err(|e| CastError::Network(e.to_string()))
}

/// Connects to a Chromecast, launches Default Media Receiver, and loads `media`.
pub async fn play(
    host: String,
    port: u16,
    media: CastMedia,
) -> Result<ChromecastSession, CastError> {
    tokio::task::spawn_blocking(move || {
        let device = connect(host, port)?;
        device
            .connection
            .connect("receiver-0")
            .map_err(|e| CastError::Protocol(e.to_string()))?;
        let app = device
            .receiver
            .launch_app(&CastDeviceApp::DefaultMediaReceiver)
            .map_err(|e| CastError::Protocol(e.to_string()))?;
        device
            .connection
            .connect(&app.transport_id)
            .map_err(|e| CastError::Protocol(e.to_string()))?;

        let media_session_id = load(&device, &app.transport_id, &app.session_id, media)?;

        Ok(ChromecastSession {
            session_id: app.session_id,
            transport_id: app.transport_id,
            media_session_id,
        })
    })
    .await
    .map_err(|e| CastError::Protocol(e.to_string()))?
}

/// Loads `media` into a running Default Media Receiver; returns the media session id.
fn load(
    device: &rust_cast::CastDevice<'_>,
    transport_id: &str,
    session_id: &str,
    media: CastMedia,
) -> Result<i32, CastError> {
    let options = load_options(&media);
    let images = media
        .poster_url
        .map(|u| vec![Image::new(u)])
        .unwrap_or_default();
    let meta = Metadata::Generic(GenericMediaMetadata {
        title: Some(media.title),
        subtitle: None,
        images,
        release_date: None,
    });
    let cast_media = Media {
        content_id: media.url,
        content_type: media.content_type,
        stream_type: StreamType::Buffered,
        duration: media.duration_secs.map(|d| d as f32),
        metadata: Some(meta),
    };
    let status = device
        .media
        .load_with_opts(transport_id, session_id, &cast_media, options)
        .map_err(load_error)?;
    Ok(status
        .entries
        .first()
        .map(|e| e.media_session_id)
        .unwrap_or(1))
}

/// Start where the viewer was, not at 0:00, with the chosen subtitle on.
fn load_options(media: &CastMedia) -> LoadOptions {
    let text_tracks: Vec<TextTrack> = media
        .subtitle_url
        .clone()
        .map(|url| TextTrack {
            id: 1,
            url,
            name: media.subtitle_language.clone(),
            language: media.subtitle_language.clone(),
        })
        .into_iter()
        .collect();
    let fmp4 = media.hls_fmp4.then(|| "fmp4".to_owned());
    LoadOptions {
        current_time: media.start_position_secs.unwrap_or(0) as f64,
        autoplay: true,
        active_track_ids: text_tracks.iter().map(|t| t.id).collect(),
        text_tracks,
        hls_segment_format: fmp4.clone(),
        hls_video_segment_format: fmp4,
    }
}

/// A refused load ("Failed to load media", "invalid media request") means the receiver
/// can't play the format; anything else is a connection or protocol problem.
fn load_error(e: rust_cast::errors::Error) -> CastError {
    let msg = e.to_string();
    let lower = msg.to_ascii_lowercase();
    if lower.contains("failed to load media") || lower.contains("invalid media request") {
        CastError::Unplayable(msg)
    } else {
        CastError::Protocol(msg)
    }
}

/// Loads `media` into the receiver session that is already running (a seek in a
/// converted stream is a new URL); returns the new media session id.
pub async fn reload(
    host: String,
    port: u16,
    transport_id: String,
    session_id: String,
    media: CastMedia,
) -> Result<i32, CastError> {
    tokio::task::spawn_blocking(move || {
        let device = connect(host, port)?;
        device
            .connection
            .connect(&transport_id)
            .map_err(|e| CastError::Protocol(e.to_string()))?;
        load(&device, &transport_id, &session_id, media)
    })
    .await
    .map_err(|e| CastError::Protocol(e.to_string()))?
}

/// Pauses playback on an active Chromecast session.
pub async fn pause(
    host: String,
    port: u16,
    transport_id: String,
    media_session_id: i32,
) -> Result<(), CastError> {
    tokio::task::spawn_blocking(move || {
        let device = connect(host, port)?;
        device
            .connection
            .connect(&transport_id)
            .map_err(|e| CastError::Protocol(e.to_string()))?;
        device
            .media
            .pause(&transport_id, media_session_id)
            .map_err(|e| CastError::Protocol(e.to_string()))?;
        Ok(())
    })
    .await
    .map_err(|e| CastError::Protocol(e.to_string()))?
}

/// Resumes playback on an active Chromecast session.
pub async fn resume(
    host: String,
    port: u16,
    transport_id: String,
    media_session_id: i32,
) -> Result<(), CastError> {
    tokio::task::spawn_blocking(move || {
        let device = connect(host, port)?;
        device
            .connection
            .connect(&transport_id)
            .map_err(|e| CastError::Protocol(e.to_string()))?;
        device
            .media
            .play(&transport_id, media_session_id)
            .map_err(|e| CastError::Protocol(e.to_string()))?;
        Ok(())
    })
    .await
    .map_err(|e| CastError::Protocol(e.to_string()))?
}

/// Seeks an active Chromecast session to `position_secs`.
pub async fn seek(
    host: String,
    port: u16,
    transport_id: String,
    media_session_id: i32,
    position_secs: f32,
) -> Result<(), CastError> {
    tokio::task::spawn_blocking(move || {
        let device = connect(host, port)?;
        device
            .connection
            .connect(&transport_id)
            .map_err(|e| CastError::Protocol(e.to_string()))?;
        device
            .media
            .seek(&transport_id, media_session_id, Some(position_secs), None)
            .map_err(|e| CastError::Protocol(e.to_string()))?;
        Ok(())
    })
    .await
    .map_err(|e| CastError::Protocol(e.to_string()))?
}

/// Asks an active Chromecast session where it is and whether it plays.
pub async fn status(
    host: String,
    port: u16,
    transport_id: String,
    media_session_id: i32,
) -> Result<DevicePlaybackStatus, CastError> {
    tokio::task::spawn_blocking(move || {
        let device = connect(host, port)?;
        device
            .connection
            .connect(&transport_id)
            .map_err(|e| CastError::Protocol(e.to_string()))?;
        let status = device
            .media
            .get_status(&transport_id, Some(media_session_id))
            .map_err(|e| CastError::Protocol(e.to_string()))?;
        Ok(status
            .entries
            .iter()
            .find(|e| e.media_session_id == media_session_id)
            .or(status.entries.first())
            .map(status_from_entry)
            // No media entry: the receiver dropped it (finished or stopped on the TV).
            .unwrap_or(DevicePlaybackStatus {
                state: DeviceState::Stopped,
                ..DevicePlaybackStatus::default()
            }))
    })
    .await
    .map_err(|e| CastError::Protocol(e.to_string()))?
}

/// Maps one Cast media status entry onto the shared status shape.
pub fn status_from_entry(entry: &StatusEntry) -> DevicePlaybackStatus {
    let state = match entry.player_state {
        PlayerState::Playing => DeviceState::Playing,
        PlayerState::Paused => DeviceState::Paused,
        PlayerState::Buffering => DeviceState::Loading,
        PlayerState::Idle => DeviceState::Stopped,
    };
    let secs = |t: f32| (t.is_finite() && t >= 0.0).then(|| t.floor() as u64);
    DevicePlaybackStatus {
        state,
        position_secs: entry.current_time.and_then(secs),
        duration_secs: entry
            .media
            .as_ref()
            .and_then(|m| m.duration)
            .and_then(secs)
            .filter(|d| *d > 0),
        finished: matches!(entry.idle_reason, Some(IdleReason::Finished)),
        failed: matches!(entry.idle_reason, Some(IdleReason::Error)),
    }
}

/// Stops the active Default Media Receiver app on a Chromecast.
pub async fn stop(host: String, port: u16, session_id: String) -> Result<(), CastError> {
    tokio::task::spawn_blocking(move || {
        let device = connect(host, port)?;
        device
            .connection
            .connect("receiver-0")
            .map_err(|e| CastError::Protocol(e.to_string()))?;
        device
            .receiver
            .stop_app(session_id)
            .map_err(|e| CastError::Protocol(e.to_string()))?;
        Ok(())
    })
    .await
    .map_err(|e| CastError::Protocol(e.to_string()))?
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn the_load_request_turns_the_chosen_subtitle_on() {
        let media = CastMedia {
            url: "http://192.168.1.10:5000/stream/0/0".into(),
            content_type: "video/mp4".into(),
            subtitle_url: Some("http://192.168.1.10:5000/s/t/subtitle/sub-1.vtt".into()),
            subtitle_language: Some("en".into()),
            start_position_secs: Some(90),
            ..CastMedia::default()
        };
        let payload = rust_cast::channels::media::load_payload(
            7,
            "session".into(),
            &Media {
                content_id: media.url.clone(),
                content_type: media.content_type.clone(),
                stream_type: StreamType::Buffered,
                duration: None,
                metadata: None,
            },
            None,
            &load_options(&media),
        )
        .unwrap();
        let json: serde_json::Value = serde_json::from_str(&payload).unwrap();
        assert_eq!(json["type"], "LOAD");
        assert_eq!(json["currentTime"], 90.0);
        assert_eq!(json["activeTrackIds"], serde_json::json!([1]));
        assert_eq!(
            json["media"]["tracks"],
            serde_json::json!([{
                "trackId": 1,
                "type": "TEXT",
                "subtype": "SUBTITLES",
                "trackContentId": "http://192.168.1.10:5000/s/t/subtitle/sub-1.vtt",
                "trackContentType": "text/vtt",
                "name": "en",
                "language": "en"
            }])
        );

        // No subtitle: no tracks and no active ids (the receiver rejects an empty list).
        let off = load_options(&CastMedia::default());
        assert!(off.text_tracks.is_empty() && off.active_track_ids.is_empty());
    }

    #[test]
    fn an_hls_stream_with_mp4_segments_says_so() {
        let load = |hls_fmp4| {
            let media = CastMedia {
                url: "http://192.168.1.10:5001/t/s/1/0/video.m3u8".into(),
                content_type: "application/x-mpegURL".into(),
                hls_fmp4,
                ..CastMedia::default()
            };
            let payload = rust_cast::channels::media::load_payload(
                7,
                "session".into(),
                &Media {
                    content_id: media.url.clone(),
                    content_type: media.content_type.clone(),
                    stream_type: StreamType::Buffered,
                    duration: None,
                    metadata: None,
                },
                None,
                &load_options(&media),
            )
            .unwrap();
            serde_json::from_str::<serde_json::Value>(&payload).unwrap()
        };
        let fmp4 = load(true);
        assert_eq!(fmp4["media"]["hlsSegmentFormat"], "fmp4");
        assert_eq!(fmp4["media"]["hlsVideoSegmentFormat"], "fmp4");
        // MPEG-TS segments: the receiver's default, nothing sent.
        let ts = load(false);
        assert!(ts["media"].get("hlsSegmentFormat").is_none());
        assert!(ts["media"].get("hlsVideoSegmentFormat").is_none());
    }

    fn entry(state: PlayerState, time: Option<f32>, duration: Option<f32>) -> StatusEntry {
        StatusEntry {
            media_session_id: 1,
            media: Some(Media {
                content_id: "http://192.168.1.10:5000/stream/0/0".into(),
                content_type: "video/mp4".into(),
                stream_type: StreamType::Buffered,
                duration,
                metadata: None,
            }),
            playback_rate: 1.0,
            player_state: state,
            current_item_id: None,
            loading_item_id: None,
            preloaded_item_id: None,
            idle_reason: None,
            extended_status: None,
            current_time: time,
            supported_media_commands: 15,
        }
    }

    #[test]
    fn connecting_reports_an_error_instead_of_panicking_on_tls_setup() {
        // A port nobody listens on: the TLS config is built before the TCP connect, so
        // without a chosen crypto provider this panicked instead of failing to connect.
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .and_then(|l| l.local_addr())
            .map(|a| a.port())
            .unwrap();
        let err = connect("127.0.0.1".into(), port).err();
        assert!(matches!(err, Some(CastError::Network(_))), "{err:?}");
    }

    #[test]
    fn maps_cast_media_status() {
        let st = status_from_entry(&entry(PlayerState::Playing, Some(441.7), Some(888.04)));
        assert_eq!(st.state, DeviceState::Playing);
        assert_eq!(st.position_secs, Some(441));
        assert_eq!(st.duration_secs, Some(888));
        assert!(!st.finished);

        let buffering = status_from_entry(&entry(PlayerState::Buffering, Some(0.0), None));
        assert_eq!(buffering.state, DeviceState::Loading);
        assert_eq!(buffering.duration_secs, None);

        let mut done = entry(PlayerState::Idle, None, None);
        done.idle_reason = Some(IdleReason::Finished);
        let done = status_from_entry(&done);
        assert_eq!(done.state, DeviceState::Stopped);
        assert!(done.finished);

        assert_eq!(
            status_from_entry(&entry(PlayerState::Paused, Some(f32::NAN), Some(-1.0)))
                .position_secs,
            None
        );
    }
}
