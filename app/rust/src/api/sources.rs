//! User-configured Stremio addons (`stream`, `subtitles`, `catalog`) and
//! data-only JSON config import/export.

use super::app::{apply_sources_settings, run, state};
use super::types::{SourceProviderStatusItem, SourcesImportSummary, StremioAddonInfoItem};
use anyhow::{bail, Result};
use phoenix_store::{AppStore, StoredSettings};
use serde::{Deserialize, Serialize};

/// Live status of configured stream providers (whether any are enabled, any
/// hosts currently cooling down after HTTP `429`/`403`/`503`, and addons that
/// last answered with web links only).
#[flutter_rust_bridge::frb(sync)]
pub fn sources_provider_status() -> Result<SourceProviderStatusItem> {
    let st = state()?;
    let cooling = st
        .sources
        .cooling_down_hosts()
        .into_iter()
        .map(|(h, secs)| format!("{h} ({secs}s)"))
        .collect();
    Ok(SourceProviderStatusItem {
        has_configured_providers: st.sources.has_configured_providers(),
        cooling_down_hosts: cooling,
        web_only_addons: st.sources.web_only_addons(),
    })
}

/// Fetches and validates a Stremio addon's `/manifest.json` so Settings can
/// display its name and detected resource types before saving.
pub async fn inspect_stremio_addon(url: String) -> Result<StremioAddonInfoItem> {
    let sources = state()?.sources.clone();
    run(async move {
        let info = sources.inspect_stremio_addon(&url).await?;
        Ok(StremioAddonInfoItem {
            name: info.name,
            version: info.version,
            description: info.description,
            base_url: info.base_url,
            has_stream: info.has_stream,
            has_subtitles: info.has_subtitles,
            has_catalog: info.has_catalog,
        })
    })
    .await
}

/// Validates and normalizes a single custom source URL for `kind`:
/// `"stremio"` | `"subtitle"` | `"catalog"`.
#[flutter_rust_bridge::frb(sync)]
pub fn normalize_custom_source_url(kind: String, url: String) -> Result<String> {
    match kind.trim().to_ascii_lowercase().as_str() {
        "stremio" => Ok(phoenix_sources::normalize_stremio_addon_url(&url)?),
        "subtitle" => Ok(phoenix_subtitles::normalize_stremio_subtitle_url(&url)?),
        "catalog" => Ok(phoenix_catalog::normalize_stremio_base_url(&url)?),
        other => bail!("unknown source kind: {other}"),
    }
}

/// Flexible, data-only JSON bundle schema accepted by [`import_sources_json`].
/// Unknown keys (including source kinds older versions supported) are ignored.
#[flutter_rust_bridge::frb(ignore)]
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SourcesBundleWire {
    name: Option<String>,
    #[serde(alias = "stremio_streams", alias = "streams")]
    stream_addons: Vec<String>,
    #[serde(alias = "stremio_subtitles", alias = "subtitles")]
    subtitle_addons: Vec<String>,
    enable_stremio_subtitles: Option<bool>,
    #[serde(alias = "catalog", alias = "catalog_addon")]
    custom_catalog_addon: Option<String>,
}

/// Canonical exported JSON shape produced by [`export_sources_json`].
#[flutter_rust_bridge::frb(ignore)]
#[derive(Debug, Serialize)]
struct ExportedSourcesBundle {
    stream_addons: Vec<String>,
    subtitle_addons: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    custom_catalog_addon: Option<String>,
}

fn push_unique(target: &mut Vec<String>, value: String) -> bool {
    if target.iter().any(|existing| existing == &value) {
        false
    } else {
        target.push(value);
        true
    }
}

