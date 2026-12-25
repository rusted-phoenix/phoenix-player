import 'package:material_ui/material_ui.dart';

import '../../../ui/theme/phoenix_glass.dart';
import '../../../ui/theme/phoenix_theme.dart';
import '../application/release_notes.dart';

/// A release's notes as text: headings, bullet points, paragraphs.
class ReleaseNotesView extends StatelessWidget {
  const ReleaseNotesView(this.markdown, {super.key});

  final String markdown;

  static const _text = TextStyle(
    color: PhoenixColors.textSecondary,
    fontSize: PhoenixType.body,
    height: 1.5,
  );

  static TextStyle? _style(NoteStyle style) => switch (style) {
        NoteStyle.plain => null,
        NoteStyle.strong => const TextStyle(color: PhoenixColors.textPrimary, fontWeight: FontWeight.w600),
        NoteStyle.emphasis => const TextStyle(fontStyle: FontStyle.italic),
      };

  @override
  Widget build(BuildContext context) {
    final blocks = parseReleaseNotes(markdown);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        for (final (i, block) in blocks.indexed)
          Padding(
            padding: EdgeInsets.only(top: i == 0 ? 0 : (block.kind == NoteKind.heading ? 20 : 8)),
            child: switch (block.kind) {
              NoteKind.heading => Semantics(header: true, child: PhoenixEyebrow(block.text)),
              NoteKind.paragraph => _body(block),
              NoteKind.bullet => Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    const ExcludeSemantics(child: SizedBox(width: 16, child: Text('•', style: _text))),
                    Expanded(child: _body(block)),
                  ],
                ),
            },
          ),
      ],
    );
  }

  Widget _body(NoteBlock block) => Text.rich(
        TextSpan(
          style: _text,
          children: [for (final span in block.spans) TextSpan(text: span.text, style: _style(span.style))],
        ),
      );
}
