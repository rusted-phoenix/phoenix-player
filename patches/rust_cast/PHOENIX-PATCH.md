# rust_cast 0.21.0, patched for Phoenix Player

Upstream: crates.io `rust_cast` 0.21.0 (MIT, see LICENSE). Used through `[patch.crates-io]`.

Change: the media LOAD request can carry side-loaded WebVTT subtitle tracks
(`LoadOptions::text_tracks`, `LoadOptions::active_track_ids` -> `media.tracks` and
`activeTrackIds`), so the Default Media Receiver shows the subtitle chosen in the app.
`LoadOptions` is no longer `Copy`.

Change: `LoadOptions::hls_segment_format` / `hls_video_segment_format` set the LOAD
request's `media.hlsSegmentFormat` / `hlsVideoSegmentFormat`, for HLS streams whose
segments are fragmented MP4 (the receiver assumes MPEG-TS otherwise).

The LOAD request's JSON is built by `channels::media::load_payload`, split out of
`MediaChannel::load_with_queue` so it can be tested without a device.

Change: `load_with_queue`'s fallback (a status broadcast without our request id that shows
the loaded URL) skips idle entries. Loading the same URL again (a new subtitle) made the
receiver broadcast the replaced session as IDLE first, and that old media session id was
taken for the new one; the next pause/seek then failed with `INVALID_MEDIA_SESSION_ID`.

Change: timeouts. `CastDevice::connect*` connects with a 5 s timeout and sets 15 s socket
read/write timeouts (`tcp_connect`); `MessageManager::receive_find_map` gives up after
`RESPONSE_TIMEOUT` (30 s; `MessageManager::with_response_timeout` for tests) with "no answer
from the cast device in time". Before, a TV that was off, gone from the network or that
never answered a request (e.g. a closed app's channel, while heartbeats kept arriving)
blocked the calling thread forever.
