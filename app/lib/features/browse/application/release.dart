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

/// A later day than this many years after the movie's own is a rerun's (the same
/// number as in Rust).
const _rerunYears = 2;

bool _hasDay(ReleaseItem? release) => release != null && releaseDate(release) != null;

int _yearOf(ReleaseItem release) =>
    DateTime.fromMillisecondsSinceEpoch(release.outFrom * Duration.millisecondsPerDay, isUtc: true).year;

/// Whether [later] can be the release of a movie that [own] tells about.
bool _fits(ReleaseItem later, ReleaseItem own) => own.inTheMaking || _yearOf(later) <= _yearOf(own) + _rerunYears;

/// When a movie comes out, from what a list said and what its details say.
///
/// An exact day in the details decides, whether it is later or earlier than the
/// list's. Details without one never take back a day the list knows, nor a later
/// year. The Rust side goes by the same rule for More Like This and Top picks.
ReleaseItem? agreedRelease(ReleaseItem? listed, ReleaseItem? details) {
  if (listed == null || details == null) return details ?? listed;
  if (_hasDay(details)) return details;
  // A status is as new as the details that have it, so only years compare.
  final saysMore = _hasDay(listed) || (!listed.inTheMaking && listed.outFrom > details.outFrom);
  return saysMore && _fits(listed, details) ? listed : details;
}

/// The same for two lists, whichever came first: an exact day beats a year, and
/// of two alike the later one counts, as films are put off far more often than
/// brought forward.
ReleaseItem? latestRelease(ReleaseItem? listed, ReleaseItem? known) {
  if (listed == null || known == null) return known ?? listed;
  if (_hasDay(listed) != _hasDay(known)) {
    return _hasDay(known) ? agreedRelease(known, listed) : agreedRelease(listed, known);
  }
  final (later, other) = listed.outFrom > known.outFrom ? (listed, known) : (known, listed);
  return _hasDay(later) || later.inTheMaking || _fits(later, other) ? later : other;
}

/// How long after its day a movie's release may still turn out to be another:
/// lists and saved titles can be older than a postponement.
const _settledAfterDays = 90;

/// What is known about the releases of the movies seen since the app started, by
/// IMDb id: what their details said, else the most any poster was given. Every
/// poster looks here ([watchRelease]), so one that came with an old date or none
/// agrees with the movie's page and with the other posters, without asking for
/// anything itself. Weaker news never replace stronger.
class FreshReleases extends Notifier<Map<String, ReleaseItem>> {
  /// Movies whose details have an exact day: no list changes it.
  final _confirmed = <String>{};

  /// What posters brought along in this frame.
  final _heard = <String, ReleaseItem>{};

  @override
  Map<String, ReleaseItem> build() {
    _confirmed.clear();
    _heard.clear();
    return const {};
  }

  /// When a movie comes out that was [listed] like this and is [known] like that.
  ReleaseItem? resolve(String id, ReleaseItem? listed, ReleaseItem? known) =>
      _confirmed.contains(id) ? known : latestRelease(listed, known);

  /// Takes over what [details] say; [listed] is what was known before.
  void note(MovieItem details, {ReleaseItem? listed}) {
    if (!ref.mounted) return;
    final id = details.imdbId;
    final release = agreedRelease(resolve(id, listed, state[id]), details.release);
    if (_hasDay(details.release)) _confirmed.add(id);
    if (release != null && release != state[id]) state = {...state, id: release};
  }

  /// Takes over what a poster was given, if it says more than what is known.
  /// Only what can matter for a badge is kept. Safe while widgets are built: the
  /// news of all posters follow together afterwards.
  void hear(MovieRelease movie, int today) {
    final listed = movie.listed;
    if (listed == null || _confirmed.contains(movie.id)) return;
    if (listed.outFrom + (_hasDay(listed) ? _settledAfterDays : 0) <= today) return;
    final known = _heard[movie.id] ?? state[movie.id];
    final release = latestRelease(listed, known);
    if (release == null || release == known) return;
    if (_heard.isEmpty) scheduleMicrotask(_tell);
    _heard[movie.id] = release;
  }

  void _tell() {
    if (!ref.mounted || _heard.isEmpty) return;
    // Details may have arrived in between.
    final news = {
      for (final MapEntry(key: id, value: heard) in _heard.entries) id: resolve(id, heard, state[id])!,
    };
    _heard.clear();
    state = {...state, ...news};
  }
}

final freshReleasesProvider = NotifierProvider<FreshReleases, Map<String, ReleaseItem>>(FreshReleases.new);

/// When a movie comes out, as far as known by now. Rebuilds only the widgets of
/// a movie whose release changed, and never makes a request.
ReleaseItem? watchRelease(WidgetRef ref, MovieRelease movie) {
  final fresh = ref.watch(freshReleasesProvider.notifier);
  if (movie.listed != null) fresh.hear(movie, ref.watch(todayProvider));
  return ref.watch(freshReleasesProvider.select((known) => fresh.resolve(movie.id, movie.listed, known[movie.id])));
}

/// Works a row of suggestions out again when one of its [movies] turns out not
/// to be out yet: Rust leaves it out then and the next one takes its place. The
/// lists it needs are still there, so this is no new search. Once per movie: if
/// Rust knows better and keeps it, that's the end of it.
void refillWhenUpcoming(Ref ref, Iterable<MovieItem> movies) {
  final ids = {for (final m in movies) m.imdbId};
  final today = ref.read(todayProvider);
  Set<String> upcoming(Map<String, ReleaseItem> known) => {
    for (final id in ids) if (isUpcoming(known[id], today)) id,
  };
  final before = upcoming(ref.read(freshReleasesProvider));
  ref.listen(freshReleasesProvider.select((known) => upcoming(known).difference(before).isNotEmpty), (_, more) {
    if (more) ref.invalidateSelf();
  });
}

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
