import 'dart:async';
import 'dart:math';

import 'package:flutter/widgets.dart' show AppLifecycleListener;
import 'package:flutter_riverpod/flutter_riverpod.dart';

import '../../../src/rust/api/catalog.dart' show waitReleaseNews;
import '../../../src/rust/api/types.dart';
import '../../../src/rust/frb_generated.dart' show RustLib;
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

/// The end of the day the daily picks are for, which change at midnight UTC, even if
/// Home stays open overnight.
final discoveryDayProvider = Provider<DateTime>((ref) {
  final now = ref.watch(clockProvider)().toUtc();
  final next = DateTime.utc(now.year, now.month, now.day + 1);
  final timer = Timer(next.difference(now) + const Duration(seconds: 1), ref.invalidateSelf);
  ref.onDispose(timer.cancel);
  return next;
});

/// Looks at the calendar again when the app comes back to the front: the device
/// may have slept past midnight or be in another time zone now.
final todayOnResumeProvider = Provider<void>((ref) {
  final lifecycle = AppLifecycleListener(
    onResume: () => ref
      ..invalidate(todayProvider)
      ..invalidate(discoveryDayProvider),
  );
  ref.onDispose(lifecycle.dispose);
});

/// Whether a movie isn't out yet on day [today]. What counts as its release
/// is decided in Rust (`phoenix-core` `release.rs`), here only the day is compared.
bool isUpcoming(ReleaseItem? release, int today) => release != null && release.outFrom > today;

/// Whether two answers say the same, whichever is newer.
bool sameRelease(ReleaseItem? a, ReleaseItem? b) =>
    a?.date == b?.date && a?.inTheMaking == b?.inTheMaking && a?.outFrom == b?.outFrom;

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

/// Whichever of two answers Rust gave later. It weighs everything it hears about
/// a movie and numbers its answers, so nothing needs to be compared here. Null
/// when the numbers don't tell.
ReleaseItem? _newer(ReleaseItem a, ReleaseItem b) {
  if (a.revision == 0 || b.revision == 0 || a.revision == b.revision) return null;
  return a.revision > b.revision ? a : b;
}

/// When a movie comes out, from what a list said and what its details say: the
/// newer answer, and where the two are equally new, the one that says more.
///
/// An exact day in the details decides then, whether it is later or earlier than
/// the list's. Details without one never take back a day the list knows, nor a
/// later year.
ReleaseItem? agreedRelease(ReleaseItem? listed, ReleaseItem? details) {
  if (listed == null || details == null) return details ?? listed;
  if (_newer(listed, details) case final newer?) return newer;
  if (_hasDay(details)) return details;
  // A status is as new as the details that have it, so only years compare.
  final saysMore = _hasDay(listed) || (!listed.inTheMaking && listed.outFrom > details.outFrom);
  return saysMore && _fits(listed, details) ? listed : details;
}

/// The same for two lists: where they are equally new, an exact day beats a year,
/// and of two alike the later one counts, as films are put off far more often
/// than brought forward.
ReleaseItem? latestRelease(ReleaseItem? listed, ReleaseItem? known) {
  if (listed == null || known == null) return known ?? listed;
  if (_newer(listed, known) case final newer?) return newer;
  if (_hasDay(listed) != _hasDay(known)) {
    return _hasDay(known) ? agreedRelease(known, listed) : agreedRelease(listed, known);
  }
  final (later, other) = listed.outFrom > known.outFrom ? (listed, known) : (known, listed);
  return _hasDay(later) || later.inTheMaking || _fits(later, other) ? later : other;
}

/// How long after its day a movie's release may still turn out to be another:
/// lists and saved titles can be older than a postponement.
const _settledAfterDays = 90;

/// Waits until Rust has learned that a movie shown somewhere comes out at another
/// time. Tests set their own.
final releaseNewsProvider = Provider<Future<ReleaseNewsItem> Function(int seen)?>(
  (_) => RustLib.instance.initialized ? (seen) => waitReleaseNews(seen: seen) : null,
);

/// What is known about the releases of the movies seen since the app started, by
/// IMDb id: the newest answer any poster or page was given. Every poster looks
/// here ([watchRelease]), so one that came with an old date or none agrees with
/// the movie's page and with the other posters, without asking for anything
/// itself. Older answers never replace newer ones. What Rust learns while it
/// works something else out arrives here too ([releaseNewsProvider]).
class FreshReleases extends Notifier<Map<String, ReleaseItem>> {
  /// Movies whose details have an exact day, where answers aren't numbered: no
  /// list changes it.
  final _confirmed = <String>{};

