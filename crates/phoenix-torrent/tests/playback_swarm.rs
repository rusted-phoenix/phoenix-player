//! Start, seek and stall times of a stream on a loopback swarm of scripted peers.
//! `bench` prints a table; the tests that run by default pin what must not regress.

#![allow(clippy::unwrap_used, clippy::expect_used, missing_docs)]

mod swarm;

use phoenix_core::FileHint;
use phoenix_torrent::{EngineConfig, RqbitEngine, StreamHandle, TorrentEngine, TorrentInput};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use swarm::{Film, Habits, KIB, MIB, Served, first_announce, free_port, hash_bytes, spawn_peer};

/// A swarm and the video it serves.
struct Scene {
    name: &'static str,
    size: u64,
    piece: u64,
    /// Video bitrate in KiB/s.
    video: u64,
    peers: Vec<Habits>,
}

fn many(n: usize, h: Habits) -> Vec<Habits> {
    vec![h; n]
}

fn scenes() -> Vec<Scene> {
    let ms = Duration::from_millis;
    let good = Habits::good;
    let mixed = || [many(8, good(150)), many(8, good(400)), many(4, good(1500))].concat();
    let far = |kib_s| Habits {
        delay: ms(150),
        ..good(kib_s)
    };
    vec![
        Scene {
            name: "mixed",
            size: 1024 * MIB,
            piece: 4 * MIB,
            video: 900,
            peers: mixed(),
        },
        Scene {
            name: "equal",
            size: 1024 * MIB,
            piece: 4 * MIB,
            video: 900,
            peers: many(20, good(500)),
        },
        Scene {
            name: "4k",
            size: 2048 * MIB,
            piece: 16 * MIB,
            video: 5000,
            peers: mixed(),
        },
        Scene {
            name: "slow",
            size: 1024 * MIB,
            piece: 2 * MIB,
            video: 700,
            peers: [many(6, good(60)), many(3, good(150)), many(1, good(300))].concat(),
        },
        Scene {
            name: "far",
            size: 1024 * MIB,
            piece: 4 * MIB,
            video: 900,
            peers: many(3, far(4000)),
        },
        Scene {
            name: "seedbox",
            size: 2048 * MIB,
            piece: 4 * MIB,
            video: 1500,
            peers: [many(15, good(50)), many(1, good(15000))].concat(),
        },
        Scene {
            name: "gigabit",
            size: 4096 * MIB,
            piece: 2 * MIB,
            video: 900,
            peers: many(60, good(2500)),
        },
        Scene {
            name: "flaky",
            size: 1024 * MIB,
            piece: 4 * MIB,
            video: 900,
            peers: [
                many(
                    5,
                    Habits {
                        silent_after: Some(40),
                        ..good(800)
                    },
                ),
                many(
                    5,
                    Habits {
                        choke_every: Some((ms(4000), ms(8000))),
                        ..good(800)
                    },
                ),
                many(6, good(400)),
                many(2, good(1500)),
            ]
            .concat(),
        },
        Scene {
            name: "partial",
            size: 1024 * MIB,
            piece: 4 * MIB,
            video: 900,
            peers: [
                many(
                    12,
                    Habits {
                        every_nth: 3,
                        ..good(500)
                    },
                ),
                many(
                    6,
                    Habits {
                        cancels: false,
                        reqq: None,
                        ..good(300)
                    },
                ),
            ]
            .concat(),
        },
    ]
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("phoenix-swarm-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A viewer: reads the stream like mpv does (as fast as it comes, up to 60 s ahead of what
/// was played) and notes when it could start and how long it stalled.
struct Viewer {
    task: tokio::task::JoinHandle<()>,
    /// ms until `ready_bytes` were there; `u64::MAX` = not yet.
    ready_ms: Arc<AtomicU64>,
    stalled_ms: Arc<AtomicU64>,
}

impl Viewer {
    /// `began`: when the user pressed play or let go of the bar.
    fn open(url: &str, start: u64, video_bps: f64, began: Instant) -> Self {
        let (ready_ms, stalled_ms) = (
            Arc::new(AtomicU64::new(u64::MAX)),
            Arc::new(AtomicU64::new(0)),
        );
        let (url, ready, stalled) = (url.to_owned(), ready_ms.clone(), stalled_ms.clone());
        let task = tokio::spawn(async move {
            let mut r = reqwest::Client::new()
                .get(&url)
                .header("Range", format!("bytes={start}-"))
                .send()
                .await
                .unwrap();
            let mut got = 0f64;
            let mut playing_since: Option<Instant> = None;
            let mut stall = 0f64;
            loop {
                // While nothing comes, a stall in progress counts too.
                let chunk = tokio::time::timeout(Duration::from_millis(50), r.chunk()).await;
                if let Some(since) = playing_since {
                    let played = (since.elapsed().as_secs_f64() - stall) * video_bps;
                    if played > got {
                        stall += (played - got) / video_bps;
                        stalled.store((stall * 1000.0) as u64, Ordering::Relaxed);
                    }
                }
                let Ok(chunk) = chunk else { continue };
                let Ok(Some(c)) = chunk else { return };
                got += c.len() as f64;
                if playing_since.is_none() && got >= video_bps {
                    ready.store(began.elapsed().as_millis() as u64, Ordering::Relaxed);
                    playing_since = Some(Instant::now());
                }
                while playing_since
                    .is_some_and(|s| got > (s.elapsed().as_secs_f64() - stall + 60.0) * video_bps)
                {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
            }
        });
        Self {
            task,
            ready_ms,
            stalled_ms,
        }
    }

    fn ready(&self) -> Option<f64> {
        Some(self.ready_ms.load(Ordering::Relaxed))
            .filter(|v| *v != u64::MAX)
            .map(|v| v as f64 / 1000.0)
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Longest wait measured for one read or one picture.
const GIVE_UP_SECS: f64 = 45.0;

/// Reads `len` bytes at `start` as mpv does: asks for everything from there on and hangs up
/// when it has what it wanted. Returns the seconds it took.
async fn probe(url: &str, start: u64, len: u64) -> f64 {
    let t = Instant::now();
    let read = async {
        let mut r = reqwest::Client::new()
            .get(url)
            .header("Range", format!("bytes={start}-"))
            .send()
            .await
            .unwrap();
        let mut got = 0;
        while got < len {
            got += r.chunk().await.unwrap().unwrap().len() as u64;
        }
    };
    let _ = tokio::time::timeout(Duration::from_secs_f64(GIVE_UP_SECS), read).await;
    t.elapsed().as_secs_f64()
}

struct Rig {
    engine: RqbitEngine,
    stream: StreamHandle,
    film: Arc<Film>,
    served: Arc<Served>,
    video_bps: f64,
    dir: PathBuf,
}

impl Rig {
    async fn new(scene: &Scene) -> Self {
        Self::with_head(scene, &[]).await
    }

    /// The film starts with these bytes.
    async fn with_head(scene: &Scene, head: &[u8]) -> Self {
        let dir = temp_dir(scene.name);
        let film = Film::make(&dir.join("seed"), scene.size, scene.piece, head).await;
        let film = Arc::new(film);
        // A port free for TCP may be taken for UDP: try a few.
        let (engine, port) = loop {
            let port = free_port();
            let mut cfg = EngineConfig::new(dir.join("leech"));
            cfg.listen_port_range = Some(port..port + 1);
            cfg.enable_upnp = false;
            cfg.storage_reserve_bytes = 0;
            if let Ok(engine) = RqbitEngine::start(cfg).await {
                break (engine, port);
            }
        };
        let stream = engine
            .start_stream_input(
                &TorrentInput::TorrentBytes(film.torrent.clone()),
                &FileHint::default(),
                None,
                false,
            )
            .await
            .unwrap();
        let video_bps = (scene.video * KIB) as f64;
        engine.set_stream_duration(&stream.id, scene.size as f64 / video_bps);
        let served = Arc::new(Served::default());
        for (i, h) in scene.peers.iter().enumerate() {
            spawn_peer(&film, hash_bytes(&stream.info_hash), port, i, *h, &served);
        }
        Self {
            engine,
            stream,
            film,
            served,
            video_bps,
            dir,
        }
    }

    fn have(&self) -> Vec<bool> {
        self.engine
            .file_pieces(&self.stream.id, self.film.pieces())
            .unwrap()
            .unwrap_or_default()
            .iter()
            .map(|v| *v == 255)
            .collect()
    }

    /// Watches `v` for `secs`: prints one line (time to picture, stalls, where the new
    /// pieces lie, longest run after the start point).
    async fn watch(&self, what: &str, v: &Viewer, from: u64, secs: f64) {
        let before = self.have();
        let first = (from / self.film.piece) as usize;
        let opened = Instant::now();
        while opened.elapsed().as_secs_f64() < secs
            || (v.ready().is_none() && opened.elapsed().as_secs_f64() < GIVE_UP_SECS)
        {
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        let now = self.have();
        let new: Vec<usize> = (0..now.len())
            .filter(|&i| now[i] && !before.get(i).copied().unwrap_or(false))
            .collect();
        let behind = new.iter().filter(|&&i| i < first).count();
        let run = now[first..].iter().take_while(|h| **h).count();
        let (stall, ready) = (
            v.stalled_ms.load(Ordering::Relaxed) as f64 / 1000.0,
            v.ready(),
        );
        println!(
            "  {what:<12} picture {:>6}  stalled {stall:>5.1} s  new pieces {:>3} ({behind} behind)  in a row {run:>3}",
            ready.map_or("never".into(), |r| format!("{r:.2} s")),
            new.len(),
        );
        if std::env::var("P_BAR").is_ok() {
            println!(
                "  {}",
                now.iter()
                    .map(|h| if *h { '#' } else { '.' })
                    .collect::<String>()
            );
        }
    }

    /// A byte a quarter into the longest stretch with nothing downloaded.
    fn fresh_spot(&self) -> u64 {
        let have = self.have();
        let (mut best, mut start) = ((0, 0), 0);
        for (i, h) in have.iter().chain([&true]).enumerate() {
            if *h {
                best = best.max((i - start, start));
                start = i + 1;
            }
        }
        (best.1 + best.0 / 4) as u64 * self.film.piece + 12345
    }

    /// Share of the bytes the peers sent that didn't end up in a verified piece.
    fn waste(&self) -> f64 {
        let have = self.have().iter().filter(|h| **h).count() as f64 * self.film.piece as f64;
        let sent = self.served.bytes.load(Ordering::Relaxed) as f64;
        (sent - have).max(0.0) / sent.max(1.0)
    }

    async fn close(self) {
        self.engine.shutdown().await;
        drop(self.engine);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

async fn picture(v: &Viewer) -> f64 {
    let since = Instant::now();
    while v.ready().is_none() && since.elapsed().as_secs_f64() < GIVE_UP_SECS {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    v.ready().expect("no picture")
}

fn small(name: &'static str, size: u64, piece: u64, peers: Vec<Habits>) -> Scene {
    Scene {
        name,
        size: size * MIB,
        piece: piece * MIB,
        video: 900,
        peers,
    }
}

/// The limits are far above what it takes (about 1 s) and far below what it took when
/// pieces were fetched in no particular order (27 s and 7 s).
#[tokio::test(flavor = "multi_thread")]
async fn a_film_starts_and_jumps_quickly_and_loads_in_play_order() {
    let good = Habits::good;
    let peers = [many(8, good(150)), many(8, good(400)), many(4, good(1500))].concat();
    let rig = Rig::new(&small("order", 384, 4, peers)).await;
    let v = Viewer::open(&rig.stream.url, 0, rig.video_bps, Instant::now());
    let start = picture(&v).await;
    assert!(start < 8.0, "started after {start:.1} s");
    drop(v);

    let at = rig.fresh_spot();
    let before = rig.have();
    let v = Viewer::open(&rig.stream.url, at, rig.video_bps, Instant::now());
    let seek = picture(&v).await;
    assert!(seek < 5.0, "jumped after {seek:.1} s");
    tokio::time::sleep(Duration::from_secs(2)).await;
    assert_eq!(v.stalled_ms.load(Ordering::Relaxed), 0);

    let first = (at / rig.film.piece) as usize;
    let have = rig.have();
    let new: Vec<usize> = (0..have.len()).filter(|&i| have[i] && !before[i]).collect();
    let run = have[first..].iter().take_while(|h| **h).count();
    let elsewhere = new
        .iter()
        .filter(|&&i| i < first || i > first + run + 2)
        .count();
    assert!(run >= 2, "only {run} pieces in a row from {first}: {new:?}");
    // One that was all but done when the user jumped, or one of two peers' last blocks.
    assert!(
        elsewhere <= 2,
        "{elsewhere} pieces elsewhere than {first}+{run}: {new:?}"
    );
    drop(v);
    rig.close().await;
}

/// Late blocks are asked from two peers and bad ones are fetched again, piece by piece:
/// what the player reads is the film, byte for byte.
#[tokio::test(flavor = "multi_thread")]
async fn bad_and_late_blocks_never_reach_the_player() {
    let good = Habits::good;
    let bad = Habits {
        corrupt_every: Some(30),
        ..good(2000)
    };
    let silent = Habits {
        silent_after: Some(50),
        ..good(2000)
    };
    let peers = [many(6, good(1500)), many(2, bad), many(2, silent)].concat();
    let rig = Rig::new(&small("bad", 48, 1, peers)).await;
    let read = async {
        let answer = reqwest::get(&rig.stream.url).await.unwrap();
        answer.bytes().await.unwrap()
    };
    let got = tokio::time::timeout(Duration::from_secs(60), read)
        .await
        .expect("stuck");
    let film = std::fs::read(&rig.film.path).unwrap();
    assert_eq!(got.len(), film.len());
    assert!(got == film, "the stream differs from the film");
    rig.close().await;
}

/// Reads `len` bytes from `at` and compares them with the film. Hangs up early if `patience`
/// runs out; what came until then has to be right all the same. Returns whether all came.
async fn compare(rig: &Rig, film: &[u8], at: usize, len: usize, patience: Duration) -> bool {
    let end = (at + len).min(film.len());
    let mut got = at;
    let read = async {
        let mut r = reqwest::Client::new()
            .get(&rig.stream.url)
            .header("Range", format!("bytes={at}-"))
            .send()
            .await
            .unwrap();
        while got < end {
            // An error: the torrent was paused under the reader.
            let Ok(Some(c)) = r.chunk().await else { return };
            let same = c[..] == film[got..got + c.len()];
            assert!(same, "wrong bytes between {got} and {}", got + c.len());
            got += c.len();
        }
    };
    let _ = tokio::time::timeout(patience, read).await;
    got >= end
}

/// Liars, peers that fall silent, choke, hang up, send blocks twice or ignore cancels, while
/// the viewer jumps around with three readers and pauses: every byte is right and the film
/// arrives in full. `P_SECS` makes it longer.
#[tokio::test(flavor = "multi_thread")]
async fn a_hostile_swarm_never_breaks_the_film() {
    let good = Habits::good;
    let ms = Duration::from_millis;
    let liar = |every| Habits {
        corrupt_every: Some(every),
        ..good(1500)
    };
    let silent = Habits {
        silent_after: Some(70),
        ..good(1500)
    };
    let choking = Habits {
        choke_every: Some((ms(700), ms(900))),
        ..good(1500)
    };
    let leaving = Habits {
        leaves_after: Some(90),
        ..good(1500)
    };
    let twice = Habits {
        twice_every: Some(25),
        cancels: false,
        ..good(1500)
    };
    let some = Habits {
        every_nth: 3,
        ..good(1500)
    };
    let peers = [
        many(3, good(1200)),
        vec![liar(2), liar(9), liar(40), liar(150)],
        many(3, silent),
        many(3, choking),
        many(3, leaving),
        many(2, twice),
        many(3, some),
    ]
    .concat();
    let rig = Rig::new(&small("hostile", 96, 1, peers)).await;
    let film = std::fs::read(&rig.film.path).unwrap();
    let secs = std::env::var("P_SECS").map_or(8.0, |v| v.parse().unwrap());
    let torrent = rig.engine.list_managed()[0].torrent_id;
    let began = Instant::now();
    let jumping = |seed: u64| {
        let (rig, film) = (&rig, &film);
        async move {
            let (mut dice, mut full) = (seed * 7919 + 1, 0);
            while began.elapsed().as_secs_f64() < secs {
                dice = dice.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                let at = (dice >> 20) as usize % (film.len() - 1);
                let len = 1 + (dice >> 40) as usize % (6 * MIB as usize);
                let patience = ms(30 + (dice >> 50) % 2500);
                full += usize::from(compare(rig, film, at, len, patience).await);
            }
            full
        }
    };
    let pausing = async {
        while began.elapsed().as_secs_f64() + 3.0 < secs {
            tokio::time::sleep(ms(5000)).await;
            rig.engine.pause_torrent(torrent).await.unwrap();
            tokio::time::sleep(ms(150)).await;
            rig.engine.resume_torrent(torrent).await.unwrap();
        }
    };
    let (a, b, c, ()) = tokio::join!(jumping(1), jumping(2), jumping(3), pausing);
    // How many depends on the machine; that the bytes are right doesn't.
    println!("{} of the jumps got all they wanted", a + b + c);
    let all = compare(&rig, &film, 0, film.len(), Duration::from_secs(90)).await;
    let have = rig.have();
    assert!(
        all,
        "stuck, missing: {:?}",
        (0..have.len()).filter(|p| !have[*p]).collect::<Vec<_>>()
    );
    rig.close().await;
}

/// With a speed limit the little that comes goes to the place the player waits for.
#[tokio::test(flavor = "multi_thread")]
async fn a_speed_limit_is_kept_and_spent_where_the_player_is() {
    let rig = Rig::new(&small("limit", 256, 1, many(8, Habits::good(1500)))).await;
    let limit = 2 * MIB;
    rig.engine.set_rate_limits(Some(limit as u32), None);
    let v = Viewer::open(&rig.stream.url, 0, rig.video_bps, Instant::now());
    let start = picture(&v).await;
    assert!(start < 6.0, "started after {start:.1} s");
    drop(v);
    // What was under way before the limit is through.
    tokio::time::sleep(Duration::from_secs(1)).await;

    let (from, since) = (rig.served.bytes.load(Ordering::Relaxed), Instant::now());
    let at = rig.fresh_spot();
    let v = Viewer::open(&rig.stream.url, at, rig.video_bps, since);
    let seek = picture(&v).await;
    assert!(seek < 5.0, "jumped after {seek:.1} s");
    tokio::time::sleep(Duration::from_secs(3)).await;
    let sent = (rig.served.bytes.load(Ordering::Relaxed) - from) as f64;
    let rate = sent / since.elapsed().as_secs_f64() / limit as f64;
    assert!(rate < 1.35, "{rate:.2} times the limit");
    assert_eq!(v.stalled_ms.load(Ordering::Relaxed), 0);
    drop(v);
    rig.close().await;
}

/// The index of a long MP4 is larger than what is fetched of every file's end. Its first
/// block tells where it starts, so it comes with the beginning, not after the film.
#[tokio::test(flavor = "multi_thread")]
async fn a_long_index_is_fetched_with_the_beginning() {
    let index_at = 248 * MIB;
    let media = u32::try_from(index_at - 16).unwrap().to_be_bytes();
    let head = [b"\0\0\0\x10ftypisom\0\0\0\0", &media[..], b"mdat"].concat();
    let scene = small("index", 256, 1, many(8, Habits::good(400)));
    let rig = Rig::with_head(&scene, &head).await;
    let v = Viewer::open(&rig.stream.url, 0, rig.video_bps, Instant::now());
    let start = picture(&v).await;
    assert!(start < 8.0, "started after {start:.1} s");
    // The whole film takes over a minute. (A stall meanwhile would mean nothing: a real
    // player can't show such a file before it has the index.)
    let index = (index_at / MIB) as usize..256;
    let since = Instant::now();
    while !rig.have()[index.clone()].iter().all(|h| *h) {
        let have = rig.have()[index.clone()].to_vec();
        assert!(since.elapsed() < Duration::from_secs(20), "index: {have:?}");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    drop(v);
    rig.close().await;
}

/// Warming a backup source loads the places it was asked for before anything else.
#[tokio::test(flavor = "multi_thread")]
async fn warming_loads_just_the_places_asked_for() {
    let rig = Rig::new(&small("warm", 256, 1, many(8, Habits::good(400)))).await;
    let (id, wait) = (&rig.stream.id, Duration::from_secs(40));
    let ranges = [0..2 * MIB, 128 * MIB..134 * MIB, 254 * MIB..256 * MIB];
    assert!(rig.engine.warm_stream(id, &ranges, wait).await.unwrap());
    let have = rig.have();
    for r in &ranges {
        for piece in r.start / MIB..r.end / MIB {
            assert!(have[piece as usize], "piece {piece} is missing");
        }
    }
    let elsewhere = have.iter().filter(|h| **h).count() - 10;
    assert!(elsewhere <= 4, "{elsewhere} pieces that nobody asked for");
    rig.close().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "benchmark: minutes, prints a table"]
async fn bench() {
    let only = std::env::var("P_SCENE").unwrap_or_default();
    let secs: f64 = std::env::var("P_SECS").map_or(8.0, |v| v.parse().unwrap());
    for scene in scenes() {
        if !only.is_empty() && !only.split(',').any(|n| n == scene.name) {
            continue;
        }
        let total: u64 = scene.peers.iter().map(|p| p.kib_s).sum();
        println!(
            "{}: {} MiB in {} MiB pieces, video {:.1} MB/s, {} peers, {:.1} MB/s together",
            scene.name,
            scene.size / MIB,
            scene.piece / MIB,
            (scene.video * KIB) as f64 / 1e6,
            scene.peers.len(),
            (total * KIB) as f64 / 1e6
        );
        let rig = Rig::new(&scene).await;
        let url = rig.stream.url.clone();
        let size = scene.size;
        // As mpv opens an MKV: the head, the index at the end, then play.
        let t = Instant::now();
        let head = probe(&url, 0, 256 * KIB).await;
        let tail = probe(&url, size - 256 * KIB, 256 * KIB).await;
        println!("  opening      head {head:.2} s, end of file {tail:.2} s");
        let v = Viewer::open(&url, 256 * KIB, rig.video_bps, t);
        rig.watch("start", &v, 0, secs).await;
        drop(v);
        for what in ["seek", "seek again"] {
            let at = rig.fresh_spot();
            let v = Viewer::open(&url, at, rig.video_bps, Instant::now());
            rig.watch(what, &v, at, secs).await;
        }
        // Dragging the bar: five seeks in a row, the last one counts.
        let at = rig.fresh_spot();
        for step in [2, 5, 3, 6] {
            let near = (at + step * 40 * MIB).min(size - MIB);
            let _v = Viewer::open(&url, near, rig.video_bps, Instant::now());
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        let v = Viewer::open(&url, at, rig.video_bps, Instant::now());
        rig.watch("5 seeks", &v, at, secs).await;
        drop(v);
        println!(
            "  not used     {:.1} % of what the peers sent",
            rig.waste() * 100.0
        );
        rig.close().await;
    }
}

/// Lets a real player try a scene: makes `P_TORRENT` of the video `P_FILE` (unless it is
/// there), waits until a client opens it and then serves it with the peers of `P_SCENE`
/// for `P_SECS` seconds. Prints how much was sent every second.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "helper: serves a video file to a running app"]
async fn serve() {
    let var = |name: &str| std::env::var(name).unwrap();
    let port: u16 = std::env::var("P_TRACKER").map_or(47123, |v| v.parse().unwrap());
    let scene = scenes()
        .into_iter()
        .find(|s| s.name == var("P_SCENE"))
        .unwrap();
    let (path, torrent) = (
        PathBuf::from(var("P_FILE")),
        PathBuf::from(var("P_TORRENT")),
    );
    let film = match std::fs::read(&torrent) {
        Ok(bytes) => Film {
            torrent: bytes,
            size: std::fs::metadata(&path).unwrap().len(),
            path,
            piece: scene.piece,
        },
        Err(_) => {
            let tracker = format!("http://127.0.0.1:{port}/announce");
            let film = Film::from_file(path, scene.piece, Some(tracker)).await;
            std::fs::write(&torrent, &film.torrent).unwrap();
            film
        }
    };
    println!("ready");
    let film = Arc::new(film);
    let (hash, to) = first_announce(port).await;
    let served = Arc::new(Served::default());
    for (i, h) in scene.peers.iter().enumerate() {
        spawn_peer(&film, hash, to, i, *h, &served);
    }
    let secs: u64 = std::env::var("P_SECS").map_or(600, |v| v.parse().unwrap());
    let mut before = 0;
    for sec in 1..=secs {
        tokio::time::sleep(Duration::from_secs(1)).await;
        let now = served.bytes.load(Ordering::Relaxed);
        println!(
            "{sec:>4} s  {:>6.1} MB/s  {} connected",
            (now - before) as f64 / 1e6,
            served.connected.load(Ordering::Relaxed)
        );
        before = now;
    }
}

/// Opens the same film cold over and over; prints the starts that took long.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "stress: a minute"]
async fn many_cold_starts() {
    let name = std::env::var("P_SCENE").unwrap_or("seedbox".into());
    let secs: u64 = std::env::var("P_SECS").map_or(50, |v| v.parse().unwrap());
    let mut scene = scenes().into_iter().find(|s| s.name == name).unwrap();
    scene.size = 128 * MIB;
    let (began, mut n, mut worst) = (Instant::now(), 0u64, 0f64);
    while began.elapsed().as_secs() < secs {
        let rig = Rig::new(&scene).await;
        tokio::time::sleep(Duration::from_millis(n * 37 % 700)).await;
        let took = probe(&rig.stream.url, 0, 256 * KIB).await;
        if took > 4.0 {
            println!(
                "start {n} took {took:.2} s, pieces {:?}",
                rig.have().iter().filter(|h| **h).count()
            );
        }
        worst = worst.max(took);
        n += 1;
        rig.close().await;
    }
    println!("{name}: {n} starts, slowest {worst:.2} s");
}
