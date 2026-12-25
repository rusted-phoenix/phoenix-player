use std::{
    collections::BTreeMap,
    io::SeekFrom,
    ops::Range,
    sync::Arc,
    task::{Poll, Waker},
    time::{Duration, Instant},
};

use anyhow::Context;
use librqbit_core::lengths::{CurrentPiece, Lengths, ValidPieceIndex};
use parking_lot::Mutex;
use tokio::{
    io::{AsyncRead, AsyncSeek},
    sync::OwnedSemaphorePermit,
};
use tracing::{debug, trace};

use crate::{ManagedTorrent, file_info::FileInfo, piece_tracker::Focus, storage::TorrentStorage};

use super::{ManagedTorrentHandle, TorrentMetadata};

type StreamId = usize;

/// How long the last reader still counts after it is gone: players close a stream and open
/// the next one a moment later, for every seek and to look at the end of the file.
const LINGER: Duration = Duration::from_secs(10);
/// A reader that waits this long gets late blocks from even more peers.
const STARVING_AFTER: Duration = Duration::from_secs(1);

/// PHOENIX PATCH: what a stream wants fetched around its position, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Demand {
    /// To have before anything elsewhere: a seek takes back requests outside it.
    pub window: u64,
    /// Needed so soon that late blocks are asked from a second peer.
    pub urgent: u64,
    /// Fetched before where the stream was opened, once the window is there, so that a
    /// short jump back plays at once.
    pub behind: u64,
    /// Fetched from the end of the file right after the urgent part when the stream was
    /// opened at the start: many files keep their index there and players need it for the
    /// first seek.
    pub tail: u64,
}

impl Default for Demand {
    fn default() -> Self {
        Self {
            window: 32 * 1024 * 1024,
            urgent: 8 * 1024 * 1024,
            behind: 0,
            tail: 0,
        }
    }
}

#[derive(Debug)]
struct StreamState {
    file_id: usize,
    file_len: u64,
    file_abs_offset: u64,
    /// Where it was opened or last jumped to.
    origin: u64,
    position: u64,
    demand: Demand,
    waker: Option<Waker>,
    waiting_since: Option<Instant>,
}

impl StreamState {
    fn current_piece(&self, lengths: &Lengths) -> Option<CurrentPiece> {
        lengths.compute_current_piece(self.position, self.file_abs_offset)
    }

    /// Pieces that hold the bytes `from..to` of the file.
    fn pieces(&self, lengths: &Lengths, from: u64, to: u64) -> Range<u32> {
        let to = to.min(self.file_len);
        let from = from.min(to);
        lengths.iter_pieces_within_offset(self.file_abs_offset + from, to - from)
    }
}

#[derive(Default)]
struct Readers {
    next_id: StreamId,
    active: BTreeMap<StreamId, StreamState>,
    /// The last reader, when it is gone and none has come since.
    gone: Option<(Instant, StreamState)>,
}

#[derive(Default)]
pub(crate) struct TorrentStreams {
    readers: Mutex<Readers>,
}

/// Puts the pieces of several readers in one order, one of each in turn.
fn in_turns(readers: &[Range<u32>], lanes: &mut Vec<Range<u32>>) {
    if let [only] = readers {
        lanes.push(only.clone());
        return;
    }
    let longest = readers.iter().map(|r| r.len()).max().unwrap_or(0);
    for ahead in 0..u32::try_from(longest).unwrap_or(u32::MAX) {
        let one = |r: &Range<u32>| r.start + ahead..r.start + ahead + 1;
        let left = readers.iter().filter(|r| ahead < r.len() as u32);
        lanes.extend(left.map(one));
    }
}

impl TorrentStreams {
    fn add(&self, stream: StreamState) -> StreamId {
        let mut r = self.readers.lock();
        let id = r.next_id;
        r.next_id += 1;
        r.active.insert(id, stream);
        r.gone = None;
        id
    }

    fn with_stream<R>(&self, id: StreamId, f: impl FnOnce(&mut StreamState) -> R) -> Option<R> {
        self.readers.lock().active.get_mut(&id).map(f)
    }

    fn register_waker(&self, stream_id: StreamId, waker: Waker) {
        self.with_stream(stream_id, |s| {
            s.waker = Some(waker);
            s.waiting_since.get_or_insert_with(Instant::now);
        });
    }

