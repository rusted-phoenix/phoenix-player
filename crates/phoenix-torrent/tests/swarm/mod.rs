//! Scripted peers on loopback for playback tests: each one serves a synthetic file with
//! its own speed, latency and bad habits. No DHT, trackers or real torrents.

use librqbit::spawn_utils::BlockingSpawner;
use librqbit::{CreateTorrentOptions, create_torrent};
use std::collections::VecDeque;
use std::io::Write;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::time::Instant;

pub const KIB: u64 = 1024;
pub const MIB: u64 = 1024 * KIB;

/// What one peer is like.
#[derive(Debug, Clone, Copy)]
pub struct Habits {
    /// Upload speed in KiB/s.
    pub kib_s: u64,
    /// One-way delay.
    pub delay: Duration,
    /// Drops requests we cancel (most clients do).
    pub cancels: bool,
    /// Stops answering (but stays connected) after this many blocks.
    pub silent_after: Option<u64>,
    /// Chokes for this long after serving for this long, over and over.
    pub choke_every: Option<(Duration, Duration)>,
    /// Has only one piece in this many (offset by its index); 1 = everything.
    pub every_nth: usize,
    /// Flips a byte in one block out of this many.
    pub corrupt_every: Option<u64>,
    /// Request queue length it announces.
    pub reqq: Option<u32>,
    /// Hangs up after this many blocks (and dials again a little later).
    pub leaves_after: Option<u64>,
    /// Sends one block out of this many twice.
    pub twice_every: Option<u64>,
}

impl Habits {
    /// A well-behaved peer with `kib_s` KiB/s and 40 ms one way.
    pub fn good(kib_s: u64) -> Self {
        Self {
            kib_s,
            delay: Duration::from_millis(40),
            cancels: true,
            silent_after: None,
            choke_every: None,
            every_nth: 1,
            corrupt_every: None,
            reqq: Some(500),
            leaves_after: None,
            twice_every: None,
        }
    }
}

/// A synthetic film: its `.torrent` bytes and the file the peers read from.
pub struct Film {
    pub torrent: Vec<u8>,
    pub path: PathBuf,
    pub size: u64,
    pub piece: u64,
}

impl Film {
    /// Writes the file into `dir` (`head`, then different bytes everywhere) and hashes it.
    pub async fn make(dir: &Path, size: u64, piece: u64, head: &[u8]) -> Self {
        std::fs::create_dir_all(dir).unwrap();
        let path = dir.join("Sintel.Synthetic.mkv");
        let mut f =
            std::io::BufWriter::with_capacity(1 << 20, std::fs::File::create(&path).unwrap());
        let mut buf = Vec::with_capacity(1 << 20);
        for i in 0..size / 16 {
            buf.extend_from_slice(&(u128::from(i) * 0x9E37_79B9_7F4A_7C15 + 1).to_le_bytes());
            if i == 0xFFFF {
                buf[..head.len()].copy_from_slice(head);
            }
            if buf.len() == 1 << 20 {
                f.write_all(&buf).unwrap();
                buf.clear();
            }
        }
        f.write_all(&buf).unwrap();
        drop(f);
        Self::from_file(path, piece, None).await
    }

    /// The torrent of an existing file, announced to `tracker`.
    pub async fn from_file(path: PathBuf, piece: u64, tracker: Option<String>) -> Self {
        let size = std::fs::metadata(&path).unwrap().len();
        let made = create_torrent(
            &path,
            CreateTorrentOptions {
                piece_length: Some(u32::try_from(piece).unwrap()),
                trackers: tracker.into_iter().collect(),
                ..Default::default()
            },
            &BlockingSpawner::new(1),
        )
        .await
        .unwrap();
        let torrent = make_private(made.as_bytes().unwrap().as_ref());
        Self {
            torrent,
            path,
            size,
            piece,
        }
    }

    pub fn pieces(&self) -> usize {
        usize::try_from(self.size.div_ceil(self.piece)).unwrap()
    }
}

/// Adds `private = 1` to the info dict, so the engine asks neither DHT nor other peers.
fn make_private(t: &[u8]) -> Vec<u8> {
    let key = b"6:pieces";
    let at = t.windows(key.len()).position(|w| w == key).unwrap() + key.len();
    let colon = at + t[at..].iter().position(|&b| b == b':').unwrap();
    let n: usize = std::str::from_utf8(&t[at..colon]).unwrap().parse().unwrap();
    let end = colon + 1 + n;
    [&t[..end], b"7:privatei1e", &t[end..]].concat()
}

