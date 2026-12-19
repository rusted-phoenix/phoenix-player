//! `phoenix`: headless tool to exercise the catalog and the torrent engine.
//!
//! Use it to verify the Rust side without building the Flutter app:
//!
//! ```text
//! phoenix movies --search sintel --limit 5
//! phoenix show tt0903747
//! phoenix play-movie "sintel" --quality 1080 --mpv
//! phoenix stream "magnet:?xt=..." --season 1 --episode 4
//! ```

mod subsync;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand, ValueEnum};
use phoenix_catalog::{CatalogClient, ListQuery, Sort};
use phoenix_core::{FileHint, TorrentSource, best_source};
use phoenix_torrent::{EngineConfig, RqbitEngine, TorrentEngine};
use std::path::PathBuf;
use std::time::Duration;

#[derive(Parser)]
#[command(version, about = "Phoenix Player developer CLI")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

/// Which catalog list `movies` shows.
#[derive(Clone, Copy, ValueEnum)]
enum SortArg {
    Popular,
    Newest,
    Featured,
    HiddenGems,
}

impl From<SortArg> for Sort {
    fn from(s: SortArg) -> Self {
        match s {
            SortArg::Popular => Sort::Popular,
            SortArg::Newest => Sort::Newest,
            SortArg::Featured => Sort::Featured,
            SortArg::HiddenGems => Sort::HiddenGems,
        }
    }
}

#[derive(Subcommand)]
enum Command {
    /// List or search movies.
    Movies {
        /// Search text.
        #[arg(long)]
        search: Option<String>,
        /// Page (1-based).
        #[arg(long, default_value_t = 1)]
        page: u32,
        /// Items to show.
        #[arg(long, default_value_t = 10)]
        limit: u32,
        /// Which list.
        #[arg(long, value_enum, default_value_t = SortArg::Popular)]
        sort: SortArg,
        /// Genre filter (e.g. "Action").
        #[arg(long)]
        genre: Option<String>,
        /// Year ("2024") or, with TMDB, decade ("2010s").
        #[arg(long)]
        year: Option<String>,
        /// Studio key with TMDB ("hbo", "marvel", "company:41077").
        #[arg(long)]
        studio: Option<String>,
    },
    /// List or search shows.
    Shows {
        /// Search text.
        #[arg(long)]
        search: Option<String>,
        /// Items to show.
        #[arg(long, default_value_t = 10)]
        limit: u32,
    },
    /// Show seasons/episodes of a show.
    Show {
        /// IMDb id (tt…).
        imdb_id: String,
    },
    /// Stream a magnet and print the local URL and progress until Ctrl-C.
    Stream {
        /// Magnet link.
        magnet: String,
        /// Season (for packs).
        #[arg(long)]
        season: Option<u32>,
        /// Episode (for packs).
        #[arg(long)]
        episode: Option<u32>,
        /// Force a file index.
        #[arg(long)]
        file: Option<usize>,
        /// Download directory (default: system temp/phoenix).
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Open the stream in `mpv` (must be on PATH).
        #[arg(long)]
        mpv: bool,
        /// Exit after this many seconds (for scripted checks).
        #[arg(long)]
        seconds: Option<u64>,
    },
    /// Search a movie, pick the best torrent and stream it.
    PlayMovie {
        /// Search text or IMDb id.
        query: String,
        /// Maximum quality height (720, 1080, 2160).
        #[arg(long, default_value_t = 1080)]
        quality: u32,
        /// Download directory.
        #[arg(long)]
        dir: Option<PathBuf>,
        /// Open in mpv.
        #[arg(long)]
        mpv: bool,
        /// Exit after this many seconds.
        #[arg(long)]
        seconds: Option<u64>,
    },
    /// Sync a subtitle file to a video's speech, as the player's "Sync automatically" does.
    SyncSubs {
        /// The video file.
        video: PathBuf,
        /// The subtitle file (SRT, VTT, ASS).
        subtitle: PathBuf,
        /// Playback position, seconds.
        #[arg(long, default_value_t = 600.0)]
        position: f64,
        /// FFmpeg index of the audio stream (default: the main one).
        #[arg(long)]
        audio: Option<u32>,
        /// Current subtitle delay, seconds.
        #[arg(long, default_value_t = 0.0, allow_negative_numbers = true)]
        delay: f64,
        /// Current subtitle speed.
        #[arg(long, default_value_t = 1.0)]
        speed: f64,
        /// Downloaded parts in seconds, e.g. `0-900,2000-2600` (default: all).
        #[arg(long)]
        have: Option<String>,
    },
    /// Damage a subtitle known to fit in many ways and check that sync repairs each, then
    /// check that subtitles of other films get no timing.
    SyncBench {
        /// The video file.
        video: PathBuf,
        /// A subtitle that fits the video.
        truth: PathBuf,
        /// Subtitles of other films.
        #[arg(long)]
        wrong: Vec<PathBuf>,
        /// FFmpeg index of the audio stream (default: the main one).
        #[arg(long)]
        audio: Option<u32>,
        /// Fewer damages.
        #[arg(long)]
        quick: bool,
    },
}

