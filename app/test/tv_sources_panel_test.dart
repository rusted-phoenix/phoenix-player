import 'dart:async';
import 'dart:math';

import 'package:flutter/rendering.dart' show RenderClipRect;
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/app/app.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/player/application/device_decoders.dart';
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

TvSourcesData _data(List<SourceItem> sources, {SourceItem? selected}) => TvSourcesData(
  title: 'Sintel',
  sources: sources,
  progressByHash: const {},
  cachedHashes: const {},
  loading: false,
  selected: selected,
);

class _MemorySettings extends SettingsNotifier {
  @override
  AppSettings build() => const AppSettings();
}

/// The sources panel of a title with a source in every quality, on a 1080p TV.
Future<void> _openPanel(
  WidgetTester tester, {
  Locale locale = const Locale('en'),
  int count = 20,
  int selected = 0,
  bool Function(SourceItem)? decodes,
  ValueNotifier<TvSourcesData>? live,
}) async {
  debugTvUiOverride = true;
  tester.view.physicalSize = const Size(1920, 1080);
  tester.view.devicePixelRatio = 2;
  addTearDown(tester.view.reset);
  addTearDown(() => debugTvUiOverride = null);
  final sources = List.generate(count, _source);
  final data = live ?? ValueNotifier(_data(sources, selected: sources.elementAtOrNull(selected)));
  addTearDown(data.dispose);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        settingsProvider.overrideWith(_MemorySettings.new),
        if (decodes != null) sourceDecodesProvider.overrideWithValue(decodes),
      ],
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

String? _focusedRow() => FocusManager.instance.primaryFocus?.context?.findAncestorWidgetOfExactType<TvPanelRow>()?.title;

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

  testWidgets('the focus starts on what Play would use, also far down the list', (tester) async {
    await _openPanel(tester, count: 60, selected: 45);
    expect(_focusedRow(), 'Sintel source 45');
    final row = tester.getRect(find.ancestor(of: find.text('Sintel source 45'), matching: find.byType(TvPanelRow)));
    expect(row.top, greaterThan(tester.getRect(find.byType(TvChip).first).bottom));
    expect(row.bottom, lessThan(tester.getRect(find.byType(TvKeyHints)).top));
  });

  testWidgets('the remote gets past sources the TV cannot play', (tester) async {
    bool decodes(SourceItem s) => s.seeds == 500 || s.seeds <= 500 - 18;
    await _openPanel(tester, decodes: decodes);
    expect(_focusedRow(), 'Sintel source 0');
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
    await tester.pumpAndSettle();
    expect(_focusedRow(), 'Sintel source 18');
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowUp);
    await tester.pumpAndSettle();
    expect(_focusedRow(), 'Sintel source 0');
  });

  testWidgets('sources that come in while the panel is open take the focus too', (tester) async {
    final live = ValueNotifier(_data(const []));
    await _openPanel(tester, live: live, decodes: (s) => s.seeds <= 500 - 25);
    live.value = _data(List.generate(20, _source));
    await tester.pumpAndSettle();
    expect(_focusedRow(), isNull);
    live.value = _data(List.generate(40, _source));
    await tester.pumpAndSettle();
    expect(_focusedRow(), 'Sintel source 25');
    // Another one on top of the list doesn't move it away.
    live.value = _data(List.generate(41, _source));
    await tester.pumpAndSettle();
    expect(_focusedRow(), 'Sintel source 25');
  });

  testWidgets('Up and Down reach exactly the sources that play, whichever they are', (tester) async {
    for (var seed = 0; seed < 12; seed++) {
      final random = Random(seed);
      final plays = {for (var i = 0; i < 60; i++) if (random.nextInt(8) == 0) i};
      if (plays.isEmpty) plays.add(30);
      final order = plays.toList()..sort();
      await _openPanel(tester, count: 60, selected: 99, decodes: (s) => plays.contains(500 - s.seeds));
      var at = 0;
      for (var i = 0; i < 30; i++) {
        expect(_focusedRow(), 'Sintel source ${order[at]}', reason: 'seed $seed, key $i of $order');
        final row = tester.getRect(find.ancestor(of: find.text(_focusedRow()!), matching: find.byType(TvPanelRow)));
        expect(row.top, greaterThan(tester.getRect(find.byType(TvChip).last).bottom));
        expect(row.bottom, lessThan(tester.getRect(find.byType(TvKeyHints)).top));
        final down = random.nextInt(3) > 0;
        // Up from the first one leaves the list, to the qualities.
        if (!down && at == 0) continue;
        await tester.sendKeyEvent(down ? LogicalKeyboardKey.arrowDown : LogicalKeyboardKey.arrowUp);
        await tester.pumpAndSettle();
        at = (at + (down ? 1 : -1)).clamp(0, order.length - 1);
      }
      await tester.pumpWidget(const SizedBox());
    }
  });

  testWidgets('without an addon it says how to add one on a TV', (tester) async {
    await _openPanel(tester, count: 0);
    expect(find.textContaining('Add a Stremio addon in Settings.'), findsOneWidget);
    expect(find.textContaining('drag'), findsNothing);
  });
}