    /// Whether something streams (or did a moment ago).
    pub(crate) fn streaming(&self, now: Instant) -> bool {
        let r = self.readers.lock();
        !r.active.is_empty()
            || r.gone
                .as_ref()
                .is_some_and(|(at, _)| now.saturating_duration_since(*at) < LINGER)
    }

    /// PHOENIX PATCH: what the readers need, most wanted first: what each one plays next
    /// (in turns), a little before where it started, the rest of its file onwards, and only
    /// then the parts of the file before it.
    pub(crate) fn focus(&self, lengths: &Lengths, now: Instant) -> Focus {
        let r = self.readers.lock();
        // The newest one is what the viewer did last.
        let mut readers: Vec<&StreamState> = r.active.values().rev().collect();
        let lingering = readers.is_empty();
        if let Some((at, last)) = &r.gone
            && lingering
            && now.saturating_duration_since(*at) < LINGER
        {
            readers.push(last);
        }
        let mut focus = Focus::default();
        let mut windows = Vec::with_capacity(readers.len());
        let (mut soon, mut later, mut tails) = (Vec::new(), Vec::new(), Vec::new());
        for s in &readers {
            let window = s.pieces(
                lengths,
                s.position,
                s.position.saturating_add(s.demand.window.max(1)),
            );
            let urgent = s.pieces(
                lengths,
                s.position,
                s.position.saturating_add(s.demand.urgent.max(1)),
            );
            if s.origin < u64::from(lengths.default_piece_length()) && s.demand.tail > 0 {
                tails.push(s.pieces(
                    lengths,
                    s.file_len.saturating_sub(s.demand.tail),
                    s.file_len,
                ));
            }
            soon.push(urgent.start..urgent.end.min(window.end));
            later.push(urgent.end.min(window.end)..window.end);
            focus.urgent.push(urgent);
            focus.starving |= !lingering
                && s.waiting_since
                    .is_some_and(|w| now.saturating_duration_since(w) > STARVING_AFTER);
            windows.push(window);
        }
        in_turns(&soon, &mut focus.lanes);
        focus.lanes.append(&mut tails);
        in_turns(&later, &mut focus.lanes);
        focus.near = focus.lanes.len();
        for s in &readers {
            focus.lanes.push(s.pieces(
                lengths,
                s.origin.min(s.position).saturating_sub(s.demand.behind),
                s.position,
            ));
        }
        for (s, window) in readers.iter().zip(&windows) {
            let file = s.pieces(lengths, 0, s.file_len);
            focus.lanes.push(window.end..file.end);
            focus.lanes.push(file.start..window.start);
        }
        focus
    }

    pub(crate) fn wake_streams_on_piece_completed(
        &self,
        piece_id: ValidPieceIndex,
        lengths: &Lengths,
    ) {
        for (id, s) in &mut self.readers.lock().active {
            if s.current_piece(lengths).map(|p| p.id) == Some(piece_id)
                && let Some(waker) = s.waker.take()
            {
                debug!(stream_id = *id, piece_id = piece_id.get(), "waking stream");
                waker.wake();
            }
        }
    }

    /// Returns whether others are still open, so that only what they need counts now.
    fn drop_stream(&self, stream_id: StreamId) -> bool {
        debug!(stream_id, "dropping stream");
        let mut r = self.readers.lock();
        let Some(mut last) = r.active.remove(&stream_id) else {
            return false;
        };
        if r.active.is_empty() {
            last.waker = None;
            r.gone = Some((Instant::now(), last));
            return false;
        }
        true
    }

    pub(crate) fn streamed_file_ids(&self) -> Vec<usize> {
        let r = self.readers.lock();
        r.active.values().map(|s| s.file_id).collect()
    }
}

pub struct FileStream {
    torrent: ManagedTorrentHandle,
    metadata: Arc<TorrentMetadata>,
    streams: Arc<TorrentStreams>,
    stream_id: usize,
    file_id: usize,
    position: u64,

    // file params
    file_len: u64,
    file_torrent_abs_offset: u64,

    _blocking_permit: OwnedSemaphorePermit,
}

