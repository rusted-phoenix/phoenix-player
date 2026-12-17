//! External subtitle search & download.
//!
//! Default: keyless OpenSubtitles v3 (Stremio gateway, no account quota).
//! When an OpenSubtitles.com API key is configured (guest ~5/day or signed in
//! ~20/day free / VIP higher), its results are appended last (tagged
//! `source = "opensubtitles-com"`) as a last-resort fallback and downloaded
//! through the official API, counting against that daily quota.

use super::accounts::{current_oscom, relogin_opensubtitles};
use super::app::{run, state};
use super::types::SubtitleItem;
use anyhow::Result;
use phoenix_subtitles::opensubtitles_com::FILE_URL_PREFIX;
use phoenix_subtitles::{rank_and_limit, SubtitleError, SubtitleProvider, SubtitleTrack};
use phoenix_torrent::TorrentEngine;

/// Merges keyless Stremio v3 / custom subtitle addon results (always first) with
/// optional OpenSubtitles.com results (appended last). If keyless providers fail
/// while OpenSubtitles.com succeeds, falls back cleanly instead of failing.
fn merge_subtitle_results(
    keyless_res: Result<Vec<SubtitleTrack>, SubtitleError>,
    oscom_res: Option<Result<Vec<SubtitleTrack>, SubtitleError>>,
    preferred_lang: Option<&str>,
) -> Result<Vec<SubtitleTrack>> {
    match keyless_res {
        Ok(tracks) => {
            let mut ranked = rank_and_limit(tracks, preferred_lang, 5);
            if let Some(res) = oscom_res {
                match res {
                    Ok(extra) => ranked.extend(rank_and_limit(extra, preferred_lang, 3)),
                    Err(_) => {
                        tracing::warn!(target: "phoenix_diag::subtitles.search::failed", "subtitle search failed")
                    }
                }
            }
            Ok(ranked)
        }
        Err(keyless_err) => {
            if let Some(Ok(extra)) = oscom_res {
                tracing::warn!(target: "phoenix_diag::subtitles.search::failed", "using subtitle fallback");
                return Ok(rank_and_limit(extra, preferred_lang, 5));
            }
            Err(keyless_err.into())
        }
    }
}

/// Searches external subtitles for a movie (`season` and `episode` omitted) or
/// a TV episode (`season` and `episode` provided), ordering `preferred_lang` first.
pub async fn search_subtitles(
    imdb_id: String,
    season: Option<u32>,
    episode: Option<u32>,
    preferred_lang: Option<String>,
) -> Result<Vec<SubtitleItem>> {
    let st = state()?;
    let keyless_providers = st
        .custom_subtitle_addons
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();
    let oscom = current_oscom();
    run(async move {
        let keyless_fut = async {
            if keyless_providers.is_empty() {
                return Ok(Vec::new());
            }
            let mut set = tokio::task::JoinSet::new();
            for (i, p) in keyless_providers.into_iter().enumerate() {
                let id = imdb_id.clone();
                set.spawn(async move { (i, search_one(p.as_ref(), &id, season, episode).await) });
            }
            let mut results = Vec::new();
            while let Some(joined) = set.join_next().await {
                if let Ok(result) = joined {
                    results.push(result);
                }
            }
            combine_in_provider_order(results)
        };
        let oscom_fut = async {
            match oscom {
                Some(p) => Some(search_one(p.as_ref(), &imdb_id, season, episode).await),
                None => None,
            }
        };
        let (keyless_res, oscom_res) = tokio::join!(keyless_fut, oscom_fut);
        let ranked = merge_subtitle_results(keyless_res, oscom_res, preferred_lang.as_deref())?;
        Ok(ranked.into_iter().map(Into::into).collect())
    })
    .await
}

