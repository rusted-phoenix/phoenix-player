//! In-app updates (ADR 0032): pick the platform's release file, check the signed
//! update list (`phoenix-update.json` + `.sig`) with the key built into the app, and
//! download the file while hashing it. Running the downloaded installer is the app's
//! job (Windows: the Inno Setup installer, Android: the system package installer);
//! macOS uses Sparkle with the `appcast.xml` asset instead.

use crate::{Release, ReleaseAsset, UpdateError, Version};
use base64::Engine as _;
use serde::Deserialize;
use sha2::{Digest as _, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

/// Public half of the update signing key (raw Ed25519 key, base64). The private half is
/// the `UPDATE_SIGNING_KEY` repository secret (`tools/new-update-key.ps1`). Also in the
/// macOS `Info.plist` as `SUPublicEDKey`.
pub const UPDATE_PUBLIC_KEY: &str = "wE/br2yCBrjqecV7Tq0d9hvil9vDQph11Bn4wjd4fyU=";

/// Release asset listing every file's size and SHA-256 (`tools/update-manifest.sh`).
pub const MANIFEST_ASSET: &str = "phoenix-update.json";

/// Release asset with the base64 Ed25519 signature of [`MANIFEST_ASSET`].
pub const SIGNATURE_ASSET: &str = "phoenix-update.json.sig";

/// Release asset with the Sparkle feed for macOS.
pub const APPCAST_ASSET: &str = "appcast.xml";

/// Inno Setup's uninstaller sits next to the exe of an installed (not portable) copy.
const WINDOWS_UNINSTALLER: &str = "unins000.exe";

/// The update list is a few hundred bytes; anything far bigger is not ours.
const MAX_MANIFEST_BYTES: usize = 64 * 1024;

/// Generic client name, as for the update check.
const USER_AGENT: &str = "phoenix-player";

/// How a newer release can be installed on this device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstallMethod {
    /// Only by hand: open the release page.
    ReleasePage,
    /// Download the Inno Setup installer and run it silently.
    WindowsInstaller,
    /// Download the APK and hand it to Android's package installer.
    AndroidPackage,
    /// Let Sparkle (macOS) download and install the `.dmg` from `appcast.xml`.
    Sparkle,
}

/// The release file this build installs from, by OS and CPU
/// ([`std::env::consts::OS`] / [`std::env::consts::ARCH`]). `None`: no in-app install.
pub fn platform_asset(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("windows", "x86_64") => Some("Phoenix-windows-x64-setup.exe"),
        ("android", "aarch64") => Some("Phoenix-android-arm64-v8a.apk"),
        ("android", "arm") => Some("Phoenix-android-armeabi-v7a.apk"),
        _ => None,
    }
}

/// Whether `exe` belongs to a copy installed by the Windows installer (the portable
/// zip has no uninstaller, and an installer run would not update it).
pub fn is_installed_windows_copy(exe: &Path) -> bool {
    exe.parent()
        .is_some_and(|dir| dir.join(WINDOWS_UNINSTALLER).is_file())
}

/// How `release` can be installed on `os` / `arch`. `installed_copy` is
/// [`is_installed_windows_copy`] on Windows (ignored elsewhere).
pub fn install_method(
    release: &Release,
    os: &str,
    arch: &str,
    installed_copy: bool,
) -> InstallMethod {
    let signed =
        release.asset(MANIFEST_ASSET).is_some() && release.asset(SIGNATURE_ASSET).is_some();
    let has_file = platform_asset(os, arch).is_some_and(|name| release.asset(name).is_some());
    match os {
        "macos" if release.asset(APPCAST_ASSET).is_some() => InstallMethod::Sparkle,
        "windows" if installed_copy && signed && has_file => InstallMethod::WindowsInstaller,
        "android" if signed && has_file => InstallMethod::AndroidPackage,
        _ => InstallMethod::ReleasePage,
    }
}

/// The signed list of release files.
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct UpdateManifest {
    /// Release version (`1.2.3`), so an older signed list can't pass as a newer release.
    pub version: String,
    /// File name → size and checksum.
    pub files: BTreeMap<String, ManifestFile>,
}