/// A loopback port nothing listens on right now.
pub fn free_port() -> u16 {
    std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Waits for the first announce to a tracker on `port`, answers that it knows nobody and
/// returns the torrent's hash and the port the client listens on. Goes on answering.
pub async fn first_announce(port: u16) -> ([u8; 20], u16) {
    let tracker = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .await
        .unwrap();
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = tracker.accept().await {
            let mut buf = vec![0u8; 4096];
            let n = sock.read(&mut buf).await.unwrap_or(0);
            let line = String::from_utf8_lossy(&buf[..n]).into_owned();
            let value = |key: &str| {
                let at = line.find(key)? + key.len();
                line[at..].split(['&', ' ']).next().map(str::to_owned)
            };
            if let (Some(hash), Some(port)) = (value("info_hash="), value("&port=")) {
                let _ = tx.send((unescape(&hash), port.parse::<u16>().unwrap()));
            }
            let body = "d8:intervali1800e5:peers0:e";
            let answer = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = sock.write_all(answer.as_bytes()).await;
        }
    });
    rx.recv().await.unwrap()
}

/// The 20 bytes of a percent-encoded info-hash.
fn unescape(text: &str) -> [u8; 20] {
    let mut out = Vec::with_capacity(20);
    let mut bytes = text.bytes();
    while let Some(b) = bytes.next() {
        if b == b'%' {
            let hex = [bytes.next().unwrap(), bytes.next().unwrap()];
            out.push(u8::from_str_radix(std::str::from_utf8(&hex).unwrap(), 16).unwrap());
        } else {
            out.push(b);
        }
    }
    out.try_into().unwrap()
}

/// What the peers sent, together.
#[derive(Default)]
pub struct Served {
    pub bytes: AtomicU64,
    pub connected: AtomicU64,
}

/// Bytes of a hex info-hash.
pub fn hash_bytes(hex: &str) -> [u8; 20] {
    std::array::from_fn(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap())
}

