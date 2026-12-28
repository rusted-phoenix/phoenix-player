// Pages with little on them, and the top of Movies and Series, on real phone screens, upright and
// on their side, with large text: nothing leaves its place, and every text can be reached.

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/browse/application/metadata_source.dart';
import 'package:phoenix/features/browse/presentation/metadata_source_down.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/window_chrome.dart' show debugDesktopHostOverride;
import 'package:phoenix/ui/mobile/mobile_shell.dart' show kMobileDockHeight, mobileDockBottom;
import 'package:phoenix/ui/mobile/mobile_widgets.dart';

import 'support/title_app.dart';

/// A small iPhone, a common Android phone, a current iPhone and that one on its side.
const _screens = [Size(320, 568), Size(360, 740), Size(393, 852), Size(852, 393)];
const _scales = [1.0, 1.35, 2.0, 3.1];

/// Movies has nothing to show, Series can't be loaded.
class _Browse extends BrowseNotifier {
  _Browse(super.query);

  @override
  Future<BrowsePage> build() async => query.kind == BrowseKind.shows
      ? throw Exception('dns error')
      : const BrowsePage(items: [], nextPage: null);
}

class _Library extends LibraryNotifier {
  @override
  LibraryState build() => const LibraryState();
}

void main() {
  setUpAll(loadRealFont);

  for (final locale in AppLocalizations.supportedLocales) {
    for (final tmdb in [true, false]) {
      testWidgets('$locale: ${tmdb ? 'TMDB' : 'Legacy'} on short phones', (tester) async {
        debugDefaultTargetPlatformOverride = TargetPlatform.iOS;
        debugDesktopHostOverride = false;
        tester.platformDispatcher.localesTestValue = [locale];
        addTearDown(() {
          debugDesktopHostOverride = null;
          tester.platformDispatcher.clearAllTestValues();
        });
        final problems = <String>[];
        var place = '';
        final router = await pumpTitleApp(
          tester,
          UiMode.mobile,
          feedError: Exception('dns error'),
          extra: [
            uiModeProvider.overrideWithValue(UiMode.mobile),
            usesTmdbProvider.overrideWithValue(tmdb),
            libraryProvider.overrideWith(_Library.new),
            browseProvider.overrideWith2(_Browse.new),
          ],
        );
        tester.view.physicalSize = const Size(393, 852);
        final app = ProviderScope.containerOf(tester.element(find.byType(Navigator).first));

        final message = find.byWidgetPredicate((w) => w is MobileStateMessage || w is MetadataSourceDownView);
        void note(String what) => problems.add('$place: $what');
        void noteErrors() {
          if (tester.takeException() case final error?) note('$error'.split('\n').first);
        }

        /// Looks at the page on every screen. Its last line can be brought above the tab bar.
        Future<void> check(String page) async {
          for (final screen in _screens) {
            for (final scale in _scales) {
              place = '$page at ${screen.width.round()}x${screen.height.round()}, text x$scale';
              tester.view.physicalSize = screen;
              tester.platformDispatcher.textScaleFactorTestValue = scale;
              await settleTitles(tester);
              noteErrors();
              final list = find.ancestor(of: message, matching: find.byType(Scrollable));
              if (list.evaluate().isNotEmpty) {
                tester.state<ScrollableState>(list.first).position.jumpTo(
                  tester.state<ScrollableState>(list.first).position.maxScrollExtent,
                );
                await tester.pump();
              }
              final end = tester.getRect(find.descendant(of: message, matching: find.byType(Text)).last).bottom;
              final bar = screen.height - mobileDockBottom(tester.element(message)) - kMobileDockHeight;
              if (end > bar) note('ends ${(end - bar).round()} px under the top of the tab bar');
              if (scale == 1 && screen.height > screen.width) {
                final settings = tester.getRect(find.byType(MobileSettingsButton));
                for (final title in find.byType(MobilePageTitle).evaluate()) {
                  final line = tester.getRect(find.byWidget(title.widget));
                  if ((line.center.dy - settings.center.dy).abs() > .1) note('title and Settings are not on one line');
                }
              }
            }
          }
          tester.view.physicalSize = const Size(393, 852);
          tester.platformDispatcher.textScaleFactorTestValue = 1;
          await settleTitles(tester);
          noteErrors();
        }

        for (final page in ['/home', '/favorites', '/watched']) {
          router.go(page);
          await settleTitles(tester);
          await check(page);
        }
        for (final (page, kind) in [('/movies', BrowseKind.movies), ('/shows', BrowseKind.shows)]) {
          router.go(page);
          await settleTitles(tester);
          for (final sort in tmdb ? SortBy.values : [SortBy.popular, SortBy.newest, SortBy.featured]) {
            app.read(browseFilterProvider(kind).notifier).setSort(sort);
            await settleTitles(tester);
            await check('$page ${sort.name}');
          }
        }
        await finishTitles(tester);
        debugDefaultTargetPlatformOverride = null;
        expect(problems.toSet().join('\n'), isEmpty);
      });
    }
  }
}
