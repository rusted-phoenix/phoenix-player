// A click that takes something away lets the next one slide under the pointer. A
// double-click must not take that one away too.

import 'package:flutter/gestures.dart';
import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/app/double_click.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/sources/presentation/sources_section.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

import 'support/clicks.dart';
import 'support/title_app.dart';

/// The real library, in memory. All was saved long ago, so that Home shows it again.
class _Library extends LibraryNotifier {
  @override
  LibraryState build() {
    final all = {
      for (final movie in titleMovies)
        movie.imdbId: LibraryEntry.fromStored(
          StoredMediaItem(imdbId: movie.imdbId, isMovie: true, title: movie.title, numSeasons: 0, addedAt: 1),
        ),
    };
    return LibraryState(favorites: all, watched: _seen ? all : const {});
  }
}

var _seen = false;

class _Watching extends ContinueWatchingNotifier {
  @override
  List<WatchProgressItem> build() => [
    for (final movie in titleMovies)
      WatchProgressItem(
        key: movie.imdbId,
        media: LibraryEntry.movie(movie).stored,
        positionSecs: 600,
        durationSecs: 6000,
        updatedAt: 0,
      ),
  ];

  @override
  void removeCard(WatchProgressItem card) => state = [...state]..remove(card);
}

class _NothingStarted extends ContinueWatchingNotifier {
  @override
  List<WatchProgressItem> build() => const [];
}

class _Settings extends SettingsNotifier {
  @override
  AppSettings build() => const AppSettings(
    streamAddons: ['https://one.example.test', 'https://two.example.test', 'https://three.example.test'],
  );

  @override
  void removeStreamAddon(String url) =>
      state = state.copyWith(streamAddons: [...state.streamAddons]..remove(url));
}

/// Milliseconds from click to click.
const _gaps = [120, 300, 450];

void main() {
  setUp(() {
    debugDoubleClickTime = const Duration(milliseconds: 500);
    _seen = false;
  });
  tearDown(() => debugDoubleClickTime = null);

  Future<ProviderContainer> openAt(WidgetTester tester, String path, {bool started = false}) async {
    final router = await pumpTitleApp(
      tester,
      UiMode.desktop,
      watching: started ? _Watching.new : _NothingStarted.new,
      extra: <Override>[libraryProvider.overrideWith(_Library.new)],
    );
    if (path != '/home') {
      router.go(path);
      await settleTitles(tester);
    }
    return ProviderScope.containerOf(tester.element(find.byType(Navigator).first));
  }

  /// The first [icon] below the text [heading].
  Offset below(WidgetTester tester, String heading, IconData icon) {
    final from = tester.getBottomLeft(find.text(heading).first).dy;
    return find
        .byIcon(icon)
        .evaluate()
        .map((e) => tester.getCenter(find.byWidget(e.widget)))
        .where((at) => at.dy > from)
        .reduce((a, b) => a.dy < b.dy || a.dy == b.dy && a.dx < b.dx ? a : b);
  }

  for (final gap in _gaps) {
    testWidgets('one title leaves Favorites, $gap ms', (tester) async {
      final app = await openAt(tester, '/favorites');
      await clicksAt(tester, below(tester, 'Favorites (3)', Icons.favorite_rounded), gap: gap);
      expect(app.read(libraryProvider).favorites, hasLength(2));
      await tester.pump(const Duration(milliseconds: 600));
      await clickAt(tester, below(tester, 'Favorites (2)', Icons.favorite_rounded));
      expect(app.read(libraryProvider).favorites, hasLength(1));
      await finishTitles(tester);
    });

    testWidgets('one title leaves Watched, $gap ms', (tester) async {
      _seen = true;
      final app = await openAt(tester, '/watched');
      await clicksAt(tester, below(tester, 'Watched (3)', Icons.visibility_rounded), gap: gap);
      expect(app.read(libraryProvider).watched, hasLength(2));
      await finishTitles(tester);
    });

    testWidgets('one title of Rediscover is marked as watched, $gap ms', (tester) async {
      final app = await openAt(tester, '/home');
      await clicksAt(tester, below(tester, 'Rediscover', Icons.visibility_outlined), gap: gap);
      expect(app.read(libraryProvider).watched, hasLength(1));
      await finishTitles(tester);
    });

    testWidgets('one title leaves Continue watching, $gap ms', (tester) async {
      final app = await openAt(tester, '/home', started: true);
      final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
      final heading = tester.getBottomLeft(find.text('Continue watching'));
      await mouse.addPointer(location: heading + const Offset(60, 60));
      await tester.pump(const Duration(milliseconds: 200));
      final close = below(tester, 'Continue watching', Icons.close_rounded);
      await mouse.moveTo(close);
      for (var i = 0; i < 2; i++) {
        await mouse.down(close);
        await tester.pump(kHeld);
        await mouse.up();
        await tester.pump();
        await tester.pump(Duration(milliseconds: gap - kHeld.inMilliseconds));
      }
      expect(app.read(continueWatchingProvider), hasLength(2));
      await mouse.removePointer();
      await finishTitles(tester);
    });

    testWidgets('one addon is removed, $gap ms', (tester) async {
      tester.view.physicalSize = const Size(1280, 1200);
      tester.view.devicePixelRatio = 1;
      addTearDown(tester.view.reset);
      final app = ProviderContainer(overrides: [settingsProvider.overrideWith(_Settings.new)]);
      addTearDown(app.dispose);
      await tester.pumpWidget(
        UncontrolledProviderScope(
          container: app,
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: const Scaffold(body: SingleChildScrollView(child: SourcesSettingsSection())),
          ),
        ),
      );
      await tester.pumpAndSettle();
      await clicksAt(tester, tester.getCenter(find.byTooltip('Remove source').first), gap: gap);
      expect(app.read(settingsProvider).streamAddons, ['https://two.example.test', 'https://three.example.test']);
      await tester.pumpAndSettle();
    });
  }
}
