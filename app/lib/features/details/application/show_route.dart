import '../../../src/rust/api/types.dart';

/// `/show` route extra when a specific episode should open first (Home
/// "New episodes"). A plain [ShowItem] extra opens the show as usual.
class ShowRoute {
  const ShowRoute(this.show, {this.season, this.episode});

  final ShowItem show;
  final int? season;
  final int? episode;

  /// The episode to open first, when both parts are set.
  ({int season, int episode})? get requested {
    final s = season;
    final e = episode;
    return s == null || e == null ? null : (season: s, episode: e);
  }
}