fn human(bytes: f64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = bytes;
    let mut i = 0;
    while v >= 1024.0 && i < UNITS.len() - 1 {
        v /= 1024.0;
        i += 1;
    }
    format!("{v:.1} {}", UNITS[i])
}

fn describe(t: &TorrentSource) -> String {
    format!(
        "{:>6} {:<3} seeds {:>5} {:>10}  {}",
        t.quality.label,
        t.language.as_deref().unwrap_or("-"),
        t.seeds,
        t.size_bytes.map(|b| human(b as f64)).unwrap_or_default(),
        t.title.as_deref().unwrap_or("")
    )
}

async fn stream(
    magnet: &str,
    hint: FileHint,
    file: Option<usize>,
    dir: Option<PathBuf>,
    mpv: bool,
    seconds: Option<u64>,
) -> Result<()> {
    let dir = dir.unwrap_or_else(|| std::env::temp_dir().join("phoenix"));
    let engine = RqbitEngine::start(EngineConfig::new(&dir)).await?;
    println!("resolving metadata…");
    let handle = engine.start_stream(magnet, &hint, file).await?;
    println!(
        "torrent : {}",
        handle.torrent_name.as_deref().unwrap_or("?")
    );
    println!(
        "file    : [{}] {} ({})",
        handle.file.index,
        handle.file.path,
        human(handle.file.size as f64)
    );
    println!("url     : {}", handle.url);

    let mut player = if mpv {
        Some(
            tokio::process::Command::new("mpv")
                .arg(&handle.url)
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .context("couldn't start mpv (is it on PATH?)")?,
        )
    } else {
        None
    };

    let deadline = seconds.map(|s| tokio::time::Instant::now() + Duration::from_secs(s));
    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            _ = tokio::time::sleep(Duration::from_secs(2)) => {}
        }
        if let Ok(s) = engine.stats(&handle.id) {
            let pct = if s.file_size > 0 {
                s.file_downloaded as f64 / s.file_size as f64 * 100.0
            } else {
                0.0
            };
            println!(
                "{:?} {pct:5.1}%  down {}/s  up {}/s  peers {}/{}{}",
                s.state,
                human(s.download_bps),
                human(s.upload_bps),
                s.peers_live,
                s.peers_seen,
                if s.error.is_some() {
                    "  ERROR stream failed"
                } else {
                    ""
                }
            );
        }
        if let Some(p) = player.as_mut() {
            if p.try_wait()?.is_some() {
                println!("mpv exited");
                break;
            }
        }
        if deadline.is_some_and(|d| tokio::time::Instant::now() >= d) {
            break;
        }
    }
    engine.stop_stream(&handle.id, false).await?;
    engine.shutdown().await;
    Ok(())
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    use tracing_subscriber::prelude::*;
    phoenix_diagnostics::install_panic_hook();
    tracing_subscriber::registry()
        .with(phoenix_diagnostics::console_layer())
        .init();
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) if !e.use_stderr() => e.exit(),
        Err(_) => {
            eprintln!("ERROR app invalid_input");
            return std::process::ExitCode::from(2);
        }
    };
    match run(cli).await {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(_) => {
            eprintln!("ERROR app failed");
            std::process::ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> Result<()> {
    match cli.command {
        Command::SyncSubs {
            video,
            subtitle,
            position,
            audio,
            delay,
            speed,
            have,
        } => {
            let current = phoenix_subtitles::sync::Timing { delay, speed };
            return subsync::sync_subs(
                &video,
                &subtitle,
                position,
                audio,
                current,
                have.as_deref(),
            )
            .await;
        }
        Command::SyncBench {
            video,
            truth,
            wrong,
            audio,
            quick,
        } => return subsync::bench(&video, &truth, &wrong, audio, quick).await,
        _ => {}
    }
    // TMDB when PHOENIX_TMDB_TOKEN holds a TMDB API Read Access Token.
    let tmdb_token = std::env::var("PHOENIX_TMDB_TOKEN").ok();
    let catalog = CatalogClient::with_tmdb(None, None, tmdb_token.as_deref())?;
    if tmdb_token.is_some() {
        eprintln!("metadata: {:?}", catalog.verify_tmdb().await);
    }

    match cli.command {
        Command::Movies {
            search,
            page,
            limit,
            sort,
            genre,
            year,
            studio,
        } => {
            let q = ListQuery {
                page,
                limit,
                keywords: search,
                sort: sort.into(),
                genre,
                year,
                studio,
                ..ListQuery::default()
            };
            let movies = catalog.movies(&q).await?;
            for m in &movies.items {
                println!(
                    "{}  {} ({})  ★{:.1}  {} torrents",
                    m.imdb_id,
                    m.title,
                    m.year.map(|y| y.to_string()).unwrap_or_default(),
                    m.rating.unwrap_or(0.0),
                    m.torrents.len()
                );
            }
            if let Some(next) = movies.next_page {
                println!("next page: --page {next}");
            }
        }
        Command::Shows { search, limit } => {
            let q = ListQuery {
                limit,
                keywords: search,
                sort: Sort::Popular,
                ..ListQuery::default()
            };
            for s in catalog.shows(&q).await?.items {
                println!(
                    "{}  {} ({})  {} seasons",
                    s.imdb_id,
                    s.title,
                    s.year.map(|y| y.to_string()).unwrap_or_default(),
                    s.num_seasons
                );
            }
        }
        Command::Show { imdb_id } => {
            let show = catalog.show(&imdb_id).await?;
            println!("{} — {} episodes", show.summary.title, show.episodes.len());
            for e in &show.episodes {
                println!("S{:02}E{:02}  {}", e.season, e.episode, e.title);
                for t in &e.torrents {
                    println!("          {}", describe(t));
                }
            }
        }
        Command::Stream {
            magnet,
            season,
            episode,
            file,
            dir,
            mpv,
            seconds,
        } => {
            let hint = FileHint {
                path: None,
                season_episode: season.zip(episode),
            };
            stream(&magnet, hint, file, dir, mpv, seconds).await?;
        }
        Command::PlayMovie {
            query,
            quality,
            dir,
            mpv,
            seconds,
        } => {
            let q = ListQuery {
                keywords: Some(query.clone()),
                limit: 5,
                ..ListQuery::default()
            };
            let movies = catalog.movies(&q).await?.items;
            let Some(movie) = movies.into_iter().find(|m| !m.torrents.is_empty()) else {
                bail!("no movie with torrents found for {query:?}");
            };
            println!("movie   : {} ({:?})", movie.title, movie.year);
            for t in &movie.torrents {
                println!("          {}", describe(t));
            }
            let source = best_source(&movie.torrents, quality).context("no torrent")?;
            println!("picked  : {}", describe(source));
            let hint = FileHint {
                path: source.file_hint.clone(),
                season_episode: None,
            };
            stream(&source.magnet, hint, None, dir, mpv, seconds).await?;
        }
        Command::SyncSubs { .. } | Command::SyncBench { .. } => {}
    }
    Ok(())
}