/// Joins the keyless providers' results in their configured order (`usize` = the
/// provider's place), not in the order they answered, so the per-language cut in
/// [`rank_and_limit`] picks the same files on every search. An error only when
/// every provider failed.
fn combine_in_provider_order(
    mut results: Vec<(usize, Result<Vec<SubtitleTrack>, SubtitleError>)>,
) -> Result<Vec<SubtitleTrack>, SubtitleError> {
    results.sort_by_key(|(i, _)| *i);
    let mut combined = Vec::new();
    let mut last_err: Option<SubtitleError> = None;
    let mut any_ok = false;
    for (_, result) in results {
        match result {
            Ok(tracks) => {
                any_ok = true;
                combined.extend(tracks);
            }
            Err(e) => {
                tracing::warn!(target: "phoenix_diag::subtitles.search::failed", "subtitle search failed");
                last_err = Some(e);
            }
        }
    }
    match last_err {
        Some(err) if !any_ok => Err(err),
        _ => Ok(combined),
    }
}

async fn search_one(
    p: &dyn SubtitleProvider,
    imdb_id: &str,
    season: Option<u32>,
    episode: Option<u32>,
) -> Result<Vec<SubtitleTrack>, SubtitleError> {
    match (season, episode) {
        (Some(s), Some(e)) => p.search_episode(imdb_id, s, e).await,
        _ => p.search_movie(imdb_id).await,
    }
}

/// Downloads an external subtitle file into the local cache and returns its path.
pub async fn download_subtitle(id: String, url: String, lang_code: String) -> Result<String> {
    let st = state()?;
    let dir = st.subtitle_cache_dir.clone();
    if url.starts_with(FILE_URL_PREFIX) {
        let provider = current_oscom().ok_or_else(|| {
            anyhow::anyhow!(
                "Configure an OpenSubtitles.com API key in Settings → Accounts to download this subtitle"
            )
        })?;
        let track = SubtitleTrack {
            id,
            lang_code,
            language_name: String::new(),
            url,
            filename: None,
            release_name: None,
            source: phoenix_subtitles::opensubtitles_com::SOURCE.into(),
        };
        return run(async move {
            let path = match provider.download(&track, &dir).await {
                Ok(p) => p,
                // Expired signed-in session token: renew with saved login once, then retry.
                Err(e)
                    if provider.is_signed_in()
                        && e.to_string().contains("401")
                        && relogin_opensubtitles().await =>
                {
                    provider.download(&track, &dir).await?
                }
                Err(e) => return Err(e.into()),
            };
            Ok(path.to_string_lossy().into_owned())
        })
        .await;
    }
    let provider = st.subtitles.clone();
    run(async move {
        let path = provider
            .download_by_url(&id, &url, &lang_code, &dir)
            .await?;
        Ok(path.to_string_lossy().into_owned())
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: &str, lang: &str, source: &str) -> SubtitleTrack {
        SubtitleTrack {
            id: id.into(),
            lang_code: lang.into(),
            language_name: phoenix_subtitles::language_display_name(lang).into(),
            url: format!("https://example.test/{id}.srt"),
            filename: None,
            release_name: None,
            source: source.into(),
        }
    }

    #[test]
    fn keyless_results_join_in_provider_order_whoever_answers_first() {
        // The second provider answered first; its tracks still come second.
        let joined = combine_in_provider_order(vec![
            (1, Ok(vec![track("b-1", "eng", "addon-b")])),
            (2, Err(SubtitleError::Remote("down".into()))),
            (0, Ok(vec![track("a-1", "eng", "addon-a")])),
        ])
        .unwrap();
        let ids: Vec<_> = joined.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["a-1", "b-1"]);
        // Only when every provider failed is it an error.
        assert!(
            combine_in_provider_order(vec![(0, Err(SubtitleError::Remote("x".into())))]).is_err()
        );
        assert!(combine_in_provider_order(Vec::new()).unwrap().is_empty());
    }

    #[test]
    fn merge_keeps_stremio_before_oscom_and_falls_back_when_stremio_fails() {
        let v3 = vec![track("v3-1", "eng", "opensubtitles-v3")];
        let os = vec![track("os-1", "eng", "opensubtitles-com")];
        let both = merge_subtitle_results(Ok(v3), Some(Ok(os.clone())), Some("eng")).unwrap();
        assert_eq!(both.len(), 2);
        assert_eq!(both[0].source, "opensubtitles-v3");
        assert_eq!(both[1].source, "opensubtitles-com");

        // Stremio v3 fails -> falls back to OpenSubtitles.com instead of erroring.
        let fallback = merge_subtitle_results(
            Err(SubtitleError::Remote("v3 down".into())),
            Some(Ok(os)),
            Some("eng"),
        )
        .unwrap();
        assert_eq!(fallback.len(), 1);
        assert_eq!(fallback[0].source, "opensubtitles-com");

        // OpenSubtitles.com fails -> still returns Stremio v3 tracks.
        let v3_only = merge_subtitle_results(
            Ok(vec![track("v3-2", "eng", "opensubtitles-v3")]),
            Some(Err(SubtitleError::Remote("oscom 503".into()))),
            Some("eng"),
        )
        .unwrap();
        assert_eq!(v3_only.len(), 1);
        assert_eq!(v3_only[0].source, "opensubtitles-v3");
    }
}