/// One file in [`UpdateManifest`].
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct ManifestFile {
    /// Size in bytes.
    pub size: u64,
    /// SHA-256, lowercase hex.
    pub sha256: String,
}

/// Checks the Ed25519 `signature` (base64, surrounding whitespace ignored) of
/// `manifest` with `public_key` (raw 32-byte key, base64) and parses it.
pub fn verify_manifest(
    manifest: &[u8],
    signature: &str,
    public_key: &str,
) -> Result<UpdateManifest, UpdateError> {
    let b64 = base64::engine::general_purpose::STANDARD;
    let key = b64
        .decode(public_key.trim())
        .map_err(|_| UpdateError::Signature)?;
    let sig = b64
        .decode(signature.trim())
        .map_err(|_| UpdateError::Signature)?;
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
        .verify(manifest, &sig)
        .map_err(|_| UpdateError::Signature)?;
    Ok(serde_json::from_slice(manifest)?)
}

/// A verified file to download: what the signed list promises about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdatePackage {
    /// Release version.
    pub version: Version,
    /// File name (`Phoenix-windows-x64-setup.exe`).
    pub name: String,
    /// Download URL.
    pub url: String,
    /// Size in bytes.
    pub size: u64,
    /// SHA-256.
    pub sha256: [u8; 32],
}

/// Matches the verified `manifest` against `release` and picks `asset`.
pub fn package_from(
    release: &Release,
    manifest: &UpdateManifest,
    asset: &str,
    allowed_prefix: &str,
) -> Result<UpdatePackage, UpdateError> {
    if Version::parse(&manifest.version) != Some(release.version) || manifest.version.contains('+')
    {
        return Err(UpdateError::Manifest(format!(
            "update list is for {}, release is {}",
            manifest.version, release.version
        )));
    }
    let entry = manifest
        .files
        .get(asset)
        .ok_or_else(|| UpdateError::Manifest(format!("{asset} is not in the update list")))?;
    let file = release.asset(asset).ok_or(UpdateError::NoAsset)?;
    if !file.url.starts_with(allowed_prefix) {
        return Err(UpdateError::Manifest(format!(
            "download address {} is not allowed",
            file.url
        )));
    }
    if file.size != 0 && file.size != entry.size {
        return Err(UpdateError::Manifest(format!(
            "{asset} is {} bytes, the update list says {}",
            file.size, entry.size
        )));
    }
    Ok(UpdatePackage {
        version: release.version,
        name: asset.to_owned(),
        url: file.url.clone(),
        size: entry.size,
        sha256: parse_sha256(&entry.sha256)
            .ok_or_else(|| UpdateError::Manifest(format!("bad SHA-256 for {asset}")))?,
    })
}

fn parse_sha256(hex: &str) -> Option<[u8; 32]> {
    let hex = hex.trim().as_bytes();
    if hex.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (byte, pair) in out.iter_mut().zip(hex.chunks_exact(2)) {
        let digit = |c: u8| (c as char).to_digit(16);
        *byte = u8::try_from(digit(pair[0])? * 16 + digit(pair[1])?).ok()?;
    }
    Some(out)
}

/// Downloads verified update files.
#[derive(Debug, Clone)]
pub struct UpdateDownloader {
    client: reqwest::Client,
    allowed_prefix: String,
    public_key: String,
}

impl UpdateDownloader {
    /// Downloads from github.com, checked with [`UPDATE_PUBLIC_KEY`]; with the loopback
    /// test API from `PHOENIX_UPDATE_API` (see `GitHubReleases::from_env`) it also
    /// allows downloads from there. The signature is checked either way.
    pub fn from_env() -> Result<Self, UpdateError> {
        let prefix = crate::api_override().unwrap_or_else(|| crate::RELEASE_PAGE_PREFIX.to_owned());
        Self::with_options(&prefix, UPDATE_PUBLIC_KEY)
    }

    /// Downloads only from URLs starting with `allowed_prefix`, trusting `public_key`.
    pub fn with_options(allowed_prefix: &str, public_key: &str) -> Result<Self, UpdateError> {
        // No total timeout: an installer is 100+ MB. A stalled connection still fails.
        let client = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(Duration::from_secs(60))
            .build()?;
        Ok(Self {
            client,
            allowed_prefix: allowed_prefix.to_owned(),
            public_key: public_key.to_owned(),
        })
    }

