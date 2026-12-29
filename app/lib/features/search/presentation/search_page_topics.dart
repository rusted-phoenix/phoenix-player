import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../l10n/l10n.dart';
import '../../../ui/theme/phoenix_theme.dart';
import '../application/search_page.dart';
import 'search_actions.dart';
import 'search_row_view.dart';

/// The themes, genres and studios the search page found for [text], above its
/// titles; nothing without one.
class SearchPageTopics extends ConsumerWidget {
  const SearchPageTopics({super.key, required this.text, this.large = false});

  final String text;

  /// Phone: rows for a thumb.
  final bool large;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final section = ref.watch(searchPageTopicsProvider(text));
    if (section == null) return const SizedBox.shrink();
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.only(bottom: 6),
          child: Text(
            section.heading(context.l10n),
            style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
          ),
        ),
        for (final row in section.rows)
          MouseRegion(
            cursor: SystemMouseCursors.click,
            child: SearchRowView(
              row: row,
              large: large,
              onOpen: (page) => unawaited(openSearchRow(context, ref, row, page: page)),
            ),
          ),
      ],
    );
  }
}
