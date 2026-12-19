import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../../l10n/l10n.dart';
import '../../../src/rust/api/types.dart' show MetadataSourceChoice;
import '../../../ui/theme/phoenix_controls.dart';
import '../../../ui/theme/phoenix_theme.dart';
import '../../diagnostics/application/error_report.dart';
import '../application/library_providers.dart';
import '../application/metadata_source.dart';

/// Home when the metadata source gave no titles: says which source is not
/// answering, with Retry, a switch to TMDB from Legacy mode (when this build
/// has a token) and the way to Settings. Shared by desktop, phone and TV.
class MetadataSourceDownView extends ConsumerWidget {
  const MetadataSourceDownView({super.key, required this.error});

  /// The failed load; logged as a fixed code, never shown as text.
  final Object error;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    logError('home', error);
    final l = context.l10n;
    final legacy = ref.watch(settingsProvider.select((s) => s.metadataSource)) == MetadataSourceChoice.cinemeta;
    final canUseTmdb = legacy && ref.watch(tmdbBuiltInProvider);
    return Center(
      child: ConstrainedBox(
        // Wide enough for the three buttons in one row; the text stays narrower.
        constraints: const BoxConstraints(maxWidth: 640),
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 24),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              const Icon(Icons.cloud_off_rounded, size: 36, color: PhoenixColors.textMuted),
              const SizedBox(height: 12),
              Text(
                l.metadataSourceDownTitle,
                textAlign: TextAlign.center,
                style: const TextStyle(
                  color: PhoenixColors.textPrimary,
                  fontSize: PhoenixType.title,
                  fontWeight: FontWeight.w700,
                ),
              ),
              const SizedBox(height: 8),
              ConstrainedBox(
                constraints: const BoxConstraints(maxWidth: 420),
                child: Text(
                  legacy ? l.metadataSourceDownCinemeta : l.metadataSourceDownTmdb,
                  textAlign: TextAlign.center,
                  style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body),
                ),
              ),
              const SizedBox(height: 20),
              Wrap(
                alignment: WrapAlignment.center,
                spacing: 12,
                runSpacing: 12,
                children: [
                  PhoenixGoldButton(
                    label: l.retry,
                    icon: Icons.refresh_rounded,
                    onPressed: () => ref.invalidate(homeFeedProvider),
                  ),
                  if (canUseTmdb)
                    PhoenixGlassButton(
                      label: l.metadataSourceDownUseTmdb,
                      icon: Icons.swap_horiz_rounded,
                      onTap: () => ref.read(settingsProvider.notifier).setMetadataSource(MetadataSourceChoice.tmdb),
                    ),
                  PhoenixGlassButton(
                    label: l.metadataSourceDownSettings,
                    icon: Icons.tune_rounded,
                    onTap: () => unawaited(context.push('/settings?section=sources')),
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }
}
