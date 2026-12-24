import 'dart:async';
import 'dart:math';

import 'package:flutter/widgets.dart' show AppLifecycleListener;
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../src/rust/api/types.dart';
import 'title_details.dart';

/// The time now; tests set their own.
final clockProvider = Provider<DateTime Function()>((_) => DateTime.now);

/// Hands the device's offset from UTC to the Rust side, which decides by the same
/// calendar what More Like This and Top picks may show. `main.dart` connects it.
final tellUtcOffsetProvider = Provider<void Function(Duration)>((_) => (_) {});

/// Days from 1970-01-01 to the calendar day of [at].
int calendarDay(DateTime at) =>
    DateTime.utc(at.year, at.month, at.day).millisecondsSinceEpoch ~/ Duration.millisecondsPerDay;

/// Today on the device's calendar ([calendarDay]); moves on at midnight, so a
/// movie stops being upcoming on its release day even while the app stays open.
final todayProvider = Provider<int>((ref) {
  final now = ref.watch(clockProvider)();
  ref.watch(tellUtcOffsetProvider)(now.timeZoneOffset);
  final next = DateTime(now.year, now.month, now.day + 1);
  final timer = Timer(next.difference(now) + const Duration(seconds: 1), ref.invalidateSelf);
  ref.onDispose(timer.cancel);
  return calendarDay(now);
});

/// Looks at the calendar again when the app comes back to the front: the device
/// may have slept past midnight or be in another time zone now.
final todayOnResumeProvider = Provider<void>((ref) {
  final lifecycle = AppLifecycleListener(onResume: () => ref.invalidate(todayProvider));
  ref.onDispose(lifecycle.dispose);
});

/// Whether a movie isn't out yet on day [today]. What counts as its release
/// is decided in Rust (`phoenix-core` `release.rs`), here only the day is compared.
bool isUpcoming(ReleaseItem? release, int today) => release != null && release.outFrom > today;

/// The day an upcoming movie comes out, if it is known exactly.
DateTime? releaseDate(ReleaseItem release) {
  final date = DateTime.tryParse(release.date ?? '');
  return date != null && calendarDay(date) == release.outFrom ? date : null;
}

/// A movie on some list, and when that list says it comes out. Everything that
/// shows an "Upcoming" badge takes this ([MovieReleaseOf.comesOut]), so it can
/// also know what the movie's details said meanwhile ([watchRelease]).
typedef MovieRelease = ({String id, ReleaseItem? listed});

extension MovieReleaseOf on MovieItem {
  MovieRelease get comesOut => (id: imdbId, listed: release);
}

extension StoredReleaseOf on StoredMediaItem {
  /// Nothing for series: they have no badge.
  MovieRelease? get comesOut => isMovie ? (id: imdbId, listed: release) : null;
}

/// When a movie comes out, from what a list said and what its details say.
///
/// An exact day in the details decides, whether it is later or earlier than the
/// list's. Details without one never take back a day the list knows. The Rust
/// side goes by the same rule for More Like This and Top picks.
ReleaseItem? agreedRelease(ReleaseItem? listed, ReleaseItem? details) {
  bool hasDay(ReleaseItem? r) => r != null && releaseDate(r) != null;
  return hasDay(details) || !hasDay(listed) ? details ?? listed : listed;
}

/// What the details of the movies opened since the app started said about their
/// release, by IMDb id. Every poster looks here ([watchRelease]), so one that
/// came with an old date or none agrees with the movie's page afterwards,
/// without asking for anything itself.
class FreshReleases extends Notifier<Map<String, ReleaseItem>> {
  @override
  Map<String, ReleaseItem> build() => const {};

  /// Takes over what [details] say; [listed] is what was known before.
  void note(MovieItem details, {ReleaseItem? listed}) {
    if (!ref.mounted) return;
    final id = details.imdbId;
    final release = agreedRelease(state[id] ?? listed, details.release);
    if (release != null && release != state[id]) state = {...state, id: release};
  }
}

final freshReleasesProvider = NotifierProvider<FreshReleases, Map<String, ReleaseItem>>(FreshReleases.new);

/// When a movie comes out, as far as known by now. Rebuilds only the widgets of
/// a movie whose release changed, and never makes a request.
ReleaseItem? watchRelease(WidgetRef ref, MovieRelease movie) =>
    ref.watch(freshReleasesProvider.select((known) => known[movie.id])) ?? movie.listed;

/// The full details of the movie [id] once they are here (asks for them). What
/// they say about its release goes to every badge.
MovieItem? watchMovieDetails(WidgetRef ref, String id, {ReleaseItem? listed}) {
  final details = ref.watch(titleDetailsProvider((id: id, isMovie: true))).value;
  if (details is! MovieItem) return null;
  final fresh = ref.read(freshReleasesProvider.notifier);
  // Providers can't change while widgets are being built.
  scheduleMicrotask(() => fresh.note(details, listed: listed));
  return details;
}

/// How long after its day a movie's release may still turn out to be another:
/// lists and saved titles can be older than a postponement.
const _settledAfterDays = 90;

/// Whether the release of [movie] is long past, so its details needn't be asked.
/// With only a year known, that year must be over for as long.
bool releaseIsSettled(MovieItem movie, int today) {
  final release = movie.release;
  final year = movie.year;
  final day = release == null ? null : releaseDate(release);
  if (day == null && year == null) return false;
  final last = day ?? DateTime(year!, 12, 31);
  return max(calendarDay(last), release?.outFrom ?? 0) + _settledAfterDays <= today;
}
