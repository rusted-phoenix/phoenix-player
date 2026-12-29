// The names of themes, genres and studios in the phone's search, with the buttons Movies and
// Series beside or below them: readable in full in every language, width and text size.

import 'dart:io';

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/search/application/search_session.dart';
import 'package:phoenix/features/search/application/search_topics.dart';
import 'package:phoenix/features/search/presentation/search_row_view.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/ui/mobile/mobile_widgets.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

import 'support/title_app.dart' show loadRealFont;

const _widths = [320.0, 340.0, 360.0, 375.0, 390.0, 393.0, 412.0, 430.0, 480.0];
const _scales = [1.0, 1.15, 1.25, 1.3, 1.4, 1.45, 1.5, 1.55, 1.6, 1.75, 2.0];

/// Space beside the rows of the search page.
const _margin = kMobilePagePadding - 12;

List<String> _keys(String file, String before, String after) => [
  for (final m in RegExp('$before([^\'"]+)$after').allMatches(File(file).readAsStringSync())) m[1]!,
];

/// All the search knows, with one button and with two.
final _topics = [
  for (final key in _keys('lib/l10n/l10n.dart', "'", r"' => l\.pickTheme"))
    SearchTopic(kind: SearchTopicKind.theme, key: key, movies: true, shows: true),
  for (final key in _keys('lib/l10n/l10n.dart', "'", r"' => l\.genre"))
    SearchTopic(kind: SearchTopicKind.genre, key: key, title: key, movies: true, shows: true),
  for (final name in _keys('../crates/phoenix-catalog/src/tmdb/studios.rs', 'name: "', '"'))
    SearchTopic(kind: SearchTopicKind.studio, key: name, title: name, movies: true, shows: true),
];

SearchTopic _oneButton(SearchTopic t, {required bool movies}) =>
    SearchTopic(kind: t.kind, key: t.key, title: t.title, movies: movies, shows: !movies);

/// The names hardest to fit: the longest ones and those with the longest words.
List<SearchTopic> _hardest(AppLocalizations l, int count) {
  int longestWord(SearchTopic t) => t.label(l).split(RegExp(r'[\s-]')).map((w) => w.length).reduce((a, b) => a > b ? a : b);
  final byLength = [..._topics]..sort((a, b) => b.label(l).length - a.label(l).length);
  final byWord = [..._topics]..sort((a, b) => longestWord(b) - longestWord(a));
  return {...byLength.take(count), ...byWord.take(count)}.toList();
}