macro_rules! map_io_err {
    ($e:expr) => {
        $e.map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e))
    };
}

macro_rules! poll_try_io {
    ($e:expr) => {{
        let e = map_io_err!($e);
        match e {
            Ok(r) => r,
            Err(e) => {
                debug!("stream error {e:#}");
                return Poll::Ready(Err(e));
            }
        }
    }};
}

impl AsyncRead for FileStream {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        tbuf: &mut tokio::io::ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        // if the file is over, return 0
        if self.position == self.file_len {
            debug!(
                stream_id = self.stream_id,
                file_id = self.file_id,
                "stream completed, EOF"
            );
            return Poll::Ready(Ok(()));
        }

        let current = poll_try_io!(
            self.metadata
                .lengths()
                .compute_current_piece(self.position, self.file_torrent_abs_offset)
                .context("invalid position")
        );

        // if the piece is not there, register to wake when it is
        // check if we have the piece for real
        let have = poll_try_io!(self.torrent.with_chunk_tracker(|ct| {
            let have = ct.get_have_pieces().as_slice()[current.id.get() as usize];
            if !have {
                self.streams
                    .register_waker(self.stream_id, cx.waker().clone());
            }
            have
        }));
        if !have {
            debug!(stream_id = self.stream_id, file_id = self.file_id, piece_id = %current.id, "poll pending, not have");
            return Poll::Pending;
        }

        // actually stream the piece
        let buf = tbuf.initialize_unfilled();
        let file_remaining = self.file_len - self.position;
        let bytes_to_read: usize = poll_try_io!(
            (buf.len() as u64)
                .min(current.piece_remaining as u64)
                .min(file_remaining)
                .try_into()
        );

        let buf = &mut buf[..bytes_to_read];

        let start = Instant::now();
        poll_try_io!(poll_try_io!(self.torrent.shared.spawner.block_in_place(
            || {
                self.torrent.with_storage_and_file(
                    self.file_id,
                    |files, _fi| {
                        files.pread_exact(self.file_id, self.position, buf)?;
                        Ok::<_, anyhow::Error>(())
                    },
                    &self.metadata,
                )
            }
        )));

        trace!(
            buflen = buf.len(),
            stream_id = self.stream_id,
            file_id = self.file_id,
            read_time = ?start.elapsed(),
            "will write bytes"
        );

        let position = self.position + bytes_to_read as u64;
        self.position = position;
        self.streams.with_stream(self.stream_id, |s| {
            s.position = position;
            s.waiting_since = None;
        });
        tbuf.advance(bytes_to_read);

        Poll::Ready(Ok(()))
    }
}

impl AsyncSeek for FileStream {
    fn start_seek(
        mut self: std::pin::Pin<&mut Self>,
        position: std::io::SeekFrom,
    ) -> std::io::Result<()> {
        let end_i64 = map_io_err!(TryInto::<i64>::try_into(self.file_len))?;
        let new_pos: i64 = match position {
            SeekFrom::Start(s) => map_io_err!(s.try_into())?,
            SeekFrom::End(e) => map_io_err!(TryInto::<i64>::try_into(self.file_len))? + e,
            SeekFrom::Current(o) => map_io_err!(TryInto::<i64>::try_into(self.position))? + o,
        };

        if new_pos < 0 || new_pos > end_i64 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                anyhow::anyhow!("invalid seek"),
            ));
        }

        self.as_mut().jump_to(map_io_err!(new_pos.try_into())?);
        debug!(stream_id = self.stream_id, position = self.position, "seek");
        Ok(())
    }

    fn poll_complete(
        self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
    ) -> Poll<std::io::Result<u64>> {
        Poll::Ready(Ok(self.position))
    }
}

impl Drop for FileStream {
    fn drop(&mut self) {
        // PHOENIX PATCH: a player that jumps may open the new place before it closes the old one.
        if self.streams.drop_stream(self.stream_id) {
            self.torrent.readers_changed();
        }
    }
}

