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
