//! What each device turned out to need. A cast that only played after moving down
//! the Direct → Remux → Full ladder is remembered by device and kind of file, so the
//! next file of that kind on that device starts at the step that played, without the
//! failed tries (each costs the viewer several seconds).

use phoenix_transcode::{Level, MediaInfo};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Learned starting steps, kept in a small JSON file when one is given.
#[derive(Debug, Default)]
pub(crate) struct DeviceMemory {
    path: Option<PathBuf>,
    /// `"<device id>|<kind of file>"` → the step that played.
    learned: BTreeMap<String, String>,
}

impl DeviceMemory {
    /// Reads what was learned before from `path` (a missing or broken file is empty).
    pub(crate) fn open(path: PathBuf) -> Self {
        let learned = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        Self {
            path: Some(path),
            learned,
        }
    }

    /// The step a file like `info` played at on `device` before, if it needed one.
    pub(crate) fn start_level(&self, device: &str, info: &MediaInfo) -> Option<Level> {
        self.learned
            .get(&key(device, info))
            .and_then(|l| parse_level(l))
    }

    /// Remembers that a file like `info` played at `level` on `device`.
    pub(crate) fn learn(&mut self, device: &str, info: &MediaInfo, level: Level) {
        let key = key(device, info);
        let value = level_name(level).to_owned();
        if self.learned.get(&key) == Some(&value) {
            return;
        }
        tracing::info!(%key, ?level, "remembering what this device needs");
        self.learned.insert(key, value);
        self.save();
    }

    fn save(&self) {
        let Some(path) = &self.path else {
            return;
        };
        let Ok(json) = serde_json::to_vec_pretty(&self.learned) else {
            return;
        };
        // Write then rename: a crash mid-write never leaves a half file behind.
        let tmp = path.with_extension("json.tmp");
        let saved = std::fs::write(&tmp, json).and_then(|()| std::fs::rename(&tmp, path));
        if let Err(e) = saved {
            tracing::debug!(error = %e, "could not save what cast devices need");
        }
    }
}

/// Device and kind of file: container, video (codec, 10-bit, taller than 1080p, HDR)
/// and main audio (codec, surround). Files alike in these behave alike on a device.
fn key(device: &str, info: &MediaInfo) -> String {
    let container = if info.is_mp4() {
        "mp4"
    } else if info.is_mpegts() {
        "ts"
    } else {
        info.format_name.split(',').next().unwrap_or("other")
    };
    let video = info.video.as_ref().map_or_else(
        || "none".to_owned(),
        |v| {
            let mut s = v.codec.clone();
            if v.is_10bit_420() {
                s.push_str("+10bit");
            }
            if v.height > 1088 {
                s.push_str("+4k");
            }
            if v.is_hdr() {
                s.push_str("+hdr");
            }
            s
        },
    );
    let audio = info.main_audio().map_or_else(
        || "none".to_owned(),
        |a| {
            if a.channels > 2 {
                format!("{}+surround", a.codec)
            } else {
                a.codec.clone()
            }
        },
    );
    format!("{device}|{container}|{video}|{audio}")
}

fn level_name(level: Level) -> &'static str {
    match level {
        Level::Direct => "direct",
        Level::Remux => "remux",
        Level::Full => "full",
    }
}

fn parse_level(name: &str) -> Option<Level> {
    match name {
        "direct" => Some(Level::Direct),
        "remux" => Some(Level::Remux),
        "full" => Some(Level::Full),
        _ => None,
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use phoenix_transcode::probe::{AudioInfo, VideoInfo};

    fn film(audio_channels: u32) -> MediaInfo {
        MediaInfo {
            format_name: "mov,mp4,m4a,3gp,3g2,mj2".into(),
            duration_secs: Some(5400.0),
            video: Some(VideoInfo {
                index: 0,
                codec: "hevc".into(),
                pix_fmt: Some("yuv420p10le".into()),
                height: 2160,
                color_transfer: None,
            }),
            audio: vec![AudioInfo {
                index: 1,
                codec: "aac".into(),
                default: true,
                channels: audio_channels,
            }],
            keyframes: None,
        }
    }

    #[test]
    fn a_learned_step_is_kept_per_device_and_kind_of_file_across_runs() {
        let dir = std::env::temp_dir().join(format!("phoenix-cast-memory-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("cast-devices.json");
        let _ = std::fs::remove_file(&path);

        let mut memory = DeviceMemory::open(path.clone());
        assert_eq!(memory.start_level("chromecast:tv", &film(6)), None);
        memory.learn("chromecast:tv", &film(6), Level::Full);

        let again = DeviceMemory::open(path.clone());
        assert_eq!(
            again.start_level("chromecast:tv", &film(6)),
            Some(Level::Full)
        );
        // Another device, or the same video with stereo sound, is not the same case.
        assert_eq!(again.start_level("chromecast:other", &film(6)), None);
        assert_eq!(again.start_level("chromecast:tv", &film(2)), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_kind_of_file_names_what_devices_differ_on() {
        assert_eq!(key("d", &film(6)), "d|mp4|hevc+10bit+4k|aac+surround");
        assert_eq!(key("d", &film(2)), "d|mp4|hevc+10bit+4k|aac");
    }
}