fn merge_bundle_into_settings(
    raw_json: &str,
    settings: &mut StoredSettings,
) -> Result<SourcesImportSummary> {
    let bundle: SourcesBundleWire =
        serde_json::from_str(raw_json).map_err(|e| anyhow::anyhow!("Invalid sources JSON: {e}"))?;

    let mut stream_added = 0u32;
    for raw in bundle.stream_addons {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let norm = phoenix_sources::normalize_stremio_addon_url(trimmed)?;
        if push_unique(&mut settings.stream_addons, norm) {
            stream_added += 1;
        }
    }

    let mut sub_added = 0u32;
    for raw in bundle.subtitle_addons {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let norm = phoenix_subtitles::normalize_stremio_subtitle_url(trimmed)?;
        if push_unique(&mut settings.subtitle_addons, norm) {
            sub_added += 1;
        }
    }

    if let Some(enabled) = bundle.enable_stremio_subtitles {
        if enabled {
            if push_unique(
                &mut settings.subtitle_addons,
                phoenix_store::DEFAULT_SUBTITLE_ADDON.into(),
            ) {
                sub_added += 1;
            }
        } else {
            settings
                .subtitle_addons
                .retain(|u| !u.eq_ignore_ascii_case(phoenix_store::DEFAULT_SUBTITLE_ADDON));
        }
    }

    let mut catalog_updated = false;
    if let Some(raw_cat) = bundle.custom_catalog_addon {
        let trimmed = raw_cat.trim();
        if trimmed.is_empty() {
            if settings.custom_catalog_addon.take().is_some() {
                catalog_updated = true;
            }
        } else {
            let norm = phoenix_catalog::normalize_stremio_base_url(trimmed)?;
            if settings.custom_catalog_addon.as_deref() != Some(norm.as_str()) {
                settings.custom_catalog_addon = Some(norm);
                catalog_updated = true;
            }
        }
    }

    let total_added = stream_added + sub_added;
    let label = bundle
        .name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let message = match (total_added, catalog_updated, label) {
        (0, false, _) => "All entries from this configuration were already installed.".into(),
        (n, true, Some(name)) => {
            format!("Imported {n} source(s) and updated catalog from \"{name}\".")
        }
        (n, false, Some(name)) => format!("Imported {n} source(s) from \"{name}\"."),
        (n, true, None) => format!("Imported {n} source(s) and updated catalog."),
        (n, false, None) => format!("Imported {n} source(s)."),
    };

    Ok(SourcesImportSummary {
        stream_addons_added: stream_added,
        subtitle_addons_added: sub_added,
        catalog_updated,
        message,
    })
}

/// Whether pasted text is a JSON bundle rather than an address.
fn looks_like_json(text: &str) -> bool {
    text.starts_with('{') || text.starts_with('[')
}

/// Imports a data-only JSON sources bundle from either raw pasted JSON or an
/// `http(s)://` URL (a bare `host/path` gets `https://`), merges valid entries
/// into settings, and applies them live.
pub async fn import_sources_json(input: String) -> Result<SourcesImportSummary> {
    let trimmed = input.trim().to_owned();
    if trimmed.is_empty() {
        bail!("Paste a JSON configuration or an http(s):// bundle URL.");
    }
    let st = state()?;
    let raw_json = if looks_like_json(&trimmed) {
        trimmed
    } else {
        // A bare `host/path` gets `https://`, like a browser address bar.
        let url = phoenix_core::assume_https(&trimmed).into_owned();
        let sources = st.sources.clone();
        run(async move { Ok(sources.fetch_bundle_json(&url).await?) }).await?
    };

    let previous = st.store.load_settings();
    let mut settings = previous.clone();
    let summary = merge_bundle_into_settings(&raw_json, &mut settings)?;
    st.store.save_settings(settings.clone())?;
    apply_sources_settings(st, &previous, &settings);
    Ok(summary)
}

/// Which lists an addon goes into, from its manifest (as Settings → Sources
/// does): streams and/or subtitles; a catalog-only addon replaces the catalog;
/// one that declares none of these is added as a stream addon.
#[flutter_rust_bridge::frb(ignore)]
pub(crate) fn add_inspected_addon(
    settings: &mut StoredSettings,
    base_url: &str,
    has_stream: bool,
    has_subtitles: bool,
    has_catalog: bool,
) {
    let add = |list: &mut Vec<String>| {
        if !list.iter().any(|u| u == base_url) {
            list.push(base_url.to_owned());
        }
    };
    if has_stream {
        add(&mut settings.stream_addons);
    }
    if has_subtitles {
        add(&mut settings.subtitle_addons);
    }
    if has_catalog && !has_stream && !has_subtitles {
        settings.custom_catalog_addon = Some(base_url.to_owned());
    }
    if !has_stream && !has_subtitles && !has_catalog {
        add(&mut settings.stream_addons);
    }
}

/// Adds the addon at `url` after reading its manifest (phone setup page).
#[flutter_rust_bridge::frb(ignore)]
pub(crate) async fn add_addon_by_url(url: String) -> Result<()> {
    let st = state()?;
    let sources = st.sources.clone();
    let info = run(async move { Ok(sources.inspect_stremio_addon(&url).await?) }).await?;
    let previous = st.store.load_settings();
    let mut settings = previous.clone();
    add_inspected_addon(
        &mut settings,
        &info.base_url,
        info.has_stream,
        info.has_subtitles,
        info.has_catalog,
    );
    st.store.save_settings(settings.clone())?;
    apply_sources_settings(st, &previous, &settings);
    Ok(())
}

