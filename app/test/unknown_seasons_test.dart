import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/desktop_browse_screen.dart';
import 'package:phoenix/ui/desktop/desktop_home_screen.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

import 'support/tv_app.dart' show libraryOf;

/// What a series from Trakt's watchlist or history looks like: nobody has said
/// yet how many seasons it has.
const _unknown = StoredMediaItem(
  imdbId: 'tt0000001',
  isMovie: false,
  title: 'Open Skies',
  year: 2011,
  numSeasons: 0,
  addedAt: 1,
);

ShowItem _show(String id, String title, int seasons) =>
    ShowItem(imdbId: id, title: title, year: 2011, numSeasons: seasons, synopsis: '');

class _Library extends LibraryNotifier {
  @override
  LibraryState build() => libraryOf(
    favorites: [LibraryEntry.fromStored(_unknown)],
    watched: [LibraryEntry.fromStored(_unknown)],
  );
}

class _NoWatching extends ContinueWatchingNotifier {
  @override
  List<WatchProgressItem> build() => const [];
}

Future<void> _pump(WidgetTester tester, Widget page) async {
  tester.view.physicalSize = const Size(1280, 3200);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    ProviderScope(
      overrides: <Override>[
        libraryProvider.overrideWith(_Library.new),
        homeFeedProvider.overrideWith(
          (ref) async => HomeFeed(
            spotlight: const [],
            topTenMovies: const [],
            trendingShows: [_show('tt0000001', 'Open Skies', 0), _show('tt0000002', 'Open Seas', 2)],
          ),
        ),
        newReleasesProvider.overrideWith((ref) async => const []),
        topRatedMoviesProvider.overrideWith((ref) async => const []),
        hasTasteHistoryProvider.overrideWithValue(false),
        continueWatchingProvider.overrideWith(_NoWatching.new),
      ],
      child: MaterialApp(
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        theme: phoenixTheme(),
        home: Scaffold(body: page),
      ),
    ),
  );
  await tester.pumpAndSettle();
}

void main() {
  for (final watched in [false, true]) {
    testWidgets('a series from Trakt has no "0 seasons" in ${watched ? 'Watched' : 'Favorites'}', (tester) async {
      await _pump(tester, DesktopLibraryScreen(watched: watched));
      expect(find.text('Open Skies'), findsOneWidget);
      expect(find.textContaining('0 seasons'), findsNothing);
      expect(find.text('2011'), findsOneWidget);
    });
  }

  testWidgets('nor on Home', (tester) async {
    await _pump(tester, const DesktopHomeScreen());
    expect(find.text('Open Skies'), findsOneWidget);
    expect(find.textContaining('0 seasons'), findsNothing);
    expect(find.text('2011'), findsOneWidget);
    expect(find.text('2011 · 2 seasons'), findsOneWidget);
  });
}
