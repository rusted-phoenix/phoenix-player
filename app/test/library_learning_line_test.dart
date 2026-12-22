import 'dart:io';

import 'package:flutter/rendering.dart' show RenderParagraph;
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/recommendations/presentation/library_progress.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/discover.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/desktop_home_screen.dart';
import 'package:phoenix/ui/mobile/mobile_home_screen.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';
import 'package:phoenix/ui/tv/tv_home_screen.dart';

const _movie = MovieItem(
  imdbId: 'tt1727587',
  title: 'Sintel',
  year: 2010,
  synopsis: '',
  genres: ['Animation'],
  rating: 7.5,
  directors: [],
  cast: [],
  sources: [],
);

class _Progress extends LibraryProgressNotifier {
  @override
  LibraryProgress? build() => null;

  void say(LibraryProgress? p) => state = p;
}

class _NoWatching extends ContinueWatchingNotifier {
  @override
  List<WatchProgressItem> build() => const [];
}

Future<_Progress> _pumpHome(WidgetTester tester, Widget home, Size size, double dpr, Locale locale) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = dpr;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        homeFeedProvider.overrideWith(
          (ref) async => const HomeFeed(spotlight: [_movie], topTenMovies: [_movie], trendingShows: []),
        ),
        newReleasesProvider.overrideWith((ref) async => const []),
        topRatedMoviesProvider.overrideWith((ref) async => const []),
        hasTasteHistoryProvider.overrideWithValue(true),
        continueWatchingProvider.overrideWith(_NoWatching.new),
        recommendedMoviesProvider.overrideWith(
          (ref) async => const [
            RecommendedMovie(movie: _movie, reason: '', reasonKind: 'themes', reasonValues: ['dragons']),
          ],
        ),
        recommendedShowsProvider.overrideWith((ref) async => const []),
        libraryProgressProvider.overrideWith(_Progress.new),
      ],
      child: MaterialApp(
        locale: locale,
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        theme: phoenixTheme(),
        home: Scaffold(body: home),
      ),
    ),
  );
  await tester.pumpAndSettle();
  return ProviderScope.containerOf(tester.element(find.byType(Scaffold).first)).read(libraryProgressProvider.notifier)
      as _Progress;
}

void main() {
  // Real letter widths: the default test font is about twice as wide.
  setUpAll(() async {
    final fonts = Directory('${Platform.environment['FLUTTER_ROOT']}/bin/cache/artifacts/material_fonts');
    final loader = FontLoader('Roboto');
    // The files' upper and lower case differ between Flutter versions.
    for (final file in fonts.listSync().whereType<File>()) {
      if (!RegExp(r'roboto-(regular|medium|bold)\.ttf$', caseSensitive: false).hasMatch(file.path)) continue;
      loader.addFont(Future.value(ByteData.sublistView(file.readAsBytesSync())));
    }
    await loader.load();
  });

  setUp(() {
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger.setMockMethodCallHandler(
      const MethodChannel('plugins.flutter.io/path_provider'),
      (_) async => '.',
    );
  });

  final homes = <String, (Widget, Size, double)>{
    'desktop': (const DesktopHomeScreen(), const Size(1440, 3000), 1),
    // The narrowest desktop window and a small phone.
    'small desktop': (const DesktopHomeScreen(), const Size(980, 3000), 1),
    'phone': (const MobileHomeScreen(), const Size(360, 3000), 1),
    'TV': (const TvHomeScreen(), const Size(1920, 1080), 2),
  };
  for (final MapEntry(key: name, value: (home, size, dpr)) in homes.entries) {
    for (final locale in AppLocalizations.supportedLocales) {
      testWidgets('$name Home ($locale) shows how far a big library lookup is, then nothing', (tester) async {
        final progress = await _pumpHome(tester, home, size, dpr, locale);
        final l = lookupAppLocalizations(locale);
        final line = find.byType(LibraryProgressLine, skipOffstage: false);
        expect(line, findsOneWidget, reason: 'one line, on Top picks only');
        expect(tester.getSize(line).height, 0);

        progress.say(const LibraryProgress(known: 430, checked: 434, total: 547));
        await tester.pumpAndSettle();
        final text = find.text(l.homeLearningLibrary(430, 547), skipOffstage: false);
        expect(text, findsOneWidget);
        expect(tester.renderObject<RenderParagraph>(text).didExceedMaxLines, isFalse, reason: 'not cut off');
        final bar = tester.widget<LinearProgressIndicator>(
          find.descendant(of: line, matching: find.byType(LinearProgressIndicator, skipOffstage: false)),
        );
        expect(bar.value, closeTo(434 / 547, 0.001));
        final title = tester.getRect(find.text(l.homeTopPicks, skipOffstage: false));
        expect(tester.getRect(text).overlaps(title), isFalse);

        progress.say(null);
        await tester.pumpAndSettle();
        expect(text, findsNothing);
        expect(tester.getSize(line).height, 0);
        await tester.pump(const Duration(seconds: 2));
        await tester.pumpWidget(const SizedBox());
        await tester.pump(const Duration(seconds: 1));
      });
    }
  }
}
