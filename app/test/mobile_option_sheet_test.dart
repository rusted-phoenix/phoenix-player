import 'package:flutter/foundation.dart' show debugDefaultTargetPlatformOverride;
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/mobile/mobile_browse_screen.dart';
import 'package:phoenix/ui/mobile/mobile_widgets.dart' show MobileGlassSheet;
import 'package:phoenix/ui/theme/phoenix_theme.dart';

/// TMDB's year menu: ten years, then every decade back to the 1920s.
final _years = [
  for (var y = 2026; y > 2016; y--) '$y',
  for (var d = 2020; d >= 1920; d -= 10) '${d}s',
];

const _status = 59.0;

class _EmptyBrowse extends BrowseNotifier {
  _EmptyBrowse(super.query, this._seen);

  final void Function(BrowseQuery query) _seen;

  @override
  Future<BrowsePage> build() async {
    _seen(query);
    return const BrowsePage(items: [], nextPage: null);
  }
}

void main() {
  /// The Movies tab on a phone; answers the last list it asked for.
  Future<BrowseQuery? Function()> pump(WidgetTester tester, {Size size = const Size(430, 932), double text = 1}) async {
    tester.view.physicalSize = size;
    tester.view.devicePixelRatio = 1;
    tester.view.padding = const FakeViewPadding(top: _status, bottom: 34);
    tester.view.viewPadding = const FakeViewPadding(top: _status, bottom: 34);
    tester.platformDispatcher.textScaleFactorTestValue = text;
    addTearDown(tester.view.reset);
    addTearDown(tester.platformDispatcher.clearAllTestValues);
    BrowseQuery? last;
    await tester.pumpWidget(
      ProviderScope(
        retry: (_, _) => null,
        overrides: [
          usesTmdbProvider.overrideWithValue(true),
          yearsProvider.overrideWith((ref, kind) async => _years),
          genresProvider.overrideWith((ref, kind) async => const <GenreItem>[]),
          studiosProvider.overrideWith((ref, kind) async => const <StudioItem>[]),
          browseProvider.overrideWith2((q) => _EmptyBrowse(q, (seen) => last = seen)),
        ],
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          theme: phoenixTheme(),
          home: const Scaffold(body: MobileBrowseScreen(kind: BrowseKind.movies)),
        ),
      ),
    );
    await tester.pumpAndSettle();
    return () => last;
  }

  final sheet = find.byType(BottomSheet);

  Future<void> openYears(WidgetTester tester) async {
    await tester.tap(find.text('All years'));
    await tester.pumpAndSettle();
    expect(sheet, findsOneWidget);
  }

  testWidgets('the long year list closes by tapping above it', (tester) async {
    final last = await pump(tester);
    await openYears(tester);
    // The page still shows well below the status bar.
    expect(tester.getTopLeft(find.byType(MobileGlassSheet)).dy, greaterThan(_status + 100));
    await tester.tapAt(const Offset(215, _status + 60));
    await tester.pumpAndSettle();
    expect(sheet, findsNothing);
    expect(last()?.year, isNull, reason: 'closing picks nothing');
  });

  for (final platform in [TargetPlatform.iOS, TargetPlatform.android]) {
    testWidgets('the long year list closes by swiping it down (${platform.name})', (tester) async {
      debugDefaultTargetPlatformOverride = platform;
      try {
        final last = await pump(tester);
        for (final (from, name) in [(find.text('2025'), 'list'), (find.text('Year'), 'title')]) {
          await openYears(tester);
          await tester.timedDrag(from, const Offset(0, 420), const Duration(milliseconds: 300));
          await tester.pumpAndSettle();
          expect(sheet, findsNothing, reason: 'swiped on the $name');
        }
        expect(last()?.year, isNull);
      } finally {
        debugDefaultTargetPlatformOverride = null;
      }
    });
  }

  testWidgets('a small pull on the year list springs back', (tester) async {
    await pump(tester);
    await openYears(tester);
    final top = tester.getTopLeft(find.text('Year')).dy;
    await tester.timedDrag(find.text('2025'), const Offset(0, 60), const Duration(seconds: 1));
    await tester.pumpAndSettle();
    expect(sheet, findsOneWidget);
    expect(tester.getTopLeft(find.text('Year')).dy, moreOrLessEquals(top, epsilon: 1));
    expect(tester.takeException(), isNull);
  });

  testWidgets('the year list scrolls to the oldest decade, title in place', (tester) async {
    final last = await pump(tester);
    await openYears(tester);
    final top = tester.getTopLeft(find.text('Year')).dy;
    await tester.drag(find.text('2020'), const Offset(0, -1500));
    await tester.pumpAndSettle();
    expect(tester.getTopLeft(find.text('Year')).dy, top);
    // Clear of the home indicator.
    expect(tester.getBottomLeft(find.text('1920s')).dy, lessThan(932 - 34));
    await tester.tap(find.text('1920s'));
    await tester.pumpAndSettle();
    expect(sheet, findsNothing);
    expect(last()?.year, '1920s');
  });

  for (final text in [1.0, 2.0]) {
    testWidgets('a short list is only as tall as its rows and closes by swiping (text ×$text)', (tester) async {
      await pump(tester, text: text);
      await tester.tap(find.byIcon(Icons.sort_rounded));
      await tester.pumpAndSettle();
      expect(sheet, findsOneWidget);
      expect(tester.takeException(), isNull);
      final oldest = tester.getRect(find.text('Oldest'));
      expect(oldest.bottom, lessThan(932 - 34));
      expect(oldest.bottom, greaterThan(932 - 34 - 60 * text), reason: 'no empty space under the last row');
      await tester.timedDrag(find.text('Newest'), const Offset(0, 250), const Duration(milliseconds: 200));
      await tester.pumpAndSettle();
      expect(sheet, findsNothing);
    });
  }

  testWidgets('the year list closes on a phone on its side', (tester) async {
    await pump(tester, size: const Size(852, 393));
    await openYears(tester);
    expect(tester.takeException(), isNull);
    await tester.tapAt(const Offset(426, _status + 20));
    await tester.pumpAndSettle();
    expect(sheet, findsNothing);
  });
}