    /// Fetches and verifies the signed update list of `release` and returns `asset`'s
    /// entry. Fails when the signature, the version or the file doesn't match.
    pub async fn verified_package(
        &self,
        release: &Release,
        asset: &str,
    ) -> Result<UpdatePackage, UpdateError> {
        let manifest = self.small_asset(release, MANIFEST_ASSET).await?;
        let signature = self.small_asset(release, SIGNATURE_ASSET).await?;
        let signature = String::from_utf8(signature).map_err(|_| UpdateError::Signature)?;
        let manifest = verify_manifest(&manifest, &signature, &self.public_key)?;
        package_from(release, &manifest, asset, &self.allowed_prefix)
    }

    async fn small_asset(&self, release: &Release, name: &str) -> Result<Vec<u8>, UpdateError> {
        let asset = release.asset(name).ok_or(UpdateError::NoAsset)?;
        if !asset.url.starts_with(&self.allowed_prefix) {
            return Err(UpdateError::Manifest(format!(
                "download address {} is not allowed",
                asset.url
            )));
        }
        let mut response = self.client.get(&asset.url).send().await?;
        if !response.status().is_success() {
            return Err(UpdateError::Status(response.status().as_u16()));
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            body.extend_from_slice(&chunk);
            if body.len() > MAX_MANIFEST_BYTES {
                return Err(UpdateError::Manifest(format!("{name} is too big")));
            }
        }
        Ok(body)
    }

    /// Downloads `package` into `dir` and returns the file's path once its size and
    /// SHA-256 match. A file already there that matches is reused. `progress` gets
    /// (bytes so far, total bytes).
    pub async fn download(
        &self,
        package: &UpdatePackage,
        dir: &Path,
        progress: &mut (dyn FnMut(u64, u64) + Send),
    ) -> Result<PathBuf, UpdateError> {
        if package.name.contains(['/', '\\']) || package.name.starts_with('.') {
            return Err(UpdateError::Manifest(format!(
                "bad file name {}",
                package.name
            )));
        }
        tokio::fs::create_dir_all(dir).await?;
        let target = dir.join(&package.name);
        if file_matches(&target, package).await? {
            progress(package.size, package.size);
            return Ok(target);
        }
        let partial = dir.join(format!("{}.part", package.name));
        let result = self.fetch_to(package, &partial, progress).await;
        if result.is_err() {
            let _ = tokio::fs::remove_file(&partial).await;
        }
        result?;
        tokio::fs::rename(&partial, &target).await?;
        Ok(target)
    }

    async fn fetch_to(
        &self,
        package: &UpdatePackage,
        path: &Path,
        progress: &mut (dyn FnMut(u64, u64) + Send),
    ) -> Result<(), UpdateError> {
        if !package.url.starts_with(&self.allowed_prefix) {
            return Err(UpdateError::Manifest(format!(
                "download address {} is not allowed",
                package.url
            )));
        }
        let mut response = self.client.get(&package.url).send().await?;
        if !response.status().is_success() {
            return Err(UpdateError::Status(response.status().as_u16()));
        }
        let mut file = tokio::fs::File::create(path).await?;
        let mut hasher = Sha256::new();
        let mut done = 0u64;
        progress(0, package.size);
        while let Some(chunk) = response.chunk().await? {
            done += chunk.len() as u64;
            if done > package.size {
                return Err(UpdateError::Mismatch);
            }
            hasher.update(&chunk);
            file.write_all(&chunk).await?;
            progress(done, package.size);
        }
        file.flush().await?;
        file.sync_all().await?;
        if done != package.size || hasher.finalize().as_slice() != package.sha256 {
            return Err(UpdateError::Mismatch);
        }
        Ok(())
    }
}

/// Whether `path` exists with `package`'s size and SHA-256.
async fn file_matches(path: &Path, package: &UpdatePackage) -> Result<bool, UpdateError> {
    let mut file = match tokio::fs::File::open(path).await {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e.into()),
    };
    if file.metadata().await?.len() != package.size {
        return Ok(false);
    }
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 1 << 16];
    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hasher.finalize().as_slice() == package.sha256)
}

