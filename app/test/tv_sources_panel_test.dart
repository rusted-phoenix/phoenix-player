import 'dart:async';

import 'package:flutter/rendering.dart' show RenderClipRect;
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/app/app.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/theme/phoenix_focus.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';
import 'package:phoenix/ui/tv/tv_sources_panel.dart';
import 'package:phoenix/ui/tv/tv_widgets.dart';

const _qualities = ['480p', '720p', 'HD', '1080p', '2160p'];
const _heights = [480, 720, 720, 1080, 2160];

SourceItem _source(int i) => SourceItem(
  magnet: 'magnet:?xt=urn:btih:${'$i'.padLeft(40, '0')}',
  title: 'Sintel source $i',
  quality: _qualities[i % _qualities.length],
  height: _heights[i % _heights.length],
  seeds: 500 - i,
  peers: 10,
);

class _MemorySettings extends SettingsNotifier {
  @override
  AppSettings build() => const AppSettings();
}

/// The sources panel of a title with a source in every quality, on a 1080p TV.
Future<void> _openPanel(WidgetTester tester, {Locale locale = const Locale('en')}) async {
  debugTvUiOverride = true;
  tester.view.physicalSize = const Size(1920, 1080);
  tester.view.devicePixelRatio = 2;
  addTearDown(tester.view.reset);
  addTearDown(() => debugTvUiOverride = null);
  final sources = List.generate(20, _source);
  final data = ValueNotifier(
    TvSourcesData(
      title: 'Sintel',
      sources: sources,
      progressByHash: const {},
      cachedHashes: const {},
      loading: false,
      selected: sources.first,
    ),
  );
  addTearDown(data.dispose);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [settingsProvider.overrideWith(_MemorySettings.new)],
      child: MaterialApp(
        locale: locale,
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        theme: phoenixTheme(),
        actions: tvAppActions,
        home: Builder(
          builder: (context) => TextButton(
            onPressed: () => unawaited(showTvSourcesPanel(context, data: data, onPlay: (_) {})),
            child: const Text('open'),
          ),
        ),
      ),
    ),
  );
  await tester.tap(find.text('open'));
  await tester.pumpAndSettle();
}

String? _focusedChip() => FocusManager.instance.primaryFocus?.context?.findAncestorWidgetOfExactType<TvChip>()?.label;

void main() {
  for (final locale in AppLocalizations.supportedLocales) {
    testWidgets('the qualities stand side by side, each as wide as its name ($locale)', (tester) async {
      await _openPanel(tester, locale: locale);
      final chips = find.byType(TvChip);
      expect(chips, findsNWidgets(_qualities.length + 1));
      expect(tester.getTopLeft(chips.at(1)).dy, tester.getTopLeft(chips.first).dy);
      for (var i = 0; i < _qualities.length + 1; i++) {
        final label = find.descendant(of: chips.at(i), matching: find.byType(Text));
        expect(tester.getSize(chips.at(i)).width, tester.getSize(label).width + 28);
      }
    });
  }

  testWidgets('the list ends above the key hints', (tester) async {
    await _openPanel(tester);
    // The innermost clip around the list cuts it off above the hints.
    final clip = find.ancestor(of: find.byType(ListView), matching: find.byType(ClipRect)).first;
    final box = tester.renderObject<RenderClipRect>(clip);
    final visible = box.clipper!.getClip(box.size).shift(tester.getTopLeft(clip));
    expect(visible.bottom, lessThan(tester.getRect(find.byType(TvKeyHints)).top));
    expect(visible.top, greaterThan(tester.getRect(find.byType(TvChip).first).bottom));
    // The focused row grows: the clip leaves it room on both sides.
    final row = tester.getRect(find.byType(TvPanelRow).first);
    expect(visible.left, lessThan(row.left - row.width * 0.015));
    expect(visible.right, greaterThan(row.right + row.width * 0.015));
  });

  testWidgets('Up from the first source reaches the qualities; Right moves along, OK filters', (tester) async {
    await _openPanel(tester);
    Future<void> press(LogicalKeyboardKey key) async {
      await tester.sendKeyEvent(key);
      await tester.pumpAndSettle();
    }

    await press(LogicalKeyboardKey.arrowUp);
    expect(_focusedChip(), isNotNull);
    // The test font is wide enough for a second line of chips.
    await press(LogicalKeyboardKey.arrowUp);
    for (var i = 0; i < _qualities.length; i++) {
      await press(LogicalKeyboardKey.arrowLeft);
    }
    expect(_focusedChip(), 'All');
    await press(LogicalKeyboardKey.arrowRight);
    expect(_focusedChip(), '480p');
    await press(LogicalKeyboardKey.select);
    expect(find.text('Sintel source 0'), findsOneWidget);
    expect(find.text('Sintel source 1'), findsNothing);
  });
}
