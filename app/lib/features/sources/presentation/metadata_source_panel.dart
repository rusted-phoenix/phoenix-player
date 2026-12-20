import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../l10n/l10n.dart';
import '../../../src/rust/api/catalog.dart' as catalog;
import '../../../src/rust/api/types.dart';
import '../../../ui/theme/phoenix_glass.dart';
import '../../../ui/theme/phoenix_menu.dart';
import '../../../ui/theme/phoenix_theme.dart';
import '../../browse/application/library_providers.dart';
import '../../browse/application/metadata_source.dart';
import '../../diagnostics/application/error_report.dart';
import '../../diagnostics/presentation/phoenix_error_text.dart';

/// The label of a metadata source choice.
String metadataSourceLabel(AppLocalizations l, MetadataSourceChoice c) => switch (c) {
      MetadataSourceChoice.tmdb => l.metadataSourceTmdb,
      MetadataSourceChoice.tmdbOwnToken => l.metadataSourceTmdbOwn,
      MetadataSourceChoice.cinemeta => l.metadataSourceCinemeta,
    };

/// Settings → Sources & addons: where titles, posters and ratings come from
/// (TMDB with the built-in token, TMDB with the user's own token, or
/// Cinemeta), and the user's own token.
class MetadataSourcePanel extends ConsumerStatefulWidget {
  const MetadataSourcePanel({super.key});

  @override
  ConsumerState<MetadataSourcePanel> createState() => _MetadataSourcePanelState();
}

class _MetadataSourcePanelState extends ConsumerState<MetadataSourcePanel> {
  final _tokenCtrl = TextEditingController();
  bool _busy = false;
  String? _notice;
  bool _noticeIsError = false;

  @override
  void dispose() {
    _tokenCtrl.dispose();
    super.dispose();
  }

  void _setNotice(String? msg, {bool error = false}) {
    if (!mounted) return;
    setState(() {
      _notice = msg;
      _noticeIsError = error;
    });
  }

  Future<void> _saveToken() async {
    final l = context.l10n;
    final raw = _tokenCtrl.text.trim();
    if (raw.isEmpty) {
      _setNotice(l.tmdbOwnTokenEmpty, error: true);
      return;
    }
    setState(() {
      _busy = true;
      _notice = null;
    });
    try {
      final result = await ref.read(ownTmdbTokenProvider.notifier).save(raw);
      switch (result) {
        case catalog.TmdbTokenCheck.accepted:
          _tokenCtrl.clear();
          _setNotice(l.tmdbOwnTokenAccepted);
        case catalog.TmdbTokenCheck.unchecked:
          _tokenCtrl.clear();
          _setNotice(l.tmdbOwnTokenUnchecked);
        case catalog.TmdbTokenCheck.rejected:
          _setNotice(l.tmdbOwnTokenRejected, error: true);
      }
    } catch (e) {
      _setNotice(reportError('catalog.tmdb', e, notify: false), error: true);
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _removeToken() async {
    try {
      await ref.read(ownTmdbTokenProvider.notifier).clear();
      _setNotice(null);
    } catch (e) {
      _setNotice(reportError('catalog.tmdb', e, notify: false), error: true);
    }
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final choice = ref.watch(settingsProvider.select((s) => s.metadataSource));
    final builtIn = ref.watch(tmdbBuiltInProvider);
    final hasOwnToken = ref.watch(ownTmdbTokenProvider);
    final rejected = ref.watch(metadataSourceProvider)?.tmdbRejected ?? false;

    // Why the chosen source isn't the one in use, if it isn't.
    final String? status = switch (choice) {
      MetadataSourceChoice.tmdb when !builtIn => l.metadataSourceTmdbMissing,
      MetadataSourceChoice.tmdbOwnToken when !hasOwnToken => l.tmdbOwnTokenMissing,
      MetadataSourceChoice.tmdb || MetadataSourceChoice.tmdbOwnToken when rejected =>
        l.metadataSourceRejected,
      _ => null,
    };

    final picker = PhoenixMenuButton<MetadataSourceChoice>(
      selected: choice,
      width: 240,
      onSelected: (v) {
        _setNotice(null);
        ref.read(settingsProvider.notifier).setMetadataSource(v);
      },
      items: [
        for (final c in MetadataSourceChoice.values)
          PhoenixMenuItem(value: c, label: metadataSourceLabel(l, c)),
      ],
      child: Container(
        height: PhoenixMetrics.controlHeight,
        padding: const EdgeInsets.only(left: 12, right: 8),
        decoration: BoxDecoration(
          color: PhoenixColors.glassFill,
          borderRadius: BorderRadius.circular(PhoenixMetrics.controlRadius),
          border: Border.all(color: PhoenixColors.glassRimStrong),
        ),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(
              metadataSourceLabel(l, choice),
              style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.small),
            ),
            const SizedBox(width: 6),
            const Icon(Icons.keyboard_arrow_down_rounded, size: 16, color: PhoenixColors.textMuted),
          ],
        ),
      ),
    );

    return Container(
      decoration: phoenixPanelDecoration(),
      padding: const EdgeInsets.all(18),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            l.metadataSourceTitle,
            style: TextStyle(
              color: PhoenixColors.textPrimary,
              fontSize: PhoenixType.body,
              fontWeight: FontWeight.w500,
            ),
          ),
          const SizedBox(height: 2),
          Text(
            l.metadataSourceHint,
            style: TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
          ),
          const SizedBox(height: 10),
          Align(alignment: AlignmentDirectional.centerStart, child: picker),
          if (status != null) ...[
            const SizedBox(height: 8),
            Text(
              status,
              key: const ValueKey('metadata-source-status'),
              style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
            ),
          ],
          if (choice == MetadataSourceChoice.tmdbOwnToken) ...[
            const SizedBox(height: 14),
            Text(
              l.tmdbOwnTokenHint,
              style: TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
            ),
            if (hasOwnToken) ...[
              const SizedBox(height: 6),
              Text(
                l.tmdbOwnTokenSaved,
                style: const TextStyle(color: PhoenixColors.healthyGreen, fontSize: PhoenixType.small),
              ),
            ],
            const SizedBox(height: 10),
            Row(
              children: [
                Expanded(
                  child: PhoenixTextField(
                    controller: _tokenCtrl,
                    hintText: l.tmdbOwnTokenPlaceholder,
                    obscureText: true,
                    onSubmitted: (_) => unawaited(_saveToken()),
                  ),
                ),
                const SizedBox(width: 8),
                OutlinedButton(
                  onPressed: _busy ? null : _saveToken,
                  style: phoenixOutlinedButtonStyle(),
                  child: _busy
                      ? const SizedBox(
                          width: 14,
                          height: 14,
                          child: CircularProgressIndicator(
                            strokeWidth: 2,
                            color: PhoenixColors.textPrimary,
                          ),
                        )
                      : Text(l.save),
                ),
                if (hasOwnToken) ...[
                  const SizedBox(width: 6),
                  TextButton(
                    onPressed: _busy ? null : () => unawaited(_removeToken()),
                    style: phoenixTextButtonStyle(),
                    child: Text(l.tmdbOwnTokenRemove),
                  ),
                ],
              ],
            ),
          ],
          if (_notice != null) ...[
            const SizedBox(height: 8),
            if (_noticeIsError)
              PhoenixErrorText(_notice!)
            else
              Text(
                _notice!,
                style: const TextStyle(color: PhoenixColors.healthyGreen, fontSize: PhoenixType.small),
              ),
          ],
        ],
      ),
    );
  }
}