  /// What posters brought along in this frame.
  final _heard = <String, ReleaseItem>{};

  /// Movies that are long out and were never said to be anything else. No badge
  /// has to be told, but an older answer must not bring one up either.
  final _out = <String, ReleaseItem>{};

  @override
  Map<String, ReleaseItem> build() {
    _confirmed.clear();
    _heard.clear();
    _out.clear();
    if (ref.watch(releaseNewsProvider) case final next?) {
      var alive = true;
      ref.onDispose(() => alive = false);
      unawaited(_follow(next, () => alive));
    }
    return const {};
  }

  Future<void> _follow(Future<ReleaseNewsItem> Function(int seen) next, bool Function() alive) async {
    var seen = 0;
    while (alive()) {
      final ReleaseNewsItem news;
      try {
        news = await next(seen);
      } catch (_) {
        return;
      }
      if (!alive()) return;
      seen = news.seen;
      final today = ref.read(todayProvider);
      for (final movie in news.movies) {
        hear((id: movie.imdbId, listed: movie.release), today);
      }
    }
  }

  /// When a movie comes out that was [listed] like this and is [known] like that.
  ReleaseItem? resolve(String id, ReleaseItem? listed, ReleaseItem? known) =>
      _confirmed.contains(id) ? known : latestRelease(listed, known ?? _out[id]);

  /// When [movie] comes out, as far as known by now.
  ReleaseItem? of(MovieItem movie) => resolve(movie.imdbId, movie.release, state[movie.imdbId]);

  /// Takes over what [details] say; [listed] is what was known before.
  void note(MovieItem details, {ReleaseItem? listed}) {
    if (!ref.mounted) return;
    final id = details.imdbId;
    final release = agreedRelease(resolve(id, listed, state[id]), details.release);
    if (_hasDay(details.release) && details.release!.revision == 0) _confirmed.add(id);
    if (release != null && release != state[id]) state = {...state, id: release};
  }

  /// Takes over what a poster was given, if that is news. Safe while widgets are
  /// built: the news of all posters follow together afterwards.
  void hear(MovieRelease movie, int today) {
    final listed = movie.listed;
    if (listed == null || _confirmed.contains(movie.id)) return;
    final told = _heard[movie.id] ?? state[movie.id];
    final known = told ?? _out[movie.id];
    final release = latestRelease(listed, known);
    if (release == null || release == known) return;
    if (told == null && release.outFrom + (_hasDay(release) ? _settledAfterDays : 0) <= today) {
      if (release.revision > 0) _out[movie.id] = release;
      return;
    }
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

/// How often a row is asked for in one go before it goes without the movies
/// that aren't out yet.
const _rowAttempts = 3;

/// Loads a row of suggestions, in which every movie is out ([movieOf] an entry).
///
/// A release date can be learned while the row is on its way: Rust put it
/// together without knowing. It is asked for again then, before anyone sees it,
/// and later on whenever one of its movies turns out to be upcoming
/// ([refillWhenUpcoming]). The lists it needs are still there, so neither is a
/// new search.
Future<List<T>> loadReleased<T>(Ref ref, Future<List<T>> Function() load, MovieItem Function(T) movieOf) async {
  var row = await load();
  if (!ref.mounted) return row;
  final fresh = ref.read(freshReleasesProvider.notifier);
  final today = ref.read(todayProvider);
  List<T> released() => [for (final entry in row) if (!isUpcoming(fresh.of(movieOf(entry)), today)) entry];
  for (var attempt = 1; attempt < _rowAttempts && released().length < row.length; attempt++) {
    try {
      row = await load();
    } catch (_) {
      break; // What came first will do.
    }
    if (!ref.mounted) return row;
  }
  final shown = released();
  refillWhenUpcoming(ref, shown.map(movieOf));
  return shown;
}

/// Works a row of suggestions out again when one of its [movies] turns out not
/// to be out yet: Rust leaves it out then and the next one takes its place. The
/// lists it needs are still there, so this is no new search. Once per movie: if
/// Rust knows better and keeps it, that's the end of it.
void refillWhenUpcoming(Ref ref, Iterable<MovieItem> movies) {
  final listed = {for (final m in movies) m.imdbId: m.release};
  final today = ref.read(todayProvider);
  final fresh = ref.read(freshReleasesProvider.notifier);
  Set<String> upcoming(Map<String, ReleaseItem> known) => {
    for (final MapEntry(key: id, value: own) in listed.entries)
      if (known[id] case final news? when isUpcoming(fresh.resolve(id, own, news), today)) id,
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