void main() {
  setUpAll(loadRealFont);

  Future<void> pump(
    WidgetTester tester,
    List<Widget> rows, {
    String lang = 'en',
    double width = 393,
    double text = 1,
    bool bold = false,
  }) async {
    tester.view.devicePixelRatio = 1;
    tester.view.physicalSize = Size(width, 800);
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        theme: phoenixTheme(),
        locale: Locale(lang),
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        home: MediaQuery(
          data: MediaQueryData(size: Size(width, 800), textScaler: TextScaler.linear(text), boldText: bold),
          child: Scaffold(
            body: SingleChildScrollView(
              padding: const EdgeInsets.symmetric(horizontal: _margin),
              child: Column(children: rows),
            ),
          ),
        ),
      ),
    );
    await tester.pump();
  }

  Widget row(SearchTopic topic, {bool busy = false, ValueChanged<BrowseKind?>? onOpen}) =>
      SearchRowView(row: SearchTopicRow(topic), large: true, busy: busy, onOpen: onOpen ?? (_) {});

  /// The name of a row, then its buttons.
  List<(RenderParagraph, Rect)> texts(Element row) {
    final found = <(RenderParagraph, Rect)>[];
    void visit(RenderObject o) {
      // An icon is a text of one letter.
      if (o is RenderParagraph && o.text.toPlainText().length > 1) {
        found.add((o, o.localToGlobal(Offset.zero) & o.size));
      }
      o.visitChildren(visit);
    }

    visit(row.renderObject!);
    return found;
  }

  for (final locale in AppLocalizations.supportedLocales) {
    testWidgets('names and buttons are whole in ${locale.languageCode}', (tester) async {
      final l = lookupAppLocalizations(locale);
      expect(_topics.length, greaterThan(250));
      final hardest = _hardest(l, 10);
      final rows = [
        for (final (i, topic) in hardest.indexed) ...[row(topic), row(_oneButton(topic, movies: i.isEven))],
        // What the search suggests before anything is typed.
        for (final key in ['heist', 'time-travel', 'superhero'])
          row(SearchTopic(kind: SearchTopicKind.theme, key: key, movies: true, shows: true)),
      ];
      final wrong = <String>[];
      for (final width in _widths) {
        for (final text in _scales) {
          await pump(tester, rows, lang: locale.languageCode, width: width, text: text, bold: width == 375);
          expect(tester.takeException(), isNull, reason: 'width $width, text $text');
          for (final e in find.byType(SearchRowView).evaluate()) {
            final [(name, at), ...buttons] = texts(e);
            final box = tester.getRect(find.byWidget(e.widget));
            final where = '"${name.text.toPlainText()}" at $width px, text $text';
            if (name.didExceedMaxLines) wrong.add('$where is cut off');
            // Icon, gaps and the row's own margin leave this much.
            if (name.getMinIntrinsicWidth(double.infinity) case final word when word > at.width && word <= box.width - 74) {
              wrong.add('$where breaks inside a word');
            }
            expect(buttons, isNotEmpty);
            for (final (label, place) in buttons) {
              if (label.didExceedMaxLines || box.expandToInclude(place) != box || place.overlaps(at)) {
                wrong.add('$where: button ${label.text.toPlainText()} at $place, row $box, name $at');
              }
            }
          }
        }
      }
      expect(wrong, isEmpty);
    });
  }

  const heist = SearchTopic(kind: SearchTopicKind.theme, key: 'heist', movies: true, shows: true);

  testWidgets('a name with room keeps the buttons beside it, on one line or two', (tester) async {
    for (final (key, width, lines) in [('horror', 360.0, 1), ('horror', 320.0, 1), ('psychological-thriller', 360.0, 2)]) {
      final topic = _topics.firstWhere((t) => t.key == key);
      await pump(tester, [row(topic)], width: width);
      final [(name, at), (_, movies), (_, series)] = texts(find.byType(SearchRowView).evaluate().single);
      expect(name.size.height, closeTo(name.getMaxIntrinsicHeight(double.infinity) * lines, 1), reason: key);
      expect(movies.center.dy, closeTo(at.center.dy, .6), reason: key);
      expect(series.center.dy, movies.center.dy);
      expect(tester.getSize(find.byType(SearchRowView)).height, 54);
      // At the end of the row, 8 apart.
      expect(width - _margin - 12 - series.right, 14);
      expect(series.left - movies.right, 14 + 8 + 14);
    }
  });

  testWidgets('the buttons work beside the name and below it', (tester) async {
    for (final text in [1.0, 1.5, 2.0]) {
      final opened = <BrowseKind?>[];
      await pump(tester, [row(heist, onOpen: opened.add)], lang: 'de', width: 360, text: text);
      await tester.tap(find.text('Filme'));
      await tester.tap(find.text('Serien'));
      await tester.tap(find.text('Diebe und Raubzüge'));
      expect(opened, [BrowseKind.movies, BrowseKind.shows, null], reason: 'text $text');
    }
  });

  testWidgets('a row that is being opened stays as it is but for the wheel', (tester) async {
    for (final text in [1.0, 1.5]) {
      await pump(tester, [row(heist)], lang: 'de', width: 360, text: text);
      final before = tester.getRect(find.text('Diebe und Raubzüge'));
      final height = tester.getSize(find.byType(SearchRowView)).height;
      final opened = <BrowseKind?>[];
      await pump(tester, [row(heist, busy: true, onOpen: opened.add)], lang: 'de', width: 360, text: text);
      expect(tester.getRect(find.text('Diebe und Raubzüge')), before);
      expect(tester.getSize(find.byType(SearchRowView)).height, height);
      expect(find.byType(CircularProgressIndicator), findsOneWidget);
    }
  });
}