/// What [`sync_subtitle`] needs from the player.
pub struct SubtitleSyncRequest {
    /// The playing stream (`"{torrent}/{file}"`).
    pub stream_id: String,
    /// The subtitle file on disk (a downloaded or local subtitle).
    pub subtitle_path: String,
    /// FFmpeg's index of the playing audio stream (mpv `ff-index`), if known.
    pub audio_ff_index: Option<u32>,
    /// Its channel count (mpv `demux-channel-count`): 5 or more have a centre channel.
    pub audio_channels: u32,
    /// Playback position and video length, seconds.
    pub position_secs: f64,
    pub duration_secs: f64,
    /// The timing the player uses now (mpv `sub-delay`, `sub-speed`).
    pub current_delay_secs: f64,
    pub current_speed: f64,
}

/// How [`sync_subtitle`] went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubtitleSyncStatus {
    /// A better timing was found: apply `delay_secs` and `speed`.
    Improved,
    /// The current timing already fits.
    AlreadyInSync,
    /// Nothing fits clearly better.
    NoBetterFit,
    /// Too little speech or too few subtitle lines here.
    NotEnoughSpeech,
    /// Too little of the video around the position is downloaded.
    NeedsDownload,
    /// No FFmpeg in this build, or the audio could not be read.
    Unavailable,
    /// Stopped by [`cancel_subtitle_sync`] or a newer sync.
    Cancelled,
}

/// The result of [`sync_subtitle`].
pub struct SubtitleSyncResult {
    pub status: SubtitleSyncStatus,
    /// The timing to apply when `status` is `Improved`; else the current one.
    pub delay_secs: f64,
    pub speed: f64,
}

/// Fits a subtitle file's timing to the speech in the downloaded part of the video around
/// the playback position (ADR 0050). Reads only parts already on disk; never fetches.
/// One runs at a time: a new one stops the one before.
pub async fn sync_subtitle(req: SubtitleSyncRequest) -> Result<SubtitleSyncResult> {
    let current = (req.current_delay_secs, req.current_speed);
    let task = state()?.runtime.spawn(sync_subtitle_inner(req));
    let before = SYNC_TASK
        .lock()
        .ok()
        .and_then(|mut running| running.replace(task.abort_handle()));
    if let Some(before) = before {
        before.abort();
    }
    match task.await {
        Ok(result) => result,
        Err(e) if e.is_cancelled() => Ok(SubtitleSyncResult {
            status: SubtitleSyncStatus::Cancelled,
            delay_secs: current.0,
            speed: current.1,
        }),
        Err(e) => Err(anyhow::anyhow!("subtitle sync failed: {e}")),
    }
}

/// Stops a running [`sync_subtitle`] and the FFmpeg runs reading its audio (the player
/// closed, or moved to another video). Nothing happens when none runs.
#[flutter_rust_bridge::frb(sync)]
pub fn cancel_subtitle_sync() {
    let running = SYNC_TASK.lock().ok().and_then(|mut running| running.take());
    if let Some(task) = running {
        task.abort();
    }
}

