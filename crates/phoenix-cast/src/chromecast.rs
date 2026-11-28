//! Google Chromecast mDNS discovery (`_googlecast._tcp.local.`) and Cast v2 control.

use crate::{CastDevice, CastDeviceKind, CastError, CastMedia};
use mdns_sd::{ServiceDaemon, ServiceEvent};
use rust_cast::channels::media::{GenericMediaMetadata, Image, Media, Metadata, StreamType};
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

/// Connects to a Chromecast, launches Default Media Receiver, and loads `media`.
pub async fn play(
    host: String,
    port: u16,
    media: CastMedia,
) -> Result<ChromecastSession, CastError> {
    tokio::task::spawn_blocking(move || {
        let device = rust_cast::CastDevice::connect_without_host_verification(host, port)
            .map_err(|e| CastError::Network(e.to_string()))?;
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
            duration: None,
            metadata: Some(meta),
        };
        let status = device
            .media
            .load(&app.transport_id, &app.session_id, &cast_media)
            .map_err(|e| CastError::Protocol(e.to_string()))?;
        let media_session_id = status
            .entries
            .first()
            .map(|e| e.media_session_id)
            .unwrap_or(1);

        Ok(ChromecastSession {
            session_id: app.session_id,
            transport_id: app.transport_id,
            media_session_id,
        })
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
        let device = rust_cast::CastDevice::connect_without_host_verification(host, port)
            .map_err(|e| CastError::Network(e.to_string()))?;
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
        let device = rust_cast::CastDevice::connect_without_host_verification(host, port)
            .map_err(|e| CastError::Network(e.to_string()))?;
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
        let device = rust_cast::CastDevice::connect_without_host_verification(host, port)
            .map_err(|e| CastError::Network(e.to_string()))?;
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

/// Stops the active Default Media Receiver app on a Chromecast.
pub async fn stop(host: String, port: u16, session_id: String) -> Result<(), CastError> {
    tokio::task::spawn_blocking(move || {
        let device = rust_cast::CastDevice::connect_without_host_verification(host, port)
            .map_err(|e| CastError::Network(e.to_string()))?;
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
