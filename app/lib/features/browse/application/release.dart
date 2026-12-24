import 'dart:async';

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

/// When [movie] comes out, for its own page. Search hits of the Stremio catalog
/// carry no more than a year: for a movie that could be new, its details tell.
ReleaseItem? watchRelease(WidgetRef ref, MovieItem movie) {
  final known = movie.release;
  final year = movie.year;
  if (known?.date != null || (year != null && year < ref.watch(clockProvider)().year)) return known;
  final full = ref.watch(titleDetailsProvider((id: movie.imdbId, isMovie: true))).value;
  return full is MovieItem ? full.release ?? known : known;
}
