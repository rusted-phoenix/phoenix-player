import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart' show AnyhowException;

import '../../../src/rust/api/accounts.dart' as accounts;
import '../../browse/application/library_providers.dart';
import '../../../l10n/l10n.dart';

/// Trakt connection status (configured in this build? signed in? username).
final traktStatusProvider = FutureProvider<accounts.TraktStatusItem>(
  (ref) => accounts.traktStatus(),
);

/// OpenSubtitles.com sign-in status (+ remaining downloads today).
final openSubtitlesStatusProvider = FutureProvider<accounts.OpenSubtitlesStatusItem>(
  (ref) => accounts.opensubtitlesStatus(),
);

/// Runs a two-way Trakt sync and reloads the local library so imported
/// Favorites / Watched show up immediately.
Future<accounts.TraktSyncReportItem> runTraktSync(WidgetRef ref) async {
  final report = await accounts.traktSyncNow();
  ref.read(libraryProvider.notifier).reload();
  return report;
}

/// One background sync per app launch when a Trakt account is connected.
/// Never throws (offline / not configured / tests without the Rust bridge).
final traktStartupSyncProvider = FutureProvider<accounts.TraktSyncReportItem?>((ref) async {
  try {
    final status = await accounts.traktStatus();
    if (!status.connected) return null;
    final report = await accounts.traktSyncNow();
    ref.read(libraryProvider.notifier).reload();
    return report;
  } catch (_) {
    return null;
  }
});

/// Human summary of a sync report.
String describeTraktSync(accounts.TraktSyncReportItem r) {
  final l = currentL10n;
  final parts = <String>[
    if (r.importedBookmarks > 0) l.syncFavoritesImported(r.importedBookmarks),
    if (r.importedWatched > 0) l.syncMoviesImported(r.importedWatched),
    if (r.importedEpisodes > 0) l.syncEpisodesImported(r.importedEpisodes),
    if (r.pushedBookmarks > 0) l.syncFavoritesSent(r.pushedBookmarks),
    if (r.pushedWatched > 0) l.syncMoviesSent(r.pushedWatched),
    if (r.pushedEpisodes > 0) l.syncEpisodesSent(r.pushedEpisodes),
    if (r.notFound > 0) l.syncNotFound(r.notFound),
  ];
  return parts.isEmpty ? l.syncAlreadyInSync : l.syncSummary(parts.join(', '));
}

/// Short, user-facing text for an account error (no Rust backtrace).
String friendlyAccountError(Object e) {
  var msg = e is AnyhowException ? e.message : '$e';
  final trace = msg.indexOf('Stack backtrace');
  if (trace >= 0) msg = msg.substring(0, trace);
  msg = msg.trim();
  if (msg.contains('invalid_client')) {
    return currentL10n.errorTraktClientId;
  }
  if (msg.contains('HTTP 401') && msg.contains('OpenSubtitles')) {
    return currentL10n.errorOsLogin;
  }
  if (msg.contains('HTTP 403') && msg.contains('OpenSubtitles')) {
    return currentL10n.errorOsApiKey;
  }
  return msg;
}