impl Release {
    /// The release file called `name`.
    pub fn asset(&self, name: &str) -> Option<&ReleaseAsset> {
        self.assets.iter().find(|a| a.name == name)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use ring::signature::KeyPair as _;

    struct Signer {
        pair: ring::signature::Ed25519KeyPair,
    }

    impl Signer {
        fn new() -> Self {
            let rng = ring::rand::SystemRandom::new();
            let pkcs8 = ring::signature::Ed25519KeyPair::generate_pkcs8(&rng).unwrap();
            Self {
                pair: ring::signature::Ed25519KeyPair::from_pkcs8(pkcs8.as_ref()).unwrap(),
            }
        }
        fn public(&self) -> String {
            base64::engine::general_purpose::STANDARD.encode(self.pair.public_key().as_ref())
        }
        fn sign(&self, msg: &[u8]) -> String {
            base64::engine::general_purpose::STANDARD.encode(self.pair.sign(msg).as_ref())
        }
    }

    fn sha_hex(data: &[u8]) -> String {
        Sha256::digest(data)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    fn manifest_json(version: &str, name: &str, data: &[u8]) -> String {
        serde_json::json!({
            "version": version,
            "files": { name: { "size": data.len(), "sha256": sha_hex(data) } }
        })
        .to_string()
    }

    fn release(version: &str, base: &str, names: &[&str]) -> Release {
        Release {
            version: Version::parse(version).unwrap(),
            tag: format!("v{version}"),
            url: format!("https://github.com/example/app/releases/tag/v{version}"),
            published_at: None,
            notes: None,
            assets: names
                .iter()
                .map(|name| ReleaseAsset {
                    name: (*name).to_owned(),
                    url: format!("{base}/download/{name}"),
                    size: 0,
                })
                .collect(),
        }
    }

    const SETUP: &str = "Phoenix-windows-x64-setup.exe";

    #[test]
    fn picks_the_file_for_this_platform() {
        assert_eq!(platform_asset("windows", "x86_64"), Some(SETUP));
        assert_eq!(
            platform_asset("android", "aarch64"),
            Some("Phoenix-android-arm64-v8a.apk")
        );
        assert_eq!(
            platform_asset("android", "arm"),
            Some("Phoenix-android-armeabi-v7a.apk")
        );
        assert_eq!(platform_asset("android", "x86_64"), None);
        assert_eq!(platform_asset("windows", "aarch64"), None);
        assert_eq!(platform_asset("macos", "aarch64"), None);
        assert_eq!(platform_asset("ios", "aarch64"), None);
    }

    #[test]
    fn chooses_how_to_install() {
        let all = [
            MANIFEST_ASSET,
            SIGNATURE_ASSET,
            APPCAST_ASSET,
            SETUP,
            "Phoenix-android-arm64-v8a.apk",
        ];
        let full = release("1.3.0", "https://github.com/x", &all);
        assert_eq!(
            install_method(&full, "windows", "x86_64", true),
            InstallMethod::WindowsInstaller
        );
        // Portable zip copy: the installer would not update it.
        assert_eq!(
            install_method(&full, "windows", "x86_64", false),
            InstallMethod::ReleasePage
        );
        assert_eq!(
            install_method(&full, "android", "aarch64", false),
            InstallMethod::AndroidPackage
        );
        // No armeabi-v7a APK in this release.
        assert_eq!(
            install_method(&full, "android", "arm", false),
            InstallMethod::ReleasePage
        );
        assert_eq!(
            install_method(&full, "macos", "aarch64", false),
            InstallMethod::Sparkle
        );
        assert_eq!(
            install_method(&full, "ios", "aarch64", false),
            InstallMethod::ReleasePage
        );
        // Releases from before signed update lists: link only.
        let old = release("1.3.0", "https://github.com/x", &[SETUP]);
        assert_eq!(
            install_method(&old, "windows", "x86_64", true),
            InstallMethod::ReleasePage
        );
        assert_eq!(
            install_method(&old, "macos", "aarch64", false),
            InstallMethod::ReleasePage
        );
    }

    #[test]
    fn detects_an_installed_windows_copy() {
        let dir = std::env::temp_dir().join(format!("phoenix-update-copy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let exe = dir.join("phoenix.exe");
        assert!(!is_installed_windows_copy(&exe));
        std::fs::write(dir.join(WINDOWS_UNINSTALLER), b"x").unwrap();
        assert!(is_installed_windows_copy(&exe));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn accepts_only_lists_signed_with_the_key() {
        let signer = Signer::new();
        let json = manifest_json("1.3.0", SETUP, b"installer");
        let parsed = verify_manifest(
            json.as_bytes(),
            &signer.sign(json.as_bytes()),
            &signer.public(),
        )
        .unwrap();
        assert_eq!(parsed.version, "1.3.0");
        // Signature with trailing newline, as `base64` writes it.
        let sig = format!("{}\n", signer.sign(json.as_bytes()));
        assert!(verify_manifest(json.as_bytes(), &sig, &signer.public()).is_ok());

        let tampered = json.replace("1.3.0", "1.4.0");
        assert!(matches!(
            verify_manifest(
                tampered.as_bytes(),
                &signer.sign(json.as_bytes()),
                &signer.public()
            ),
            Err(UpdateError::Signature)
        ));
        let other = Signer::new();
        assert!(matches!(
            verify_manifest(
                json.as_bytes(),
                &other.sign(json.as_bytes()),
                &signer.public()
            ),
            Err(UpdateError::Signature)
        ));
        assert!(matches!(
            verify_manifest(json.as_bytes(), "not base64!", &signer.public()),
            Err(UpdateError::Signature)
        ));
    }

    /// Signed by `tools/update-manifest.sh` (OpenSSL) with the real release key, so
    /// the script's signatures and the built-in public key fit together.
    #[test]
    fn verifies_a_list_signed_by_the_release_script() {
        let json = include_bytes!("../tests/fixtures/update_manifest_signed.json");
        let sig = include_str!("../tests/fixtures/update_manifest_signed.json.sig");
        let list = verify_manifest(json, sig, UPDATE_PUBLIC_KEY).unwrap();
        assert_eq!(list.version, "0.0.1");
        assert_eq!(list.files.len(), 4);
        assert_eq!(list.files["Phoenix-windows-x64-setup.exe"].size, 7);
        let mut changed = json.to_vec();
        changed[20] ^= 1;
        assert!(verify_manifest(&changed, sig, UPDATE_PUBLIC_KEY).is_err());
    }

    #[test]
    fn the_built_in_key_is_a_valid_ed25519_key() {
        let raw = base64::engine::general_purpose::STANDARD
            .decode(UPDATE_PUBLIC_KEY)
            .unwrap();
        assert_eq!(raw.len(), 32);
    }

    #[test]
    fn binds_the_list_to_the_release() {
        let base = "https://github.com/x";
        let rel = release("1.3.0", base, &[SETUP]);
        let list: UpdateManifest =
            serde_json::from_str(&manifest_json("1.3.0", SETUP, b"installer")).unwrap();
        let pkg = package_from(&rel, &list, SETUP, "https://github.com/").unwrap();
        assert_eq!(pkg.size, 9);
        assert_eq!(pkg.url, format!("{base}/download/{SETUP}"));

        // An older signed list replayed for a newer release.
        let old: UpdateManifest =
            serde_json::from_str(&manifest_json("1.2.0", SETUP, b"installer")).unwrap();
        assert!(matches!(
            package_from(&rel, &old, SETUP, "https://github.com/"),
            Err(UpdateError::Manifest(_))
        ));
        // File not in the list, file not in the release, download elsewhere.
        assert!(
            package_from(
                &rel,
                &list,
                "Phoenix-android-arm64-v8a.apk",
                "https://github.com/"
            )
            .is_err()
        );
        let no_file = release("1.3.0", base, &[]);
        assert!(matches!(
            package_from(&no_file, &list, SETUP, "https://github.com/"),
            Err(UpdateError::NoAsset)
        ));
        let elsewhere = release("1.3.0", "https://downloads.example.test", &[SETUP]);
        assert!(package_from(&elsewhere, &list, SETUP, "https://github.com/").is_err());
        // GitHub's own size disagrees with the list.
        let mut sized = rel.clone();
        sized.assets[0].size = 10;
        assert!(package_from(&sized, &list, SETUP, "https://github.com/").is_err());
    }

    #[test]
    fn parses_hex_checksums() {
        let hex = sha_hex(b"abc");
        assert_eq!(
            parse_sha256(&hex).unwrap().as_slice(),
            Sha256::digest(b"abc").as_slice()
        );
        assert_eq!(parse_sha256(&hex.to_uppercase()), parse_sha256(&hex));
        assert!(parse_sha256(&hex[..62]).is_none());
        assert!(parse_sha256(&format!("{}zz", &hex[..62])).is_none());
    }

    /// Local stand-in for GitHub's download host.
    async fn serve(files: Vec<(&'static str, Vec<u8>)>) -> String {
        let mut app = axum::Router::new();
        for (name, body) in files {
            app = app.route(
                &format!("/download/{name}"),
                axum::routing::get(move || {
                    let body = body.clone();
                    async move { body }
                }),
            );
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, app).await });
        format!("http://{addr}")
    }

    fn temp_dir(tag: &str) -> PathBuf {
        std::env::temp_dir().join(format!("phoenix-update-{tag}-{}", std::process::id()))
    }

    #[tokio::test]
    async fn downloads_and_verifies_an_update() {
        let signer = Signer::new();
        let installer = b"pretend installer bytes".repeat(5000);
        let json = manifest_json("1.3.0", SETUP, &installer);
        let sig = signer.sign(json.as_bytes());
        let base = serve(vec![
            (MANIFEST_ASSET, json.into_bytes()),
            (SIGNATURE_ASSET, sig.into_bytes()),
            (SETUP, installer.clone()),
        ])
        .await;
        let rel = release("1.3.0", &base, &[MANIFEST_ASSET, SIGNATURE_ASSET, SETUP]);
        let downloader = UpdateDownloader::with_options(&base, &signer.public()).unwrap();
        let pkg = downloader.verified_package(&rel, SETUP).await.unwrap();

        let dir = temp_dir("ok");
        let _ = std::fs::remove_dir_all(&dir);
        let mut last = (0, 0);
        let path = downloader
            .download(&pkg, &dir, &mut |done, total| last = (done, total))
            .await
            .unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), installer);
        assert_eq!(last, (installer.len() as u64, installer.len() as u64));
        assert!(!dir.join(format!("{SETUP}.part")).exists());
        // A second run reuses the verified file.
        let again = downloader
            .download(&pkg, &dir, &mut |_, _| {})
            .await
            .unwrap();
        assert_eq!(again, path);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn refuses_a_swapped_file() {
        let signer = Signer::new();
        let json = manifest_json("1.3.0", SETUP, b"the real installer");
        let sig = signer.sign(json.as_bytes());
        let base = serve(vec![
            (MANIFEST_ASSET, json.into_bytes()),
            (SIGNATURE_ASSET, sig.into_bytes()),
            (SETUP, b"an evil installer!".to_vec()),
        ])
        .await;
        let rel = release("1.3.0", &base, &[MANIFEST_ASSET, SIGNATURE_ASSET, SETUP]);
        let downloader = UpdateDownloader::with_options(&base, &signer.public()).unwrap();
        let pkg = downloader.verified_package(&rel, SETUP).await.unwrap();
        let dir = temp_dir("swap");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(matches!(
            downloader.download(&pkg, &dir, &mut |_, _| {}).await,
            Err(UpdateError::Mismatch)
        ));
        assert!(!dir.join(SETUP).exists());
        assert!(!dir.join(format!("{SETUP}.part")).exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[tokio::test]
    async fn refuses_a_list_signed_with_another_key() {
        let signer = Signer::new();
        let json = manifest_json("1.3.0", SETUP, b"x");
        let sig = Signer::new().sign(json.as_bytes());
        let base = serve(vec![
            (MANIFEST_ASSET, json.into_bytes()),
            (SIGNATURE_ASSET, sig.into_bytes()),
        ])
        .await;
        let rel = release("1.3.0", &base, &[MANIFEST_ASSET, SIGNATURE_ASSET, SETUP]);
        let downloader = UpdateDownloader::with_options(&base, &signer.public()).unwrap();
        assert!(matches!(
            downloader.verified_package(&rel, SETUP).await,
            Err(UpdateError::Signature)
        ));
    }
}