/// The running [`sync_subtitle`], to stop it.
static SYNC_TASK: std::sync::Mutex<Option<tokio::task::AbortHandle>> = std::sync::Mutex::new(None);

/// Bigger subtitle files are not subtitles.
const MAX_SUBTITLE_FILE: u64 = 8 * 1024 * 1024;
/// Downloaded-part resolution for picking the audio window.
const SYNC_SLICES: usize = 1000;
/// Stretches of the video tried before giving up.
const SYNC_WINDOWS: usize = 3;

async fn sync_subtitle_inner(req: SubtitleSyncRequest) -> Result<SubtitleSyncResult> {
    use phoenix_subtitles::sync::{self, SyncOutcome, Timing};
    use phoenix_transcode::{decode_speech_window, SPEECH_RATE};

    let current = Timing {
        delay: req.current_delay_secs,
        speed: if req.current_speed > 0.0 {
            req.current_speed
        } else {
            1.0
        },
    };
    let done = |status, timing: Timing| SubtitleSyncResult {
        status,
        delay_secs: timing.delay,
        speed: timing.speed,
    };
    let st = state()?;
    let Some(tools) = st.ffmpeg.clone() else {
        return Ok(done(SubtitleSyncStatus::Unavailable, current));
    };
    let path = std::path::PathBuf::from(&req.subtitle_path);
    if tokio::fs::metadata(&path).await?.len() > MAX_SUBTITLE_FILE {
        return Ok(done(SubtitleSyncStatus::NotEnoughSpeech, current));
    }
    let text = sync::subtitle_text(&tokio::fs::read(&path).await?);
    let cues = sync::parse_cues(&text);

    let pieces = st.engine.file_pieces(&req.stream_id, SYNC_SLICES)?;
    let video = st.engine.file_path(&req.stream_id)?;
    let full: Vec<bool> = pieces
        .unwrap_or_default()
        .iter()
        .map(|&p| p == 255)
        .collect();
    let windows =
        sync::pick_audio_windows(&full, req.duration_secs, req.position_secs, SYNC_WINDOWS);
    let Some(video) = video.filter(|_| !windows.is_empty()) else {
        return Ok(done(SubtitleSyncStatus::NeedsDownload, current));
    };

    // Around the playhead first; a scene too loud to judge sends it to another part.
    let read = |start, secs| {
        let (tools, video) = (&tools, &video);
        async move {
            decode_speech_window(
                tools,
                video,
                req.audio_ff_index,
                req.audio_channels,
                start,
                secs,
            )
            .await
            .map_err(|e| {
                tracing::debug!(error = %e, "subtitle sync: audio decode failed");
                tracing::warn!(target: "phoenix_diag::subtitles.sync::decode", "audio decode failed");
                SyncError::Decode
            })
        }
    };
    let run = match sync::sync_to_audio(cues.into(), &windows, current, SPEECH_RATE, read).await {
        Ok(run) => run,
        Err(SyncError::Decode) => return Ok(done(SubtitleSyncStatus::Unavailable, current)),
        Err(SyncError::Task(e)) => return Err(e.into()),
    };
    tracing::info!(tries = ?run.tries, "subtitle sync");
    Ok(match run.outcome {
        Some(SyncOutcome::Improved { timing, .. }) => done(SubtitleSyncStatus::Improved, timing),
        Some(SyncOutcome::AlreadyInSync) => done(SubtitleSyncStatus::AlreadyInSync, current),
        Some(SyncOutcome::NoBetterFit) => done(SubtitleSyncStatus::NoBetterFit, current),
        Some(SyncOutcome::NotEnoughData) => done(SubtitleSyncStatus::NotEnoughSpeech, current),
        None => done(SubtitleSyncStatus::NeedsDownload, current),
    })
}

/// Why [`sync::sync_to_audio`] stopped early.
enum SyncError {
    /// FFmpeg could not read the audio.
    Decode,
    /// The fit's worker thread failed.
    Task(tokio::task::JoinError),
}

impl From<tokio::task::JoinError> for SyncError {
    fn from(e: tokio::task::JoinError) -> Self {
        Self::Task(e)
    }
}
