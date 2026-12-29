import 'package:material_ui/material_ui.dart';

import '../../../l10n/l10n.dart';
import '../../../src/rust/api/search.dart' as api;
import '../../../src/rust/api/types.dart';
import '../../../ui/theme/phoenix_beside_or_below.dart';
import '../../../ui/theme/phoenix_image.dart';
import '../../../ui/theme/phoenix_theme.dart';
import '../../browse/application/browse_providers.dart';
import '../application/search_session.dart';
import '../application/search_topics.dart';

/// Icon of a theme, genre or studio.
IconData searchTopicIcon(SearchTopicKind kind) => switch (kind) {
  SearchTopicKind.theme => Icons.local_offer_outlined,
  SearchTopicKind.genre => Icons.theater_comedy_outlined,
  SearchTopicKind.studio => Icons.apartment_rounded,
};

/// The name of a row.
String searchRowTitle(AppLocalizations l, SearchRow row) => switch (row) {
  SearchResumeRow(:final progress) => progress.media.title,
  SearchOwnRow(:final own) => own.media.title,
  SearchTitleRow(:final title) => title.title,
  SearchTopicRow(:final topic) => topic.label(l),
  SearchPageRow(:final text) => l.searchFor(text),
};

/// Poster and year of a title row (both null for other rows).
({String? poster, int? year}) searchRowArt(SearchRow row) => switch (row) {
  SearchResumeRow(:final progress) => (poster: progress.media.poster, year: progress.media.year),
  SearchOwnRow(:final own) => (poster: own.media.poster, year: own.media.year),
  SearchTitleRow(:final title) => (poster: title.poster, year: title.year),
  _ => (poster: null, year: null),
};

/// The IMDb id of a title row, as far as it is known yet.
String? searchRowImdbId(SearchRow row) => switch (row) {
  SearchResumeRow(:final progress) => progress.media.imdbId,
  SearchOwnRow(:final own) => own.media.imdbId,
  SearchTitleRow(:final title) => title.imdbId,
  _ => null,
};

/// Whether a title row is a movie.
bool searchRowIsMovie(SearchRow row) => switch (row) {
  SearchResumeRow(:final progress) => progress.media.isMovie,
  SearchOwnRow(:final own) => own.media.isMovie,
  SearchTitleRow(:final title) => title.isMovie,
  _ => false,
};

/// What a title row is (Movie, Series) or, for the user's own titles, why it
/// is theirs (time left, Favorite, Watched).
String? searchRowNote(AppLocalizations l, SearchRow row) => switch (row) {
  SearchResumeRow(:final progress) => _progressNote(l, progress),
  SearchOwnRow(:final own) => switch (own.reason) {
    api.SearchOwnReason.inProgress => own.progress == null ? l.recHistoryOriginProgress : _progressNote(l, own.progress!),
    api.SearchOwnReason.favorite => l.recHistoryOriginFavorite,
    api.SearchOwnReason.watched => l.recHistoryOriginWatched,
  },
  SearchTitleRow(:final title) => title.isMovie ? l.searchTypeMovie : l.searchTypeSeries,
  _ => null,
};

/// "S02E04 · 31 min left".
String _progressNote(AppLocalizations l, WatchProgressItem p) {
  String two(int n) => n.toString().padLeft(2, '0');
  final left = ((p.durationSecs - p.positionSecs) / 60).ceil();
  return [
    if (p.season != null && p.episode != null) 'S${two(p.season!)}E${two(p.episode!)}',
    if (p.durationSecs > 0 && left > 0) l.searchMinutesLeft('$left') else l.recHistoryOriginProgress,
  ].join(' · ');
}

/// One row of the search: a poster or icon, the name, and at the end what it
/// is, or a button per page for a theme, genre or studio.
class SearchRowView extends StatelessWidget {
  const SearchRowView({
    super.key,
    required this.row,
    required this.onOpen,
    this.selected = false,
    this.page,
    this.busy = false,
    this.large = false,
  });

  final SearchRow row;

  /// Opens the row; for a theme, genre or studio the page that was chosen, or
  /// `null` when the row itself was.
  final ValueChanged<BrowseKind?> onOpen;

  /// Picked with the arrow keys or the mouse (desktop).
  final bool selected;

  /// The page of a theme, genre or studio Enter opens (desktop).
  final BrowseKind? page;

  /// Being opened, or asking the metadata source.
  final bool busy;

  /// Phone: rows for a thumb.
  final bool large;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final row = this.row;
    final art = searchRowArt(row);
    final note = searchRowNote(l, row);
    final isTitle = row is! SearchTopicRow && row is! SearchPageRow;
    final nameStyle = TextStyle(
      color: PhoenixColors.textPrimary,
      fontSize: large ? PhoenixType.bodyLarge : PhoenixType.body,
      fontWeight: FontWeight.w500,
    );
    final noteStyle = TextStyle(
      color: PhoenixColors.textSecondary,
      fontSize: large ? PhoenixType.small : PhoenixType.caption,
    );
    // A phone has little room beside the page buttons: a long name takes a
    // second line there, and where that isn't enough the buttons go below it.
    final wraps = large && row is SearchTopicRow;
    final lines = wraps ? null : (large ? (row is SearchPageRow ? 3 : 2) : 1);
    final name = Text.rich(
      TextSpan(
        text: searchRowTitle(l, row),
        style: nameStyle,
        children: [if (art.year != null) TextSpan(text: '  ${art.year}', style: noteStyle)],
      ),
      maxLines: lines,
      overflow: lines == null ? null : TextOverflow.ellipsis,
    );
    final pages = [
      if (row is SearchTopicRow)
        for (final kind in row.topic.pages)
          _PageButton(
            label: kind == BrowseKind.movies ? l.navMovies : l.navSeries,
            active: selected && page == kind,
            large: large,
            onTap: () => onOpen(kind),
          ),
    ];

