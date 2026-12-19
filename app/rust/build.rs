//! Embeds account API keys at compile time so they never live in the repo.
//!
//! Order: environment variables (CI) → `<repo>/secrets.json` (git-ignored,
//! copy of `secrets.example.json`) → empty (feature shows "not configured").

use std::path::PathBuf;

const KEYS: [(&str, &str); 3] = [
    ("PHOENIX_TRAKT_CLIENT_ID", "trakt_client_id"),
    ("PHOENIX_OPENSUBTITLES_API_KEY", "opensubtitles_api_key"),
    // TMDB API Read Access Token (sent only as a Bearer header).
    ("PHOENIX_TMDB_TOKEN", "tmdb_token"),
];

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    // Copy only the public numeric version. Never include a build suffix,
    // environment metadata or unchecked lines from the package manifest.
    let pubspec = manifest.join("..").join("pubspec.yaml");
    println!("cargo:rerun-if-changed={}", pubspec.display());
    let package = std::fs::read_to_string(pubspec).unwrap_or_default();
    let version = package
        .lines()
        .find_map(|line| line.strip_prefix("version: "))
        .and_then(|version| version.split('+').next())
        .filter(|version| {
            version.split('.').count() == 3
                && version.split('.').all(|part| {
                    !part.is_empty() && part.len() <= 5 && part.bytes().all(|b| b.is_ascii_digit())
                })
        })
        .unwrap_or("unknown");
    println!("cargo:rustc-env=PHOENIX_APP_VERSION={version}");

    let secrets_path = manifest.join("..").join("..").join("secrets.json");
    println!("cargo:rerun-if-changed={}", secrets_path.display());
    let file: serde_json::Value = std::fs::read_to_string(&secrets_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(serde_json::Value::Null);
    for (env, field) in KEYS {
        println!("cargo:rerun-if-env-changed={env}");
        let value = std::env::var(env)
            .ok()
            .filter(|v| !v.trim().is_empty())
            .or_else(|| file[field].as_str().map(str::to_owned))
            .unwrap_or_default();
        println!("cargo:rustc-env={env}={}", value.trim());
    }
}
