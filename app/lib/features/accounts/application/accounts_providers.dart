import 'dart:async';

import 'package:flutter/widgets.dart' show AppLifecycleListener;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart' show AnyhowException;

import '../../../src/rust/api/accounts.dart' as accounts;
import '../../browse/application/library_providers.dart';
import '../../../l10n/l10n.dart';
import '../../diagnostics/application/error_report.dart';

/// Trakt connection status (configured in this build? signed in? username).
final traktStatusProvider = FutureProvider<accounts.TraktStatusItem>(
  (ref) => accounts.traktStatus(),
);

/// OpenSubtitles.com sign-in status (+ remaining downloads today).
final openSubtitlesStatusProvider = FutureProvider<accounts.OpenSubtitlesStatusItem>(
  (ref) => accounts.opensubtitlesStatus(),
);

/// [syncWithTrakt] from a page, also when that page is closed meanwhile (`ref`
/// itself fails then). A failed sync may have ended an expired session, so the
/// account status is read again then.
Future<accounts.TraktSyncReportItem> runTraktSync(WidgetRef ref) async {
  final app = ProviderScope.containerOf(ref.context, listen: false);
  try {
    return await syncWithTrakt(app);
  } catch (_) {
    app.invalidate(traktStatusProvider);
    rethrow;
  }
}

/// Runs a two-way Trakt sync and reloads the local library so imported
/// Favorites / Watched show up immediately. Also after a failure: what Trakt
/// has is stored first, before anything is sent there.
Future<accounts.TraktSyncReportItem> syncWithTrakt(ProviderContainer app) async {
  try {
    return await accounts.traktSyncNow();
  } finally {
    app.read(libraryProvider.notifier).reload();
  }
}

/// How often the app syncs with Trakt in the background while it runs.
const traktAutoSyncInterval = Duration(minutes: 30);

/// Least time between two background syncs when the app comes back to the
/// foreground.
const traktResumeSyncGap = Duration(minutes: 5);

/// Keeps the library in step with Trakt while the app runs, so changes made on
/// another device show up here: syncs at launch, every [traktAutoSyncInterval],
/// and when the app comes back to the foreground (at most once every
/// [traktResumeSyncGap]). Only when an account is connected. Never throws
/// (offline / not configured / tests without the Rust bridge).
final traktAutoSyncProvider = Provider<void>((ref) {
  var disposed = false;
  var running = false;
  DateTime? last;
  Future<void> sync({Duration minGap = Duration.zero}) async {
    final now = DateTime.now();
    final previous = last;
    if (disposed || running || (previous != null && now.difference(previous) < minGap)) return;
    running = true;
    last = now;
    try {
      final status = await accounts.traktStatus();
      if (!status.connected || disposed) return;
      try {
        await accounts.traktSyncNow();
      } finally {
        // Also after a failure, as in [syncWithTrakt].
        if (!disposed) ref.read(libraryProvider.notifier).reload();
      }
    } catch (_) {
      // Offline, or the session expired and was signed out: show the real state.
      if (!disposed) ref.invalidate(traktStatusProvider);
    } finally {
      running = false;
    }
  }

  unawaited(sync());
  final timer = Timer.periodic(traktAutoSyncInterval, (_) => unawaited(sync()));
  final lifecycle = AppLifecycleListener(onResume: () => unawaited(sync(minGap: traktResumeSyncGap)));
  ref.onDispose(() {
    disposed = true;
    timer.cancel();
    lifecycle.dispose();
  });
});

/// Human summary of a sync report: one line with what it did and, if there is
/// something Trakt doesn't have, a second one naming it.
String describeTraktSync(accounts.TraktSyncReportItem r) {
  final l = currentL10n;
  final parts = <String>[
    if (r.importedBookmarks > 0) l.syncFavoritesImported(r.importedBookmarks),
    if (r.importedWatched > 0) l.syncMoviesImported(r.importedWatched),
    if (r.importedEpisodes > 0) l.syncEpisodesImported(r.importedEpisodes),
    if (r.importedShows > 0) l.syncShowsImported(r.importedShows),
    if (r.pushedBookmarks > 0) l.syncFavoritesSent(r.pushedBookmarks),
    if (r.pushedWatched > 0) l.syncMoviesSent(r.pushedWatched),
    if (r.pushedEpisodes > 0) l.syncEpisodesSent(r.pushedEpisodes),
    if (r.pushedShows > 0) l.syncShowsSent(r.pushedShows),
    if (r.removedHere > 0) l.syncRemovedHere(r.removedHere),
    if (r.removedOnTrakt > 0) l.syncRemovedOnTrakt(r.removedOnTrakt),
  ];
  final done = parts.isEmpty ? l.syncAlreadyInSync : l.syncSummary(parts.join(', '));
  if (r.notFound.isEmpty) return done;
  var titles = r.notFound
      .take(_maxTitlesNotFound)
      .map((t) => t.episodes == 0 ? t.title : l.syncNotFoundEpisodes(t.title, t.episodes))
      .join(', ');
  final more = r.notFound.length - _maxTitlesNotFound;
  if (more > 0) titles = l.syncNotFoundMore(titles, more);
  return [
    '$done\n${l.syncNotFound(titles)}',
    if (r.notFound.any((t) => t.episodes > 0)) l.syncNotFoundNumbering,
  ].join(' ');
}

/// Titles Trakt doesn't have that a sync result names; the rest is a number.
const _maxTitlesNotFound = 5;

/// Short, user-facing text for an account error (no Rust backtrace). A failure
/// category goes to the on-device error log (a cancelled sign-in is no error).
String friendlyAccountError(Object e, {String operation = 'accounts'}) {
  final text = _accountErrorText(e);
  if (!text.contains('was cancelled')) logError(operation, e);
  return text;
}

String _accountErrorText(Object e) {
  var msg = e is AnyhowException ? e.message : '$e';
  final trace = msg.indexOf('Stack backtrace');
  if (trace >= 0) msg = msg.substring(0, trace);
  msg = msg.trim();
  if (msg.contains('invalid_client')) {
    return currentL10n.errorTraktClientId;
  }
  if (msg.contains('Trakt sign-in expired')) {
    return currentL10n.errorTraktSessionExpired;
  }
  if (msg.contains('HTTP 401') && msg.contains('OpenSubtitles')) {
    return currentL10n.errorOsLogin;
  }
  if (msg.contains('HTTP 403') && msg.contains('OpenSubtitles')) {
    return currentL10n.errorOsApiKey;
  }
  return msg;
}
