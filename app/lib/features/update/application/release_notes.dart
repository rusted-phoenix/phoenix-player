/// How a piece of a release note is set.
enum NoteStyle { plain, strong, emphasis }

/// A piece of text in one style.
typedef NoteSpan = ({String text, NoteStyle style});

/// What a [NoteBlock] is.
enum NoteKind { heading, bullet, paragraph }

/// One heading, bullet point or paragraph of the release notes.
class NoteBlock {
  const NoteBlock(this.kind, this.spans);

  final NoteKind kind;
  final List<NoteSpan> spans;

  /// The whole text without styles.
  String get text => spans.map((s) => s.text).join();
}

final _heading = RegExp(r'^#{1,6}\s+(.*)$');
final _bullet = RegExp(r'^\s{0,3}[-*+]\s+(.*)$');

/// Code, a link, bold, italic: the Markdown the changelog uses.
final _inline = RegExp(
  r'`([^`]+)`|\[([^\]]+)\]\([^)\s]+\)|\*\*([^*\s][^*]*)\*\*|(?<![*\w])\*([^*\s][^*]*)\*(?![*\w])',
);

/// Reads the part of Markdown the changelog uses (the same as the download page's
/// `site/app.js`). The notes aren't signed, so a link is only its text.
List<NoteBlock> parseReleaseNotes(String markdown) {
  final blocks = <NoteBlock>[];
  NoteKind? kind;
  var text = '';

  void end() {
    if (kind case final kind?) blocks.add(NoteBlock(kind, _spans(text)));
    kind = null;
  }

  void begin(NoteKind next, String line) {
    end();
    kind = next;
    text = line;
  }

  for (final raw in markdown.split(RegExp(r'\r\n?|\n'))) {
    final line = raw.trimRight();
    if (line.isEmpty) {
      end();
    } else if (_heading.firstMatch(line) case final match?) {
      begin(NoteKind.heading, match[1]!);
      end();
    } else if (_bullet.firstMatch(line) case final match?) {
      begin(NoteKind.bullet, match[1]!);
    } else if (kind == NoteKind.paragraph || (kind == NoteKind.bullet && line.startsWith(RegExp(r'\s')))) {
      text = '$text ${line.trim()}';
    } else {
      begin(NoteKind.paragraph, line.trim());
    }
  }
  end();
  return blocks;
}

List<NoteSpan> _spans(String text) {
  final spans = <NoteSpan>[];
  void add(String piece, NoteStyle style) {
    if (piece.isEmpty) return;
    if (spans.isNotEmpty && spans.last.style == style) {
      piece = spans.removeLast().text + piece;
    }
    spans.add((text: piece, style: style));
  }

  var at = 0;
  for (final match in _inline.allMatches(text)) {
    add(text.substring(at, match.start), NoteStyle.plain);
    if (match[3] case final strong?) {
      add(strong, NoteStyle.strong);
    } else if (match[4] case final emphasis?) {
      add(emphasis, NoteStyle.emphasis);
    } else {
      add(match[1] ?? match[2]!, NoteStyle.plain);
    }
    at = match.end;
  }
  add(text.substring(at), NoteStyle.plain);
  return spans;
}
