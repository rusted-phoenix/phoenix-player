import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/update/application/release_notes.dart';

List<(NoteKind, String)> _blocks(String markdown) => [
  for (final block in parseReleaseNotes(markdown)) (block.kind, block.text),
];

void main() {
  test('headings, bullets and paragraphs, with wrapped lines joined', () {
    expect(
      _blocks('First public release.\n\n### Added\n\n- One\n  goes on.\n- Two.\n\n### Fixed\n- Three.\n'),
      [
        (NoteKind.paragraph, 'First public release.'),
        (NoteKind.heading, 'Added'),
        (NoteKind.bullet, 'One goes on.'),
        (NoteKind.bullet, 'Two.'),
        (NoteKind.heading, 'Fixed'),
        (NoteKind.bullet, 'Three.'),
      ],
    );
    expect(_blocks('Line one\nline two\r\n\r\nNext'), [
      (NoteKind.paragraph, 'Line one line two'),
      (NoteKind.paragraph, 'Next'),
    ]);
    expect(_blocks(' \n\n'), isEmpty);
  });

  test('bold and italic are kept as styles, links and code as their text', () {
    final spans = parseReleaseNotes(
      '- In **Settings → Updates**, *really*, see [the page](https://example.test/a) or `--flag`.',
    ).single.spans;
    expect(spans, [
      (text: 'In ', style: NoteStyle.plain),
      (text: 'Settings → Updates', style: NoteStyle.strong),
      (text: ', ', style: NoteStyle.plain),
      (text: 'really', style: NoteStyle.emphasis),
      (text: ', see the page or --flag.', style: NoteStyle.plain),
    ]);
  });

  test('signs that are no Markdown stay as they are', () {
    for (final text in ['2 * 3 * 4', 'a ** b', '#1 on the list', '5 - 3', '`open', '[x] done']) {
      expect(_blocks(text), [(NoteKind.paragraph, text)]);
    }
  });

  test("every version in the app's own changelog reads without leftover signs", () {
    final sections = File('../CHANGELOG.md').readAsStringSync().split(RegExp(r'^## \[', multiLine: true)).skip(1);
    expect(sections.length, greaterThan(5));
    for (final section in sections) {
      final notes = section.substring(section.indexOf('\n') + 1);
      final blocks = parseReleaseNotes(notes);
      expect(
        blocks.where((b) => b.kind == NoteKind.bullet).length,
        RegExp('^- ', multiLine: true).allMatches(notes).length,
      );
      for (final block in blocks) {
        expect(block.text, isNot(anyOf(contains('**'), contains('](')  , startsWith('#'), startsWith('- '))));
      }
    }
  });
}
