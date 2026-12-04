//! DLNA, Chromecast, and external player (VLC/mpv) casting API.

use super::app::{run, state};
use super::types::{CastDeviceItem, CastSessionItem};
use anyhow::{Context, Result};
use phoenix_cast::{CastController, CastDevice, CastDeviceKind, CastMedia};
use phoenix_subtitles::srt_to_vtt;
use phoenix_torrent::TorrentEngine;
use std::time::Duration;

fn infer_mime(file_or_url: &str) -> String {
    let lower = file_or_url.to_ascii_lowercase();
    if lower.ends_with(".mkv") {
        "video/x-matroska".into()
    } else if lower.ends_with(".webm") {
        "video/webm".into()
    } else if lower.ends_with(".avi") {
        "video/x-msvideo".into()
    } else {
        "video/mp4".into()
    }
}

/// Discovers network Cast targets only (Google Chromecasts and DLNA Smart TVs).
pub async fn discover_cast_devices() -> Result<Vec<CastDeviceItem>> {
    let cast = state()?.cast.clone();
    run(async move {
        let devices = cast.discover(Duration::from_millis(2500)).await?;
        Ok(devices.into_iter().map(Into::into).collect())
    })
    .await
}

/// Lists locally installed external players (VLC, mpv) synchronously — kept separate
/// from network Cast discovery so the Watch Now player switcher opens instantly.
#[flutter_rust_bridge::frb(sync)]
pub fn list_external_players() -> Result<Vec<CastDeviceItem>> {
    Ok(state()?
        .cast
        .list_external_players()
        .into_iter()
        .map(Into::into)
        .collect())
}

/// Casts an active stream URL to a DLNA renderer, Chromecast, or local external player.
///
/// Automatically rewrites `127.0.0.1` URLs to this machine's LAN IPv4 address for
/// network devices and converts any local `.srt` subtitle to WebVTT hosted over HTTP.
// A flat argument list keeps the generated Dart call readable.
#[allow(clippy::too_many_arguments)]
pub async fn cast_stream(
    device: CastDeviceItem,
    stream_url: String,
    file_name: String,
    title: String,
    poster_url: Option<String>,
    subtitle_path: Option<String>,
    subtitle_language: Option<String>,
    start_position_secs: Option<i64>,
) -> Result<CastSessionItem> {
    let st = state()?;
    let cast = st.cast.clone();
    let engine = st.engine.clone();
    run(async move {
        let target: CastDevice = device.into();
        let needs_lan = matches!(
            target.kind,
            CastDeviceKind::Dlna | CastDeviceKind::Chromecast
        );

        // This machine reads the original over loopback to probe or convert it.
        let source_url = needs_lan.then(|| stream_url.clone());
        let play_url = if needs_lan {
            engine
                .lan_url_for(&stream_url)
                .context("could not detect a LAN IPv4 address for casting")?
        } else {
            stream_url
        };

        let subtitle_url = match subtitle_path.as_deref() {
            Some(path) if needs_lan => lan_subtitle_url(engine.as_ref(), path).await,
            _ => None,
        };

        let media = CastMedia {
            source_url,
            url: play_url,
            title,
            content_type: infer_mime(&file_name),
            poster_url,
            subtitle_url,
            subtitle_path,
            subtitle_language,
            start_position_secs: start_position_secs.and_then(|s| u64::try_from(s).ok()),
            duration_secs: None,
            hls_fmp4: false,
        };
        let session = cast.play(&target, &media).await?;
        Ok(session.into())
    })
    .await
}

/// Serves the subtitle file at `path` (SRT or WebVTT, any common encoding) to the LAN
/// as WebVTT; `None` if it can't be read.
async fn lan_subtitle_url(engine: &dyn TorrentEngine, path: &str) -> Option<String> {
    const MAX_SUB_BYTES: u64 = 8 * 1024 * 1024;
    let within_limit = tokio::fs::metadata(path)
        .await
        .is_ok_and(|m| m.is_file() && m.len() <= MAX_SUB_BYTES);
    if !within_limit {
        return None;
    }
    let raw = tokio::fs::read(path).await.ok()?;
    let vtt = srt_to_vtt(&phoenix_core::subtitle::decode_subtitle_bytes(&raw));
    let local_sub = engine.register_subtitle(vtt);
    engine.lan_url_for(&local_sub)
}

/// Shows another subtitle on the TV or Chromecast being cast to (`None` = off); the
/// device reloads at the current position.
pub async fn cast_set_subtitle(
    subtitle_path: Option<String>,
    subtitle_language: Option<String>,
) -> Result<()> {
    let st = state()?;
    let cast = st.cast.clone();
    let engine = st.engine.clone();
    run(async move {
        let url = match subtitle_path.as_deref() {
            Some(path) => Some(
                lan_subtitle_url(engine.as_ref(), path)
                    .await
                    .context("could not read the subtitle file")?,
            ),
            None => None,
        };
        Ok(cast.set_subtitle(url, subtitle_language).await?)
    })
    .await
}

/// Pauses playback on the active DLNA or Chromecast session.
pub async fn cast_pause() -> Result<()> {
    let cast = state()?.cast.clone();
    run(async move { Ok(cast.pause().await?) }).await
}

/// Resumes playback on the active DLNA or Chromecast session.
pub async fn cast_resume() -> Result<()> {
    let cast = state()?.cast.clone();
    run(async move { Ok(cast.resume().await?) }).await
}

/// Seeks the active DLNA or Chromecast session to `position_secs`.
pub async fn cast_seek(position_secs: f32) -> Result<()> {
    let cast = state()?.cast.clone();
    run(async move { Ok(cast.seek(position_secs).await?) }).await
}

/// Stops the active DLNA or Chromecast session.
pub async fn cast_stop() -> Result<()> {
    let cast = state()?.cast.clone();
    run(async move { Ok(cast.stop().await?) }).await
}

/// Returns the currently active cast session, if any.
#[flutter_rust_bridge::frb(sync)]
pub fn active_cast_session() -> Result<Option<CastSessionItem>> {
    Ok(state()?.cast.active_session().map(Into::into))
}

/// Returns and clears the final snapshot of a recently exited external player session,
/// so the UI can persist its last-polled timestamp without racing process exit.
#[flutter_rust_bridge::frb(sync)]
pub fn take_last_ended_cast_session() -> Result<Option<CastSessionItem>> {
    Ok(state()?.cast.take_last_ended_external().map(Into::into))
}