impl ManagedTorrent {
    fn with_storage_and_file<F, R>(
        &self,
        file_id: usize,
        f: F,
        metadata: &TorrentMetadata,
    ) -> anyhow::Result<R>
    where
        F: FnOnce(&dyn TorrentStorage, &FileInfo) -> R,
    {
        self.with_state(|s| {
            let files = match s {
                crate::ManagedTorrentState::Paused(p) => &*p.files,
                crate::ManagedTorrentState::Live(l) => &*l.files,
                s => anyhow::bail!("with_storage_and_file: invalid state: {}", s.name()),
            };
            let fi = metadata.file_infos.get(file_id).context("invalid file")?;
            Ok(f(files, fi))
        })
    }

    fn streams(&self) -> anyhow::Result<Arc<TorrentStreams>> {
        self.with_state(|s| match s {
            crate::ManagedTorrentState::Paused(p) => Ok(p.streams.clone()),
            crate::ManagedTorrentState::Live(l) => Ok(l.streams.clone()),
            s => anyhow::bail!("streams: invalid state {}", s.name()),
        })
    }

    fn maybe_reconnect_needed_peers_for_file(&self, file_id: usize) -> bool {
        // If we have the full file, don't bother.
        if self.is_file_finished(file_id) {
            return false;
        }
        self.with_state(|state| {
            if let crate::ManagedTorrentState::Live(l) = &state {
                l.reconnect_all_not_needed_peers();
            }
        });
        true
    }

    /// PHOENIX PATCH: a reader came or jumped: peers turn to what it needs at once.
    fn readers_changed(&self) {
        self.with_state(|state| {
            if let crate::ManagedTorrentState::Live(l) = &state {
                l.on_readers_changed();
            }
        });
    }

    fn is_file_finished(&self, file_id: usize) -> bool {
        let metadata = self.metadata.load();
        let metadata = match metadata.as_ref() {
            Some(r) => r,
            None => return false,
        };
        // TODO: would be nice to remove locking
        self.with_chunk_tracker(|ct| ct.is_file_finished(&metadata.file_infos[file_id]))
            .unwrap_or(false)
    }

    pub async fn stream(self: Arc<Self>, file_id: usize) -> anyhow::Result<FileStream> {
        self.stream_from(file_id, 0, Demand::default()).await
    }

    /// PHOENIX PATCH: reads what has arrived of a file, verified or not; `false` while some
    /// of it is missing. Good for guessing what to fetch next and nothing else: anyone in
    /// the swarm may have made it up.
    pub fn peek_unverified(
        &self,
        file_id: usize,
        position: u64,
        buf: &mut [u8],
    ) -> anyhow::Result<bool> {
        let metadata = self
            .metadata
            .load_full()
            .context("torrent metadata is not resolved")?;
        let file = metadata.file_infos.get(file_id).context("invalid file")?;
        let end = position
            .checked_add(buf.len() as u64)
            .filter(|end| *end <= file.len)
            .context("outside the file")?;
        let from = file.offset_in_torrent;
        if !self
            .live()
            .is_some_and(|l| l.has_bytes(from + position..from + end))
        {
            return Ok(false);
        }
        self.shared.spawner.block_in_place(|| {
            self.with_storage_and_file(
                file_id,
                |files, _| files.pread_exact(file_id, position, buf),
                &metadata,
            )
        })??;
        Ok(true)
    }

    /// PHOENIX PATCH: opens a stream at `position`, so that nothing is fetched for the
    /// start of the file first.
    pub async fn stream_from(
        self: Arc<Self>,
        file_id: usize,
        position: u64,
        demand: Demand,
    ) -> anyhow::Result<FileStream> {
        // Streams need live or paused state, so wait out the initial check
        // of existing data instead of failing while it runs.
        self.wait_until_initialized().await?;
        let metadata = self
            .metadata
            .load_full()
            .context("torrent metadata is not resolved")?;
        let (fd_len, fd_offset) = self.with_storage_and_file(
            file_id,
            |_fd, fi| (fi.len, fi.offset_in_torrent),
            &metadata,
        )?;
        let streams = self.streams()?;
        let blocking_permit = self.shared().spawner.semaphore().acquire_owned().await?;
        let position = position.min(fd_len);
        let stream_id = streams.add(StreamState {
            file_id,
            origin: position,
            position,
            demand,
            waker: None,
            waiting_since: None,
            file_len: fd_len,
            file_abs_offset: fd_offset,
        });
        let s = FileStream {
            stream_id,
            streams,
            file_id,
            position,

            file_len: fd_len,
            file_torrent_abs_offset: fd_offset,
            _blocking_permit: blocking_permit,
            torrent: self,
            metadata,
        };
        s.torrent.maybe_reconnect_needed_peers_for_file(file_id);
        s.torrent.readers_changed();

        debug!(stream_id = s.stream_id, file_id, "started stream");

        Ok(s)
    }
}

