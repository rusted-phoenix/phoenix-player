//! A closed vocabulary shared by storage, tracing and the clipboard report.
//! Only static labels and notes from these tables may leave the parser.
use super::{Entry, ErrorLog, ErrorLogError};
use std::collections::VecDeque;
use std::fmt::Write;

type Codes = &'static [(&'static str, &'static str)];

pub(super) fn label(input: &str, allowed: Codes) -> Option<&'static str> {
    allowed.iter().find(|(code, _)| *code == input).map(|v| v.0)
}

// Keep the original coarse labels readable across upgrades.
pub(super) const AREAS: Codes = &[
    (
        "app",
        "Reproduce the last action to isolate the failing component.",
    ),
    ("accounts", "Check session refresh and credential storage."),
    (
        "browse",
        "Check detail lookup and catalog response mapping.",
    ),
    ("cast", "Check discovery and receiver communication."),
    ("catalog", "Check the catalog request and response parser."),
    ("downloads", "Check torrent inspection and queue state."),
    ("home", "Check home feed loading and cache fallback."),
    ("library", "Check library persistence and refresh."),
    ("load", "Check the failing screen's data provider."),
    ("player", "Check stream acquisition and player startup."),
    (
        "settings",
        "Check settings persistence and platform integration.",
    ),
    ("show", "Check episode metadata and ordering."),
    ("sources", "Check validation and stream lookup."),
    ("startup", "Check init_app and data directory access."),
    (
        "startup.cache",
        "Check torrent cache initialization and fallback to the default directory.",
    ),
    (
        "startup.migrate",
        "Check state file migration and permissions in both directories.",
    ),
    (
        "storage.credentials",
        "Check secret store creation, recovery and permissions.",
    ),
    (
        "settings.catalog",
        "Check catalog configuration validation and fallback to defaults.",
    ),
    (
        "catalog.tmdb",
        "Check the built-in TMDB token, the /authentication check and the fallback to the Stremio catalog.",
    ),
    (
        "cast.convert",
        "Check bundled media tools and conversion warm-up.",
    ),
    ("subtitles", "Check search and subtitle conversion."),
    ("update", "Check release feed and installer availability."),
    (
        "ui",
        "Reproduce under Flutter with framework exception breaks enabled.",
    ),
    (
        "storage",
        "Check store migration, access and atomic writes.",
    ),
    ("stream", "Check torrent state and local stream reads."),
    (
        "sources.manifest",
        "In inspect_stremio_addon, test URL normalization, /manifest.json and resource parsing.",
    ),
    (
        "sources.validate",
        "In normalize_custom_source_url, test scheme and path validation.",
    ),
    (
        "sources.lookup",
        "In SourceAggregator, test the stream route, response parser and host cooldown.",
    ),
    (
        "sources.import",
        "Check bundle validation, size limits and schema.",
    ),
    (
        "sources.export",
        "Check bundle serialization and clipboard access.",
    ),
    (
        "downloads.pick",
        "Check file picker availability and permissions.",
    ),
    (
        "downloads.inspect",
        "In list_torrent_files, check input parsing and metadata retrieval.",
    ),
    (
        "downloads.queue",
        "In queue_download, check file selection, space and queue admission.",
    ),
    (
        "downloads.folder",
        "Check the cache directory and system folder opener.",
    ),
    (
        "downloads.pause",
        "In pause_torrent, check for a stale queue entry.",
    ),
    (
        "downloads.resume",
        "In resume_torrent, check queue state and network availability.",
    ),
    (
        "downloads.remove",
        "In remove_torrent, check active handles and file permissions.",
    ),
    (
        "player.stream",
        "In start_stream, check metadata, video selection and stream creation.",
    ),
    (
        "player.video",
        "Check video controller attachment, decoder and output initialization.",
    ),
    (
        "player.open",
        "Check local HTTP range reads and media open.",
    ),
    (
        "stream.init",
        "Check torrent initialization before serving ranges.",
    ),
    (
        "stream.open",
        "Check file selection and stream reader creation.",
    ),
    (
        "stream.seek",
        "Test range offsets and seeking across piece boundaries.",
    ),
    (
        "subtitles.search",
        "In search_subtitles, test response parsing and fallback.",
    ),
    (
        "subtitles.load",
        "Check subtitle download, conversion and track attachment.",
    ),
    (
        "subtitles.sync",
        "Check the downloaded-part window, FFmpeg audio decode and cue parsing.",
    ),
    (
        "accounts.save",
        "Check credential validation and secret store writes.",
    ),
    (
        "accounts.clear",
        "Check secret store deletion and session cleanup.",
    ),
    (
        "accounts.sign_in",
        "Check sign-in approval, token exchange and session storage.",
    ),
    (
        "accounts.sign_out",
        "Check session revocation and local credential removal.",
    ),
    (
        "accounts.sync",
        "Check session refresh, pagination and sync reconciliation.",
    ),
    (
        "accounts.pair",
        "Check local setup listener and pairing expiry.",
    ),
    (
        "cast.discovery",
        "Check local network discovery and discovery timeout.",
    ),
    (
        "cast.start",
        "Check receiver handshake, media reachability and conversion.",
    ),
    (
        "cast.control",
        "Check receiver connection and command responses.",
    ),
    (
        "cast.seek",
        "Check remote seek support and position conversion.",
    ),
    (
        "settings.folder",
        "Check the folder picker and directory permissions.",
    ),
    (
        "settings.clear_cache",
        "Check active file handles and cache cleanup.",
    ),
    (
        "settings.seen_picks",
        "Check that the store can save after clearing pick activity.",
    ),
    (
        "settings.log_copy",
        "Check diagnostics file access and clipboard availability.",
    ),
    (
        "settings.log_folder",
        "Check data directory access and the system folder opener.",
    ),
    (
        "settings.log_clear",
        "Check permissions on both diagnostic files.",
    ),
    (
        "update.download",
        "Check release selection, download and package verification.",
    ),
    (
        "update.install",
        "Check verified package handoff to the system installer.",
    ),
];

