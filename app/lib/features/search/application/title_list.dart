import '../../../src/rust/api/search.dart' as api;

/// Lets the title list of the search, which loads in the background, wait
/// while a video is open: the connection belongs to the video.
void pauseTitleList(bool paused) {
  try {
    api.pauseSearchTitles(paused: paused);
  } catch (_) {
    // Without the Rust bridge (tests) nothing loads.
  }
}
