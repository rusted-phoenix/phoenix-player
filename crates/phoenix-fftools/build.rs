//! Links the in-app FFmpeg when a build of it is there for the target:
//! `tools/build-ffmpeg-ios.sh` puts it in `third_party/ffmpeg/ios/<target>/`, or
//! `PHOENIX_FFTOOLS_DIR` names a folder (test builds, e.g. Android with
//! `tools/build-ffmpeg-android.sh --in-app`). The folder's `link.txt` lists what to link,
//! one `cargo::rustc-link-lib` value per line. Without one the crate builds empty and
//! `LINKED` is false.

use std::path::PathBuf;

fn main() {
    println!("cargo::rustc-check-cfg=cfg(phoenix_fftools)");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-env-changed=PHOENIX_FFTOOLS_DIR");
    let os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target = std::env::var("TARGET").unwrap_or_default();
    let dir = match std::env::var_os("PHOENIX_FFTOOLS_DIR") {
        Some(dir) => PathBuf::from(dir),
        None if os == "ios" => PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../third_party/ffmpeg/ios")
            .join(&target),
        None => return,
    };
    let list = dir.join("link.txt");
    println!("cargo::rerun-if-changed={}", list.display());
    let Ok(list) = std::fs::read_to_string(&list) else {
        return;
    };
    println!("cargo::rustc-link-search=native={}", dir.display());
    for lib in list
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
    {
        println!("cargo::rustc-link-lib={lib}");
    }
    println!("cargo::rustc-cfg=phoenix_fftools");
}