pub(super) const KINDS: Codes = &[
    (
        "failed",
        "Cause unclassified. Reproduce the indicated operation first.",
    ),
    ("timeout", "Check request deadlines and retry behavior."),
    ("network", "Check DNS, TLS and network reachability."),
    ("permission", "Check access permissions and locked files."),
    (
        "storage_full",
        "Compare required space with available space on the cache volume.",
    ),
    ("invalid_input", "Test validation with malformed input."),
    (
        "input_unreadable",
        "Check input recognition, file existence and read access.",
    ),
    (
        "input_too_large",
        "Test the torrent payload limit before decoding.",
    ),
    (
        "not_found",
        "Check resource existence and route construction.",
    ),
    ("unavailable", "Check availability and retry handling."),
    ("cancelled", "Check cancellation handling."),
    ("decode", "Test decoding with a minimal fixture."),
    (
        "unexpected",
        "Check framework assertions and state transitions.",
    ),
    (
        "http_400",
        "Bad request. Check route construction and parameter encoding.",
    ),
    (
        "http_401",
        "Unauthorized. Test expired credentials and refresh handling.",
    ),
    ("http_403", "Forbidden. Check access policy and backoff."),
    (
        "http_404",
        "Route not found. Verify the generated path against a mock server.",
    ),
    (
        "http_429",
        "Rate limited. Check Retry-After and suppress retries during cooldown.",
    ),
    (
        "http_503",
        "Service unavailable. Check backoff and fallback behavior.",
    ),
    ("http_5xx", "Server error. Test transient failure handling."),
    (
        "http_4xx",
        "Request rejected. Check request format and access policy.",
    ),
    (
        "connect_failed",
        "Test DNS, socket connection and TLS setup separately.",
    ),
    (
        "invalid_json",
        "Test malformed JSON and missing or mistyped fields.",
    ),
    (
        "response_too_large",
        "Test the response size limit with chunked and fixed-length bodies.",
    ),
    (
        "invalid_url",
        "Test URL validation before sending the request.",
    ),
    (
        "invalid_encoding",
        "Check UTF-8 decoding with invalid byte sequences.",
    ),
    (
        "torrent_metadata_invalid",
        "Test bencode decoding and required metadata fields.",
    ),
    (
        "metadata_timeout",
        "Check peer discovery and metadata timeout handling.",
    ),
    ("no_video", "Check playable file detection and filtering."),
    (
        "selection_required",
        "Check the episode file selection flow.",
    ),
    (
        "stream_missing",
        "Check stream cleanup order and stale handles.",
    ),
    (
        "video_output_failed",
        "Check renderer and graphics context creation.",
    ),
    (
        "video_chain_failed",
        "Test decoder, format conversion and output compatibility.",
    ),
    (
        "authentication_rejected",
        "Test denied authorization and sign-in recovery.",
    ),
    (
        "session_expired",
        "Check token refresh and reauthentication.",
    ),
    (
        "verification_failed",
        "Check signature and checksum against the published package. Keep verification enabled.",
    ),
    (
        "storage_io",
        "Check file access, free space and open handles.",
    ),
];

// Bound copied text independently of the disk budget. Adjacent repetitions
// count recorded events only, since tracing may throttle repeated warnings.
pub(super) const MAX_GROUPS: usize = 100;

impl ErrorLog {
    /// Render recent failures with relevant checks. Empty logs copy nothing.
    pub fn report(&self) -> Result<String, ErrorLogError> {
        let mut groups: VecDeque<(Entry, usize)> = VecDeque::new();
        let mut omitted = false;
        self.visit(|entry| {
            if let Some((last, count)) = groups.back_mut()
                && *last == entry
            {
                *count += 1;
                return;
            }
            if groups.len() == MAX_GROUPS {
                groups.pop_front();
                omitted = true;
            }
            groups.push_back((entry, 1));
        })?;
        if groups.is_empty() {
            return Ok(String::new());
        }
        let mut out = String::from("Recorded events (oldest first, repeats grouped)\n");
        if omitted {
            out.push_str("[earlier events omitted]\n");
        }
        for (entry, count) in &groups {
            out.push_str(&entry.line());
            if *count > 1 {
                out.pop();
                let _ = writeln!(out, " x{count}");
            }
        }
        out.push_str("\nSuggested checks\n");
        for (code, note) in AREAS.iter().chain(KINDS) {
            if groups
                .iter()
                .any(|(entry, _)| entry.area == *code || entry.kind == *code)
            {
                let _ = writeln!(out, "{code} - {note}");
            }
        }
        Ok(out)
    }
}