    const spinner = SizedBox(
      width: 14,
      height: 14,
      child: CircularProgressIndicator(strokeWidth: 2, color: PhoenixColors.textSecondary),
    );

    return Semantics(
      button: true,
      selected: selected,
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: () => onOpen(null),
        child: Container(
          constraints: BoxConstraints(minHeight: isTitle ? (large ? 64 : 48) : (large ? 54 : 40)),
          padding: EdgeInsets.symmetric(horizontal: large ? 12 : 10, vertical: 4),
          decoration: BoxDecoration(
            color: selected ? const Color(0x1FFFFFFF) : null,
            borderRadius: BorderRadius.circular(PhoenixRadius.md),
          ),
          child: Row(
            children: [
              SizedBox(
                width: large ? 38 : 28,
                child: Center(
                  child: isTitle
                      ? _Poster(url: art.poster, width: large ? 38 : 27)
                      : Icon(
                          row is SearchTopicRow ? searchTopicIcon(row.topic.kind) : Icons.search_rounded,
                          size: large ? 21 : 18,
                          color: PhoenixColors.textSecondary,
                        ),
                ),
              ),
              const SizedBox(width: 12),
              Expanded(
                child: large && note != null
                    // Two lines: a phone has no room beside the name.
                    ? Column(
                        mainAxisSize: MainAxisSize.min,
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          name,
                          const SizedBox(height: 3),
                          Text(note, style: noteStyle),
                        ],
                      )
                    : wraps
                    ? PhoenixBesideOrBelow(
                        name: name,
                        actions: Stack(
                          alignment: Alignment.centerRight,
                          children: [
                            // They keep their place while the row opens, so that the name doesn't move.
                            Visibility.maintain(
                              visible: !busy,
                              child: Wrap(spacing: 8, runSpacing: 6, children: pages),
                            ),
                            if (busy) spinner,
                          ],
                        ),
                      )
                    : name,
              ),
              if (busy && !wraps)
                const Padding(padding: EdgeInsets.only(left: 12), child: spinner)
              else if (!wraps) ...[
                for (final button in pages) Padding(padding: const EdgeInsets.only(left: 4), child: button),
                if (note != null && !large)
                  Padding(
                    padding: const EdgeInsets.only(left: 12),
                    child: Text(note, style: noteStyle),
                  ),
              ],
            ],
          ),
        ),
      ),
    );
  }
}

class _Poster extends StatelessWidget {
  const _Poster({required this.url, required this.width});

  final String? url;
  final double width;

  @override
  Widget build(BuildContext context) {
    final url = this.url;
    const empty = ColoredBox(
      color: PhoenixColors.surfaceControl,
      child: Center(child: Icon(Icons.movie_outlined, size: 14, color: PhoenixColors.textMuted)),
    );
    return ClipRRect(
      borderRadius: BorderRadius.circular(PhoenixRadius.xs),
      child: SizedBox(
        width: width,
        height: width * 1.5,
        child: url == null || url.isEmpty
            ? empty
            : PhoenixNetworkImage(
                imageUrl: url,
                memCacheWidth: (width * MediaQuery.devicePixelRatioOf(context)).ceil(),
                errorWidget: (_, _, _) => empty,
              ),
      ),
    );
  }
}

/// "Movies" or "Series" at the end of a theme.
class _PageButton extends StatefulWidget {
  const _PageButton({required this.label, required this.active, required this.large, required this.onTap});

  final String label;
  final bool active;
  final bool large;
  final VoidCallback onTap;

  @override
  State<_PageButton> createState() => _PageButtonState();
}

class _PageButtonState extends State<_PageButton> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final lit = widget.active || _hovered;
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: widget.onTap,
        child: Container(
          padding: widget.large
              ? const EdgeInsets.symmetric(horizontal: 14, vertical: 10)
              : const EdgeInsets.symmetric(horizontal: 10, vertical: 5),
          decoration: BoxDecoration(
            color: lit
                ? const Color(0x24FFFFFF)
                : widget.large
                ? PhoenixColors.surfaceControl
                : null,
            borderRadius: BorderRadius.circular(PhoenixRadius.sm),
          ),
          child: Text(
            widget.label,
            style: TextStyle(
              color: lit || widget.large ? PhoenixColors.textPrimary : PhoenixColors.textSecondary,
              fontSize: widget.large ? PhoenixType.small : PhoenixType.caption,
              fontWeight: FontWeight.w500,
            ),
          ),
        ),
      ),
    );
  }
}
