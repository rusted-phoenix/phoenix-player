import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../l10n/app_localizations.dart';
import '../../../src/rust/api/catalog.dart' as catalog;
import 'library_providers.dart';

/// Where titles, posters and ratings come from right now; `null` without
/// the Rust bridge (tests). Follows the source while the app runs: when TMDB
/// rejects the built-in token the app uses the Stremio catalog instead, and
/// every catalog list reloads.
class MetadataSourceNotifier extends Notifier<catalog.MetadataProviderInfo?> {
  @override
  catalog.MetadataProviderInfo? build() {
    final catalog.MetadataProviderInfo info;
    try {
      info = catalog.metadataProvider();
    } catch (_) {
      return null;
    }
    var alive = true;
    ref.onDispose(() => alive = false);
    unawaited(_follow(info, () => alive));
    return info;
  }

  Future<void> _follow(
    catalog.MetadataProviderInfo first,
    bool Function() alive,
  ) async {
    var known = first;
    while (alive()) {
      final catalog.MetadataProviderInfo next;
      try {
        next = await catalog.waitMetadataProviderChange(
          knownGeneration: known.generation,
        );
      } catch (_) {
        return;
      }
      if (!alive()) return;
      // A switch the user made in Settings already reloaded the lists.
      if (next.tmdbRejected && !known.tmdbRejected) {
        invalidateCatalogQueries(ref);
      }
      known = next;
      state = next;
    }
  }
}

/// The active metadata source (see [MetadataSourceNotifier]).
final metadataSourceProvider =
    NotifierProvider<MetadataSourceNotifier, catalog.MetadataProviderInfo?>(
      MetadataSourceNotifier.new,
    );

/// Whether ratings and the Top rated row come from TMDB.
final usesTmdbProvider = Provider<bool>(
  (ref) =>
      ref.watch(metadataSourceProvider)?.source == catalog.MetadataSource.tmdb,
);

/// Home's Top rated row title: names IMDb only when the ratings are IMDb's.
String topRatedTitle(AppLocalizations l, {required bool tmdb}) =>
    tmdb ? l.homeTopRatedTmdb : l.homeTopRated;

/// Whether this build carries a TMDB token (else "TMDB" means Cinemeta).
final tmdbBuiltInProvider = Provider<bool>((ref) {
  try {
    return catalog.tmdbBuiltIn();
  } catch (_) {
    return false;
  }
});

/// Whether the user saved their own TMDB token (it stays in the OS keychain;
/// Dart never reads it back).
class OwnTmdbTokenNotifier extends Notifier<bool> {
  @override
  bool build() {
    try {
      return catalog.hasTmdbOwnToken();
    } catch (_) {
      return false;
    }
  }

  /// Checks `token` with TMDB and saves it unless TMDB rejects it.
  Future<catalog.TmdbTokenCheck> save(String token) async {
    final result = await catalog.saveTmdbOwnToken(token: token);
    if (result != catalog.TmdbTokenCheck.rejected) {
      state = true;
      ref.read(settingsProvider.notifier).ownTmdbTokenChanged();
    }
    return result;
  }

  /// Deletes the saved token.
  Future<void> clear() async {
    await catalog.clearTmdbOwnToken();
    state = false;
    ref.read(settingsProvider.notifier).ownTmdbTokenChanged();
  }
}

/// See [OwnTmdbTokenNotifier].
final ownTmdbTokenProvider = NotifierProvider<OwnTmdbTokenNotifier, bool>(
  OwnTmdbTokenNotifier.new,
);