/// Starts a peer that dials `to` (again when it loses the connection) and serves `film`,
/// the torrent `hash`.
pub fn spawn_peer(
    film: &Arc<Film>,
    hash: [u8; 20],
    to: u16,
    index: usize,
    h: Habits,
    served: &Arc<Served>,
) {
    let (film, served) = (Arc::clone(film), Arc::clone(served));
    tokio::spawn(async move {
        loop {
            served.connected.fetch_add(1, Ordering::Relaxed);
            let _ = serve(&film, hash, to, index, h, &served).await;
            served.connected.fetch_sub(1, Ordering::Relaxed);
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    });
}

enum Asked {
    Block(u32, u32, u32),
    Cancel(u32, u32),
}

async fn serve(
    film: &Film,
    hash: [u8; 20],
    to: u16,
    index: usize,
    h: Habits,
    served: &Served,
) -> std::io::Result<()> {
    use std::io::{Read, Seek, SeekFrom};
    let sock = tokio::net::TcpStream::connect(SocketAddr::from((Ipv4Addr::LOCALHOST, to))).await?;
    sock.set_nodelay(true)?;
    let (mut r, mut w) = sock.into_split();

    let mut hello = vec![19u8];
    hello.extend_from_slice(b"BitTorrent protocol");
    hello.extend_from_slice(&[0, 0, 0, 0, 0, if h.reqq.is_some() { 0x10 } else { 0 }, 0, 0]);
    hello.extend_from_slice(&hash);
    hello.extend_from_slice(format!("-XX0001-{index:012}").as_bytes());
    w.write_all(&hello).await?;
    let mut theirs = [0u8; 68];
    r.read_exact(&mut theirs).await?;
    if let Some(q) = h.reqq {
        let body = format!("d1:mde4:reqqi{q}ee");
        w.write_all(&u32::try_from(body.len() + 2).unwrap().to_be_bytes())
            .await?;
        w.write_all(&[20, 0]).await?;
        w.write_all(body.as_bytes()).await?;
    }
    let mut bits = vec![0u8; film.pieces().div_ceil(8)];
    for p in 0..film.pieces() {
        if (p + index) % h.every_nth == 0 {
            bits[p / 8] |= 0x80 >> (p % 8);
        }
    }
    w.write_all(&u32::try_from(bits.len() + 1).unwrap().to_be_bytes())
        .await?;
    w.write_all(&[5]).await?;
    w.write_all(&bits).await?;
    w.write_all(&[0, 0, 0, 1, 1]).await?; // unchoke

    // Requests, each seen one delay after it was sent.
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<(Instant, Asked)>();
    let reading = tokio::spawn(async move {
        loop {
            let mut len = [0u8; 4];
            r.read_exact(&mut len).await?;
            let mut msg = vec![0u8; u32::from_be_bytes(len) as usize];
            r.read_exact(&mut msg).await?;
            let word = |i: usize| u32::from_be_bytes([msg[i], msg[i + 1], msg[i + 2], msg[i + 3]]);
            let asked = match msg.first() {
                Some(6) => Asked::Block(word(1), word(5), word(9)),
                Some(8) => Asked::Cancel(word(1), word(5)),
                _ => continue,
            };
            if tx.send((Instant::now() + h.delay, asked)).is_err() {
                return Ok::<(), std::io::Error>(());
            }
        }
    });
    // Blocks, each arriving one delay after it was sent.
    let (out, mut out_rx) = tokio::sync::mpsc::unbounded_channel::<(Instant, Vec<u8>)>();
    let writing = tokio::spawn(async move {
        while let Some((due, bytes)) = out_rx.recv().await {
            tokio::time::sleep_until(due).await;
            w.write_all(&bytes).await?;
        }
        Ok::<(), std::io::Error>(())
    });

    let mut file = std::fs::File::open(&film.path)?;
    let mut queue: VecDeque<(u32, u32, u32)> = VecDeque::new();
    let mut link_free = Instant::now();
    let mut sent = 0u64;
    let mut choke_at = h.choke_every.map(|(serve, _)| Instant::now() + serve);
    'serving: loop {
        // Take in what has arrived by the time the link is free.
        loop {
            let next = if queue.is_empty() {
                match rx.recv().await {
                    Some(v) => {
                        // An idle link saves up nothing; a busy one that woke late does.
                        link_free = link_free.max(v.0);
                        v
                    }
                    None => break 'serving,
                }
            } else {
                match rx.try_recv() {
                    Ok(v) => v,
                    Err(tokio::sync::mpsc::error::TryRecvError::Empty) => break,
                    Err(_) => break 'serving,
                }
            };
            tokio::time::sleep_until(next.0).await;
            match next.1 {
                Asked::Block(p, b, l) => queue.push_back((p, b, l)),
                Asked::Cancel(p, b) if h.cancels => queue.retain(|q| (q.0, q.1) != (p, b)),
                Asked::Cancel(..) => {}
            }
        }
        if let (Some(at), Some((serve, pause))) = (choke_at, h.choke_every)
            && Instant::now() >= at
        {
            // Choke: forget every request, answer nothing for a while.
            let _ = out.send((Instant::now() + h.delay, vec![0, 0, 0, 1, 0]));
            tokio::time::sleep(pause).await;
            queue.clear();
            while rx.try_recv().is_ok() {}
            let _ = out.send((Instant::now() + h.delay, vec![0, 0, 0, 1, 1]));
            choke_at = Some(Instant::now() + serve);
            continue;
        }
        let Some((p, b, l)) = queue.pop_front() else {
            continue;
        };
        if h.silent_after.is_some_and(|n| sent >= n) {
            continue;
        }
        let mut msg = Vec::with_capacity(l as usize + 13);
        msg.extend_from_slice(&(l + 9).to_be_bytes());
        msg.push(7);
        msg.extend_from_slice(&p.to_be_bytes());
        msg.extend_from_slice(&b.to_be_bytes());
        let at = msg.len();
        msg.resize(at + l as usize, 0);
        file.seek(SeekFrom::Start(u64::from(p) * film.piece + u64::from(b)))?;
        file.read_exact(&mut msg[at..])?;
        sent += 1;
        if h.corrupt_every.is_some_and(|n| sent % n == 0) {
            msg[at] ^= 0xff;
        }
        served.bytes.fetch_add(u64::from(l), Ordering::Relaxed);
        link_free += Duration::from_secs_f64(l as f64 / (h.kib_s * KIB) as f64);
        if h.twice_every.is_some_and(|n| sent % n == 0) {
            let _ = out.send((link_free + h.delay, msg.clone()));
        }
        if out.send((link_free + h.delay, msg)).is_err() {
            break;
        }
        if h.leaves_after.is_some_and(|n| sent >= n) {
            break;
        }
        tokio::time::sleep_until(link_free).await;
    }
    reading.abort();
    writing.abort();
    Ok(())
}
