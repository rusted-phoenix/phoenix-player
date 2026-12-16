import 'dart:async';
import 'dart:math' as math;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/player/application/dialogue_boost.dart';
import 'package:phoenix/features/player/presentation/player_screen.dart';
import 'package:phoenix/l10n/l10n.dart';

void main() {
  test('a saved level follows silent layout changes even when output stays stereo', () async {
    final writes = <String>[];
    var layout = '7.1';
    final boost = DialogueFilter(() async => layout, writes.add);
    await boost.refresh(DialogueBoost.medium);
    layout = ''; // Decoder still opening.
    await boost.refresh(DialogueBoost.medium);
    layout = 'stereo';
    await boost.refresh(DialogueBoost.medium);
    await boost.refresh(DialogueBoost.medium);
    await boost.refresh(DialogueBoost.high);
    layout = '5.1(side)';
    await boost.refresh(DialogueBoost.high);
    await boost.refresh(DialogueBoost.off);
    expect(writes, [
      DialogueBoost.medium.filter('7.1'),
      DialogueBoost.medium.filter('stereo'),
      DialogueBoost.high.filter('stereo'),
      DialogueBoost.high.filter('5.1(side)'),
      '',
    ]);
  });

  test('a late decoder read cannot re-enable boost after Off', () async {
    final lateLayout = Completer<String>();
    final writes = <String>[];
    final boost = DialogueFilter(() => lateLayout.future, writes.add);
    final pending = boost.refresh(DialogueBoost.high);
    await boost.refresh(DialogueBoost.off);
    lateLayout.complete('7.1');
    await pending;
    expect(writes, isEmpty);
  });

  test('levels round trip independently of passthrough and other settings', () {
    final container = ProviderContainer();
    addTearDown(container.dispose);
    final notifier = container.read(settingsProvider.notifier);
    expect(container.read(settingsProvider).dialogueBoost, DialogueBoost.off);
    for (final level in DialogueBoost.values) {
      notifier.setDialogueBoost(level);
      notifier.setAudioPassthrough(true);
      final restored = AppSettings.fromStored(container.read(settingsProvider).toStored());
      expect(restored.dialogueBoost, level);
      expect(restored.audioPassthrough, isTrue);
      notifier.setAudioPassthrough(false);
      expect(container.read(settingsProvider).dialogueBoost, level);
    }
    expect(DialogueBoost.fromStored(255), DialogueBoost.off);
    expect(DialogueBoost.fromStored(-1), DialogueBoost.off);
  });

  test('Off, missing decoder layout and step limits', () {
    expect(DialogueBoost.off.filter('5.1'), isEmpty);
    expect(DialogueBoost.high.filter(null), isEmpty);
    expect(DialogueBoost.medium.filter(''), isEmpty);
    expect(DialogueBoost.high.step(1), DialogueBoost.high);
    expect(DialogueBoost.off.step(-1), DialogueBoost.off);
  });

  test('mono, stereo and unknown layouts use presence EQ with headroom and no forced downmix', () {
    for (final level in DialogueBoost.values.skip(1)) {
      final graph = level.filter('stereo');
      expect(graph, startsWith('format=format=floatp,lavfi=['));
      expect(graph, contains('f=2500'));
      expect(graph, contains('f=180'));
      expect(graph, isNot(contains('channels=stereo')));
      expect(level.filter('mono'), graph);
      expect(level.filter('unknown6'), graph);
      final gains = RegExp(r'g=(-?[0-9.]+)').allMatches(graph).map((m) => double.parse(m[1]!)).toList();
      expect(gains.first + gains.last, 0);
      expect(gains.last, greaterThan(0));
    }
  });

  for (final layout in ['5.1', '5.1(side)', '7.1']) {
    test('$layout emphasizes the center progressively and allows for every surround pair', () {
      var lastAdvantage = 0.0;
      for (final level in DialogueBoost.values.skip(1)) {
        final graph = level.filter(layout);
        expect(graph, startsWith('format=format=floatp,lavfi=['));
        expect(graph, endsWith('format=channels=stereo'));
        final gains = {
          for (final m in RegExp(r'g=(-?\d+):c=([A-Z+]+)').allMatches(graph))
            m[2]!: math.pow(10, double.parse(m[1]!) / 20).toDouble(),
        };
        final center = gains['FC']! * math.sqrt1_2;
        final front = gains['FL+FR']!;
        final rear = gains['BL+BR+SL+SR']! * math.sqrt1_2;
        expect(center / front, greaterThan(lastAdvantage));
        lastAdvantage = center / front;
        expect(rear, lessThan(front));
        expect(center + front + rear * (layout == '7.1' ? 2 : 1), lessThanOrEqualTo(1));
      }
    });
  }

  testWidgets('narrow audio panel offers all levels in all languages and disables them for passthrough', (tester) async {
    final picks = <DialogueBoost>[];
    for (final locale in AppLocalizations.supportedLocales) {
      for (final passthrough in [false, true]) {
        await tester.pumpWidget(MaterialApp(
          locale: locale,
          supportedLocales: AppLocalizations.supportedLocales,
          localizationsDelegates: phoenixLocalizationsDelegates,
          home: Scaffold(
            body: SizedBox(
              width: 224,
              child: PanelDialogueBoost(level: DialogueBoost.medium, onChange: passthrough ? null : picks.add),
            ),
          ),
        ));
        await tester.pumpAndSettle();
        final l = tester.element(find.byType(PanelDialogueBoost)).l10n;
        expect(find.text(l.dialogueBoostPassthrough), passthrough ? findsOneWidget : findsNothing);
        picks.clear();
        for (final level in DialogueBoost.values) {
          await tester.tap(find.text(dialogueBoostLabel(l, level)));
        }
        expect(picks, passthrough ? isEmpty : orderedEquals(DialogueBoost.values));
        expect(tester.takeException(), isNull);
      }
    }
  });
}
