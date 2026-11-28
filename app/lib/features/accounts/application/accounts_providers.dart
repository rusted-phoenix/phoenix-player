import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart' show AnyhowException;

import '../../../src/rust/api/accounts.dart' as accounts;
import '../../browse/application/library_providers.dart';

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
  final parts = <String>[
    if (r.importedBookmarks > 0) '${r.importedBookmarks} favorites imported',
    if (r.importedWatched > 0) '${r.importedWatched} movies imported',
    if (r.importedEpisodes > 0) '${r.importedEpisodes} episodes imported',
    if (r.pushedBookmarks > 0) '${r.pushedBookmarks} favorites sent',
    if (r.pushedWatched > 0) '${r.pushedWatched} movies sent',
    if (r.pushedEpisodes > 0) '${r.pushedEpisodes} episodes sent',
  ];
  return parts.isEmpty ? 'Already in sync' : 'Synced: ${parts.join(', ')}';
}

/// Short, user-facing text for an account error (no Rust backtrace).
String friendlyAccountError(Object e) {
  var msg = e is AnyhowException ? e.message : '$e';
  final trace = msg.indexOf('Stack backtrace');
  if (trace >= 0) msg = msg.substring(0, trace);
  msg = msg.trim();
  if (msg.contains('invalid_client')) {
    return 'Trakt rejected that Client ID. Check your Trakt Client ID in Settings → Accounts.';
  }
  if (msg.contains('HTTP 401') && msg.contains('OpenSubtitles')) {
    return 'Wrong username, password, or API key.';
  }
  if (msg.contains('HTTP 403') && msg.contains('OpenSubtitles')) {
    return 'OpenSubtitles.com rejected that API key (HTTP 403). Check your consumer API key.';
  }
  return msg;
}
