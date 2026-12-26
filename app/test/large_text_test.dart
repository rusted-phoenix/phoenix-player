import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/search/application/search_session.dart';
import 'package:phoenix/features/search/application/search_topics.dart';
import 'package:phoenix/features/search/presentation/search_row_view.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/ui/mobile/mobile_shell.dart';
import 'package:phoenix/ui/mobile/mobile_widgets.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

import 'support/title_app.dart';

void main() {
  Future<void> pumpPhone(WidgetTester tester, double text, double width) async {
    tester.platformDispatcher.textScaleFactorTestValue = text;
    addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
    await pumpTitleApp(tester, UiMode.mobile, rows: titleMovies);
    tester.view.physicalSize = Size(width, 700);
    await tester.pump();
    await tester.pump(const Duration(seconds: 1));
    while (tester.takeException() != null) {} // The page's own; only the bar counts here.
  }

  /// The box of the tab [name] and that of its name in it.
  (Rect, Rect) tab(WidgetTester tester, String name) {
    final text = find.descendant(of: find.byType(MobileLiquidGlassShell), matching: find.text(name)).last;
    return (
      tester.getRect(find.ancestor(of: text, matching: find.byType(AnimatedContainer)).first),
      tester.getRect(find.ancestor(of: text, matching: find.byType(FittedBox)).first),
    );
  }

  for (final (text, width) in [(1.0, 360.0), (1.3, 360.0), (2.0, 360.0), (3.0, 360.0), (2.0, 900.0), (3.0, 900.0)]) {
    testWidgets('the tab names stay inside the bar at a text size of $text and a width of $width', (tester) async {
      await pumpPhone(tester, text, width);
      for (final name in ['Home', 'Series', 'Library']) {
        final (box, label) = tab(tester, name);
        expect(label.bottom, lessThanOrEqualTo(box.bottom), reason: '$name $label in $box');
        expect(label.height, greaterThan(6), reason: name);
      }
      await tester.pumpWidget(const SizedBox());
      await tester.pump(const Duration(seconds: 1));
    });
  }

  Future<void> pump(WidgetTester tester, Widget child, {double text = 1}) => tester.pumpWidget(
    MaterialApp(
      theme: phoenixTheme(),
      localizationsDelegates: phoenixLocalizationsDelegates,
      supportedLocales: AppLocalizations.supportedLocales,
      home: MediaQuery(
        data: MediaQueryData(textScaler: TextScaler.linear(text)),
        child: Scaffold(body: Center(child: child)),
      ),
    ),
  );

  for (final (text, width) in [(1.0, 320.0), (1.3, 200.0), (2.0, 320.0), (2.0, 160.0)]) {
    testWidgets('the main button keeps its name inside at a text size of $text and a width of $width', (tester) async {
      for (final expand in [false, true]) {
        await pump(
          tester,
          text: text,
          ConstrainedBox(
            constraints: BoxConstraints(maxWidth: width),
            child: PhoenixGoldButton(icon: Icons.play_arrow_rounded, label: 'No streams', expand: expand, onPressed: () {}),
          ),
        );
        expect(tester.takeException(), isNull);
        final button = tester.getRect(find.byType(PhoenixGoldButton));
        final label = tester.getRect(find.text('No streams'));
        expect(button.expandToInclude(label), button);
      }
    });
  }

  for (final text in [1.0, 1.3, 2.0]) {
    testWidgets('filter chips are not cut off at a text size of $text', (tester) async {
      await pump(
        tester,
        text: text,
        MobileChipStrip(children: [MobileChip(label: 'All years', active: false, onTap: () {}, trailingIcon: Icons.expand_more)]),
      );
      final strip = tester.getRect(find.byType(MobileChipStrip));
      final room = strip.height - 16; // The chip's own padding.
      final paragraph = tester.renderObject<RenderParagraph>(find.text('All years'));
      expect(paragraph.getMaxIntrinsicHeight(double.infinity), lessThanOrEqualTo(room));
      if (text == 1.0) expect(strip.height, 36);
    });
  }

  testWidgets('a page title is never cut', (tester) async {
    for (final (text, width) in [(1.0, 360.0), (2.0, 200.0)]) {
      await pump(
        tester,
        text: text,
        SizedBox(width: width, child: const Row(children: [Expanded(child: MobilePageTitle('Movies'))])),
      );
      expect(tester.renderObject<RenderParagraph>(find.text('Movies')).didExceedMaxLines, isFalse, reason: 'text $text');
      final title = tester.getRect(find.text('Movies'));
      expect(title.left, tester.getRect(find.byType(MobilePageTitle)).left);
      expect(title.width, lessThanOrEqualTo(width));
    }
  });

  testWidgets('the name of a theme takes a second line on a phone rather than being cut', (tester) async {
    const topic = SearchTopic(kind: SearchTopicKind.studio, key: 'x', title: 'Time travel', movies: true, shows: true);
    for (final (text, width) in [(1.0, 420.0), (1.3, 500.0), (2.0, 360.0)]) {
      await pump(
        tester,
        text: text,
        SizedBox(width: width, child: SearchRowView(row: const SearchTopicRow(topic), large: true, onOpen: (_) {})),
      );
      expect(tester.takeException(), isNull);
      final name = tester.renderObject<RenderParagraph>(find.text('Time travel'));
      expect(name.didExceedMaxLines, isFalse, reason: 'text $text, width $width');
    }
  });
}