/// Removes an installed addon from one list (`catalog`: back to the built-in
/// catalog) and applies the change (phone setup page).
#[flutter_rust_bridge::frb(ignore)]
pub(crate) fn remove_source(kind: phoenix_phone_setup::SourceKind, url: &str) -> Result<()> {
    use phoenix_phone_setup::SourceKind;
    let st = state()?;
    let previous = st.store.load_settings();
    let mut settings = previous.clone();
    match kind {
        SourceKind::Stream => settings.stream_addons.retain(|u| u != url),
        SourceKind::Subtitles => settings.subtitle_addons.retain(|u| u != url),
        SourceKind::Catalog => {
            if settings.custom_catalog_addon.as_deref() == Some(url) {
                settings.custom_catalog_addon = None;
            }
        }
    }
    st.store.save_settings(settings.clone())?;
    apply_sources_settings(st, &previous, &settings);
    Ok(())
}

/// Serializes the user's currently configured sources & addons as a clean,
/// portable JSON string for backup or copying to another device.
#[flutter_rust_bridge::frb(sync)]
pub fn export_sources_json() -> Result<String> {
    let settings = state()?.store.load_settings();
    serialize_sources_json(&settings)
}

fn serialize_sources_json(settings: &StoredSettings) -> Result<String> {
    let bundle = ExportedSourcesBundle {
        stream_addons: settings.stream_addons.clone(),
        subtitle_addons: settings.subtitle_addons.clone(),
        custom_catalog_addon: settings.custom_catalog_addon.clone(),
    };
    Ok(serde_json::to_string_pretty(&bundle)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_addon_goes_where_its_manifest_says() {
        let mut s = StoredSettings::default();
        s.subtitle_addons.clear();
        add_inspected_addon(&mut s, "https://a.example.test", true, true, true);
        assert_eq!(s.stream_addons, ["https://a.example.test"]);
        assert_eq!(s.subtitle_addons, ["https://a.example.test"]);
        assert_eq!(s.custom_catalog_addon, None, "not catalog-only");
        add_inspected_addon(&mut s, "https://a.example.test", true, false, false);
        assert_eq!(s.stream_addons.len(), 1, "no duplicates");
        add_inspected_addon(&mut s, "https://c.example.test", false, false, true);
        assert_eq!(
            s.custom_catalog_addon.as_deref(),
            Some("https://c.example.test")
        );
        add_inspected_addon(&mut s, "https://x.example.test", false, false, false);
        assert_eq!(
            s.stream_addons.last().map(String::as_str),
            Some("https://x.example.test")
        );
    }

    #[test]
    fn json_text_is_not_mistaken_for_an_address() {
        assert!(looks_like_json(r#"{"stream_addons":[]}"#));
        assert!(looks_like_json("[]"));
        assert!(!looks_like_json("bundle.example.test/sources.json"));
        assert!(!looks_like_json("https://bundle.example.test/sources.json"));
    }

    #[test]
    fn imports_aliases_normalizes_urls_and_deduplicates() {
        let raw = r#"{
            "name": "My Setup",
            "stremio_streams": [
                "stremio://stream.example.test/manifest.json",
                "https://stream.example.test/"
            ],
            "stremio_subtitles": ["https://subs.example.test/manifest.json"],
            "catalog": "https://catalog.example.test/manifest.json",
            "catalog_mirrors": ["https://old.example.test"],
            "enable_stremio_subtitles": false
        }"#;
        let mut settings = StoredSettings::default();
        let summary = merge_bundle_into_settings(raw, &mut settings).unwrap();
        assert_eq!(summary.stream_addons_added, 1);
        assert_eq!(summary.subtitle_addons_added, 1);
        assert!(summary.catalog_updated);
        assert_eq!(settings.stream_addons, vec!["https://stream.example.test"]);
        assert_eq!(settings.subtitle_addons, vec!["https://subs.example.test"]);
        assert_eq!(
            settings.custom_catalog_addon.as_deref(),
            Some("https://catalog.example.test")
        );
        // Keys from removed source kinds are ignored, not imported.
        assert!(!serialize_sources_json(&settings)
            .unwrap()
            .contains("old.example.test"));

        // Re-importing the exact exported JSON adds zero duplicates.
        let exported = serialize_sources_json(&settings).unwrap();
        let again = merge_bundle_into_settings(&exported, &mut settings).unwrap();
        assert_eq!(again.stream_addons_added, 0);
        assert_eq!(again.subtitle_addons_added, 0);
        assert!(!again.catalog_updated);
    }

    #[test]
    fn rejects_invalid_urls_in_bundle() {
        let mut settings = StoredSettings::default();
        let bad = r#"{"stream_addons": ["javascript:alert(1)"]}"#;
        assert!(merge_bundle_into_settings(bad, &mut settings).is_err());

        let bad_creds = r#"{"stream_addons": ["https://user:pass@addon.example.test"]}"#;
        assert!(merge_bundle_into_settings(bad_creds, &mut settings).is_err());
    }
}
