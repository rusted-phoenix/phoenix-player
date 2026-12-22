import 'dart:async';
import 'dart:io';

import 'package:flutter/rendering.dart' show RenderParagraph;
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/mobile/mobile_home_screen.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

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

class _NoWatching extends ContinueWatchingNotifier {
  @override
  List<WatchProgressItem> build() => const [];
}

void main() {
  // Real letter widths: the default test font is about twice as wide.
  setUpAll(() async {
    final fonts = Directory('${Platform.environment['FLUTTER_ROOT']}/bin/cache/artifacts/material_fonts');
    final loader = FontLoader('Roboto');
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

  for (final width in [320.0, 360.0]) {
    for (final locale in AppLocalizations.supportedLocales) {
      for (final searching in [false, true]) {
        testWidgets('the buttons on the phone hero fit ($width px, $locale, searching $searching)', (tester) async {
          tester.view.physicalSize = Size(width, 1500);
          tester.view.devicePixelRatio = 1;
          addTearDown(tester.view.reset);
          final sources = Completer<SourceResultsItem>();
          await tester.pumpWidget(
            ProviderScope(
              overrides: [
                homeFeedProvider.overrideWith(
                  (ref) async => const HomeFeed(spotlight: [_movie], topTenMovies: [_movie], trendingShows: []),
                ),
                newReleasesProvider.overrideWith((ref) async => const []),
                topRatedMoviesProvider.overrideWith((ref) async => const []),
                hasTasteHistoryProvider.overrideWithValue(false),
                continueWatchingProvider.overrideWith(_NoWatching.new),
                movieSourcesProvider.overrideWith(
                  (ref, id) => searching ? sources.future : Future.value(emptySourceResults),
                ),
              ],
              child: MaterialApp(
                locale: locale,
                localizationsDelegates: phoenixLocalizationsDelegates,
                supportedLocales: AppLocalizations.supportedLocales,
                theme: phoenixTheme(),
                home: const Scaffold(body: MobileHomeScreen()),
              ),
            ),
          );
          await tester.pumpAndSettle();
          expect(tester.takeException(), isNull);
          final l = lookupAppLocalizations(locale);
          for (final label in [searching ? l.findingStreams : l.watchNow, l.details]) {
            final text = tester.renderObject<RenderParagraph>(find.text(label).first);
            expect(text.size.width, greaterThanOrEqualTo(text.getMaxIntrinsicWidth(double.infinity)), reason: label);
          }
          await tester.pump(const Duration(seconds: 2));
          await tester.pumpWidget(const SizedBox());
          await tester.pump(const Duration(seconds: 1));
        });
      }
    }
  }
}
