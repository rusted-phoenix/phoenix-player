import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../l10n/l10n.dart';
import '../../../ui/theme/phoenix_theme.dart';
import '../../diagnostics/presentation/phoenix_error_text.dart';
import '../application/search_page.dart';
import '../application/search_session.dart';
import 'search_actions.dart';
import 'search_row_view.dart';

/// Search page after a failed answer: why, a way to try again, and the titles
/// this device knows for [text].
class SearchKnownTitles extends ConsumerStatefulWidget {
  const SearchKnownTitles({super.key, required this.text, required this.results, this.large = false});

  final String text;
  final SearchPageResults results;

  /// Phone: rows for a thumb.
  final bool large;

  @override
  ConsumerState<SearchKnownTitles> createState() => _SearchKnownTitlesState();
}

class _SearchKnownTitlesState extends ConsumerState<SearchKnownTitles> {
  String? _opening;

  Future<void> _open(SearchRow row) async {
    // Another row takes the place of one that is still looked up.
    if (_opening == row.id) return;
    setState(() => _opening = row.id);
    void done() {
      if (mounted && _opening == row.id) setState(() => _opening = null);
    }

    await openSearchRow(context, ref, row, leave: done);
    done();
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          children: [
            Expanded(child: PhoenixErrorText.error(widget.results.error!, source: 'browse')),
            const SizedBox(width: 12),
            TextButton.icon(
              onPressed: () => retrySearchPage(ref, widget.text),
              style: phoenixTextButtonStyle(),
              icon: const Icon(Icons.refresh_rounded, size: 16),
              label: Text(l.retry),
            ),
          ],
        ),
        if (widget.results.known.isNotEmpty) ...[
          Padding(
            padding: const EdgeInsets.only(top: 6, bottom: 8),
            child: Text(
              l.searchSomeMissing,
              style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
            ),
          ),
          for (final row in widget.results.known)
            MouseRegion(
              cursor: SystemMouseCursors.click,
              child: SearchRowView(
                row: row,
                large: widget.large,
                busy: row.id == _opening,
                onOpen: (_) => unawaited(_open(row)),
              ),
            ),
        ],
      ],
    );
  }
}
