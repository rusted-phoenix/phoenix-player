import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../l10n/l10n.dart';
import '../../../ui/theme/phoenix_theme.dart';
import '../../browse/application/library_providers.dart' show libraryProgressProvider;

/// "Learning your library: 430 of 547" over a thin bar, next to Top picks on
/// Home. Only there while a big library is looked up for the first time; it
/// tells why the picks still change.
class LibraryProgressLine extends ConsumerWidget {
  const LibraryProgressLine({
    super.key,
    this.fontSize = PhoenixType.caption,
    this.padding = EdgeInsets.zero,
  });

  final double fontSize;

  /// Space around the line, only while it shows.
  final EdgeInsets padding;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final progress = ref.watch(libraryProgressProvider);
    return AnimatedSize(
      duration: const Duration(milliseconds: 220),
      curve: Curves.easeOut,
      alignment: Alignment.topLeft,
      child: progress == null || progress.total == 0
          ? const SizedBox.shrink()
          : Padding(
              padding: padding,
              child: IntrinsicWidth(
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Text(
                      context.l10n.homeLearningLibrary(progress.known, progress.total),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(
                        color: PhoenixColors.textSecondary,
                        fontSize: fontSize,
                        height: 1.2,
                        fontFeatures: const [FontFeature.tabularFigures()],
                      ),
                    ),
                    const SizedBox(height: 4),
                    ExcludeSemantics(
                      child: LinearProgressIndicator(
                        value: (progress.checked / progress.total).clamp(0.0, 1.0),
                        minHeight: 2,
                        borderRadius: BorderRadius.circular(PhoenixRadius.pill),
                        color: PhoenixColors.textSecondary,
                        backgroundColor: PhoenixColors.borderMedium,
                      ),
                    ),
                  ],
                ),
              ),
            ),
    );
  }
}