impl FileStream {
    pub fn position(&self) -> u64 {
        self.position
    }

    /// PHOENIX PATCH: changes how much is fetched around the position.
    pub fn set_demand(&self, demand: Demand) {
        self.streams
            .with_stream(self.stream_id, |s| s.demand = demand);
    }

    fn jump_to(&mut self, new_pos: u64) {
        if new_pos == self.position {
            return;
        }
        self.position = new_pos;
        self.streams.with_stream(self.stream_id, |s| {
            s.origin = new_pos;
            s.position = new_pos;
        });
        self.torrent.readers_changed();
    }

    pub fn len(&self) -> u64 {
        self.file_len
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIB: u64 = 1024 * 1024;

    /// A reader of a 100 MiB file that wants 2 MiB at once, 4 MiB soon and 3 MiB of the end.
    fn reader(origin: u64) -> StreamState {
        StreamState {
            file_id: 0,
            file_len: 100 * MIB,
            file_abs_offset: 0,
            origin,
            position: origin,
            demand: Demand {
                window: 4 * MIB,
                urgent: 2 * MIB,
                behind: MIB,
                tail: 3 * MIB,
            },
            waker: None,
            waiting_since: None,
        }
    }

    /// The pieces (1 MiB each) in the order they are wanted, and how many of them are near.
    fn order(readers: &[u64]) -> (Vec<u32>, usize) {
        let lengths = Lengths::new(100 * MIB, MIB as u32).unwrap();
        let streams = TorrentStreams::default();
        for origin in readers {
            streams.add(reader(origin * MIB));
        }
        let focus = streams.focus(&lengths, Instant::now());
        let near = focus.lanes[..focus.near].iter().map(|l| l.len()).sum();
        (focus.lanes.into_iter().flatten().collect(), near)
    }

    #[test]
    fn a_reader_at_the_start_gets_the_end_of_the_file_early() {
        let (order, near) = order(&[0]);
        assert_eq!(order[..7], [0, 1, 97, 98, 99, 2, 3]);
        assert_eq!(near, 7);
        assert_eq!(order[7..10], [4, 5, 6]);
    }

    #[test]
    fn a_reader_in_the_middle_gets_what_follows_then_what_came_before() {
        let (order, near) = order(&[50]);
        assert_eq!(order[..5], [50, 51, 52, 53, 49]);
        assert_eq!(near, 4);
        assert_eq!(order[5..8], [54, 55, 56]);
        assert_eq!(order[order.len() - 50..][..2], [0, 1]);
    }

    /// The place a player left counts until it opens another one, and not beside others.
    #[test]
    fn a_closed_reader_counts_only_while_there_is_no_other() {
        let lengths = Lengths::new(100 * MIB, MIB as u32).unwrap();
        let streams = TorrentStreams::default();
        let first = |s: &TorrentStreams| s.focus(&lengths, Instant::now()).lanes[0].start;
        let old = streams.add(reader(20 * MIB));
        let new = streams.add(reader(50 * MIB));
        assert!(streams.drop_stream(old));
        assert_eq!(first(&streams), 50);
        assert_eq!(streams.focus(&lengths, Instant::now()).urgent.len(), 1);
        assert!(!streams.drop_stream(new));
        assert!(!streams.drop_stream(new));
        assert_eq!(first(&streams), 50);
        let later = Instant::now() + LINGER;
        assert!(streams.focus(&lengths, later).lanes.is_empty());
    }

    /// What each needs at once comes before what any of them needs later.
    #[test]
    fn readers_take_turns_and_the_newest_goes_first() {
        let (order, near) = order(&[0, 50]);
        assert_eq!(order[..11], [50, 0, 51, 1, 97, 98, 99, 52, 2, 53, 3]);
        assert_eq!(near, 11);
    }
}
