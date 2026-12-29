import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../app/close_own_route.dart';
import '../../../app/stray_clicks.dart';
import '../../../src/rust/api/sources.dart' as sources_api;
import '../../../ui/theme/phoenix_controls.dart';
import '../../../ui/theme/phoenix_glass.dart';
import '../../../ui/theme/phoenix_menu.dart';
import '../../../ui/theme/phoenix_text_measure.dart';
import '../../../ui/theme/phoenix_theme.dart';
import '../../browse/application/library_providers.dart';
import '../../../l10n/l10n.dart';
import '../../diagnostics/application/error_report.dart';
import '../../diagnostics/presentation/phoenix_error_text.dart';
import '../application/addons.dart';
import 'metadata_source_panel.dart';

/// Settings → Sources & Addons: user-configured Stremio stream/subtitle
/// addons, JSON config import/export and the metadata source. Applies live with zero restart.
class SourcesSettingsSection extends ConsumerStatefulWidget {
  const SourcesSettingsSection({super.key});

  @override
  ConsumerState<SourcesSettingsSection> createState() => _SourcesSettingsSectionState();
}

class _SourcesSettingsSectionState extends ConsumerState<SourcesSettingsSection> {
  final _urlCtrl = TextEditingController();
  AddonKind _kind = AddonKind.stremio;
  bool _busy = false;
  bool _importing = false;
  String? _notice;
  bool _noticeIsError = false;

  @override
  void dispose() {
    _urlCtrl.dispose();
    super.dispose();
  }

  void _setNotice(String msg, {bool error = false}) {
    if (!mounted) return;
    setState(() {
      _notice = msg;
      _noticeIsError = error;
    });
  }

  Future<void> _addSource() async {
    if (_busy) return;
    setState(() {
      _busy = true;
      _notice = null;
    });
    final result = await addAddon(
      ref.read(settingsProvider.notifier),
      context.l10n,
      kind: _kind,
      address: _urlCtrl.text,
    );
    if (!mounted) return;
    setState(() => _busy = false);
    if (result.added) _urlCtrl.clear();
    _setNotice(result.message, error: !result.added);
  }

  Future<void> _exportJson() async {
    final l = context.l10n;
    try {
      final json = sources_api.exportSourcesJson();
      await Clipboard.setData(ClipboardData(text: json));
      _setNotice(l.copiedSourcesJson);
    } catch (e) {
      _setNotice(reportError('sources.export', e, describe: addonErrorText, notify: false), error: true);
    }
  }

  Future<void> _openImportDialog() async {
    if (_importing || !(ModalRoute.isCurrentOf(context) ?? true)) return;
    _importing = true;
    final String? summary;
    try {
      summary = await showDialog<String>(
        context: context,
        builder: (_) => const _ImportSourcesDialog(),
      );
    } finally {
      _importing = false;
    }
    if (summary != null && mounted) _setNotice(summary);
  }

  @override
  Widget build(BuildContext context) {
    final settings = ref.watch(settingsProvider);
    final notifier = ref.read(settingsProvider.notifier);

    final installed = <_InstalledSource>[
      for (final u in settings.streamAddons)
        _InstalledSource(
          badge: context.l10n.badgeStremioStream,
          url: u,
          onRemove: () => notifier.removeStreamAddon(u),
        ),
      for (final u in settings.subtitleAddons)
        _InstalledSource(
          badge: context.l10n.sourceKindSubtitles,
          url: u,
          onRemove: () => notifier.removeSubtitleAddon(u),
        ),
    ];

    final streamCount = settings.streamAddons.length;
    final statusText = streamCount > 0
        ? context.l10n.streamAddonsActive(streamCount)
        : context.l10n.noStreamAddons;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Container(
          decoration: phoenixPanelDecoration(),
          padding: const EdgeInsets.all(18),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Row(
                children: [
                  Container(
                    width: 34,
                    height: 34,
                    decoration: BoxDecoration(
                      color: PhoenixColors.accentTint,
                      borderRadius: BorderRadius.circular(PhoenixRadius.md),
                      border: Border.all(color: PhoenixColors.borderAccent),
                    ),
                    child: const Icon(Icons.extension_rounded, size: 18, color: PhoenixColors.accent),
                  ),
                  const SizedBox(width: 12),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        Text(
                          context.l10n.streamAddons,
                          style: TextStyle(
                            color: PhoenixColors.textPrimary,
                            fontSize: PhoenixType.bodyLarge,
                            fontWeight: FontWeight.w600,
                          ),
                        ),
                        const SizedBox(height: 2),
                        PhoenixStatusLine(
                          text: statusText,
                          color: streamCount > 0 ? PhoenixColors.healthyGreen : PhoenixColors.textMuted,
                        ),
                      ],
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 14),
              Text(
                context.l10n.noBuiltInSourcesNotice,
                style: TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small, height: 1.45),
              ),
              const SizedBox(height: 14),
              LayoutBuilder(
                builder: (context, constraints) {
                  const kindStyle = TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.small);
                  final kindPicker = PhoenixMenuButton<AddonKind>(
                    selected: _kind,
                    onSelected: (v) => setState(() => _kind = v),
                    items: [for (final k in AddonKind.values) PhoenixMenuItem(value: k, label: k.label(context.l10n))],
                    child: Container(
                      constraints: const BoxConstraints(minHeight: PhoenixMetrics.controlHeight),
                      padding: const EdgeInsets.fromLTRB(12, 4, 8, 4),
                      decoration: BoxDecoration(
                        color: PhoenixColors.glassFill,
                        borderRadius: BorderRadius.circular(PhoenixMetrics.controlRadius),
                        border: Border.all(color: PhoenixColors.glassRimStrong),
                      ),
                      child: Row(
                        mainAxisSize: MainAxisSize.min,
                        children: [
                          Flexible(child: Text(_kind.label(context.l10n), style: kindStyle)),
                          const SizedBox(width: 6),
                          const Icon(Icons.keyboard_arrow_down_rounded, size: 16, color: PhoenixColors.textMuted),
                        ],
                      ),
                    ),
                  );
                  final urlField = PhoenixTextField(
                    controller: _urlCtrl,
                    hintText: _kind.hint(context.l10n),
                    wholeHint: true,
                    onSubmitted: (_) => unawaited(_addSource()),
                  );
                  final addBtn = FilledButton(
                    onPressed: _busy ? null : _addSource,
                    style: phoenixAccentButtonStyle(),
                    child: _busy
                        ? const SizedBox(
                            width: 14,
                            height: 14,
                            child: CircularProgressIndicator(strokeWidth: 2, color: Colors.white),
                          )
                        : Text(context.l10n.add),
                  );

                  // The longest kind, so that choosing another one moves nothing.
                  final picker = AddonKind.values
                      .map((k) => phoenixTextWidth(context, k.label(context.l10n), kindStyle))
                      .reduce(math.max);
                  final add = phoenixTextWidth(context, context.l10n.add, kindStyle.copyWith(fontWeight: FontWeight.w600));
                  // On one line only with a field that shows its whole hint.
                  final field = AddonKind.values
                      .map((k) => phoenixTextWidth(context, k.hint(context.l10n), const TextStyle(fontSize: PhoenixType.body)))
                      .reduce(math.max);
                  if (constraints.maxWidth >= math.max(520, picker + 44 + 8 + field + 28 + 8 + add + 30)) {
                    return Row(
                      children: [
                        kindPicker,
                        const SizedBox(width: 8),
                        Expanded(child: urlField),
                        const SizedBox(width: 8),
                        addBtn,
                      ],
                    );
                  }
                  // What is beside each text in its control, and the gap between the two.
                  final beside = picker + 44 + 8 + add + 30 <= constraints.maxWidth;
                  return Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    spacing: 8,
                    children: [
                      if (beside) Row(spacing: 8, children: [Expanded(child: kindPicker), addBtn]) else kindPicker,
                      urlField,
                      if (!beside) addBtn,
                    ],
                  );
                },
              ),
              if (_notice != null) ...[
                const SizedBox(height: 10),
                if (_noticeIsError)
                  PhoenixErrorText(_notice!)
                else
                  Text(
                    _notice!,
                    style: const TextStyle(color: PhoenixColors.healthyGreen, fontSize: PhoenixType.small),
                  ),
              ],
              if (installed.isNotEmpty) ...[
                const SizedBox(height: 14),
                Container(
                  decoration: phoenixInsetDecoration(radius: PhoenixRadius.md),
                  child: Column(
                    children: [
                      for (int i = 0; i < installed.length; i++) ...[
                        if (i > 0) const Divider(height: 1, color: PhoenixColors.borderSubtle),
                        ClickTarget(
                          (installed[i].badge, installed[i].url),
                          child: _InstalledSourceRow(item: installed[i]),
                        ),
                      ],
                    ],
                  ),
                ),
              ],
              const SizedBox(height: 14),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  OutlinedButton.icon(
                    onPressed: _openImportDialog,
                    style: phoenixOutlinedButtonStyle(),
                    icon: const Icon(Icons.file_download_outlined, size: 15),
                    label: Text(context.l10n.importJsonUrl),
                  ),
                  OutlinedButton.icon(
                    onPressed: _exportJson,
                    style: phoenixOutlinedButtonStyle(),
                    icon: const Icon(Icons.copy_all_rounded, size: 15),
                    label: Text(context.l10n.exportConfig),
                  ),
                ],
              ),
            ],
          ),
        ),
        const SizedBox(height: 12),
        const MetadataSourcePanel(),
      ],
    );
  }
}

/// The "Import sources from JSON or URL" dialog. Pops with the summary line to
/// show, or `null` when cancelled.
///
/// It owns its text controller: the dialog keeps building through its closing
/// animation after it pops, so the controller must live exactly as long as the
/// dialog's own element (disposing it when `showDialog` returns crashed the
/// closing frames).
class _ImportSourcesDialog extends ConsumerStatefulWidget {
  const _ImportSourcesDialog();

  @override
  ConsumerState<_ImportSourcesDialog> createState() => _ImportSourcesDialogState();
}

class _ImportSourcesDialogState extends ConsumerState<_ImportSourcesDialog> {
  final _inputCtrl = TextEditingController();
  String? _error;
  bool _importing = false;

  @override
  void dispose() {
    _inputCtrl.dispose();
    super.dispose();
  }

  Future<void> _import() async {
    // Not `ref` afterwards: it fails once the dialog is closed, and settings
    // without the new addons would then be saved over them.
    final settings = ref.read(settingsProvider.notifier);
    setState(() {
      _importing = true;
      _error = null;
    });
    try {
      final res = await sources_api.importSourcesJson(input: _inputCtrl.text);
      settings.reload(includeCatalog: res.catalogUpdated);
      if (!mounted) return;
      final l = context.l10n;
      final added = res.streamAddonsAdded + res.subtitleAddonsAdded;
      closeOwnRoute(
        context,
        added == 0 && !res.catalogUpdated
            ? l.importNothingNew
            : res.catalogUpdated
                ? l.importedSourcesAndCatalog(added)
                : l.importedSources(added),
      );
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _importing = false;
        _error = reportError('sources.import', e, describe: addonErrorText, notify: false);
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return PhoenixGlassAlert(
      title: Text(
        l.importSourcesTitle,
        style: TextStyle(
          color: PhoenixColors.textPrimary,
          fontSize: PhoenixType.lead,
          fontWeight: FontWeight.w600,
        ),
      ),
      content: SizedBox(
        width: 520,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Text(
              l.importSourcesHint,
              style: TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small, height: 1.45),
            ),
            const SizedBox(height: 12),
            TextField(
              controller: _inputCtrl,
              autocorrect: false,
              smartDashesType: SmartDashesType.disabled,
              smartQuotesType: SmartQuotesType.disabled,
              minLines: 4,
              maxLines: 9,
              style: const TextStyle(
                color: PhoenixColors.textPrimary,
                fontSize: PhoenixType.small,
                fontFamily: 'monospace',
              ),
              decoration: InputDecoration(
                hintText:
                    '{\n  "stream_addons": ["https://addon.example/manifest.json"],\n  "subtitle_addons": ["https://subtitles-addon.example/manifest.json"]\n}',
                hintStyle: const TextStyle(color: PhoenixColors.textDim, fontSize: PhoenixType.small),
                filled: true,
                fillColor: const Color(0x0DFFFFFF),
                border: OutlineInputBorder(
                  borderRadius: BorderRadius.circular(PhoenixRadius.md),
                  borderSide: const BorderSide(color: PhoenixColors.glassRimStrong),
                ),
                enabledBorder: OutlineInputBorder(
                  borderRadius: BorderRadius.circular(PhoenixRadius.md),
                  borderSide: const BorderSide(color: PhoenixColors.glassRimStrong),
                ),
                focusedBorder: OutlineInputBorder(
                  borderRadius: BorderRadius.circular(PhoenixRadius.md),
                  borderSide: const BorderSide(color: PhoenixColors.accent),
                ),
              ),
            ),
            if (_error != null) ...[
              const SizedBox(height: 8),
              PhoenixErrorText(_error!),
            ],
          ],
        ),
      ),
      actions: [
        TextButton(
          onPressed: _importing ? null : () => closeOwnRoute(context),
          style: phoenixTextButtonStyle(),
          child: Text(l.cancel),
        ),
        FilledButton(
          onPressed: _importing ? null : _import,
          style: phoenixAccentButtonStyle(),
          child: _importing
              ? const SizedBox(
                  width: 14,
                  height: 14,
                  child: CircularProgressIndicator(strokeWidth: 2, color: Colors.white),
                )
              : Text(l.import),
        ),
      ],
    );
  }
}

class _InstalledSource {
  const _InstalledSource({
    required this.badge,
    required this.url,
    required this.onRemove,
  });

  final String badge;
  final String url;
  final VoidCallback onRemove;
}

class _InstalledSourceRow extends StatelessWidget {
  const _InstalledSourceRow({required this.item});

  final _InstalledSource item;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 9),
      child: Row(
        children: [
          Expanded(
            child: LayoutBuilder(
              builder: (context, box) {
                final tag = PhoenixTag(label: item.badge);
                final url = Text(
                  item.url,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.small),
                );
                final tagWidth = PhoenixTag.widthOf(context, item.badge);
                // Beside the tag the address would get less room than the tag: below it.
                if (box.maxWidth - tagWidth - 10 < tagWidth) {
                  return Column(crossAxisAlignment: CrossAxisAlignment.start, spacing: 4, children: [tag, url]);
                }
                return Row(spacing: 10, children: [tag, Expanded(child: url)]);
              },
            ),
          ),
          const SizedBox(width: 6),
          IconButton(
            tooltip: context.l10n.removeSource,
            padding: EdgeInsets.zero,
            constraints: const BoxConstraints.tightFor(width: 30, height: 30),
            visualDensity: VisualDensity.compact,
            icon: const Icon(Icons.close_rounded, size: 16, color: PhoenixColors.textMuted),
            onPressed: item.onRemove,
          ),
        ],
      ),
    );
  }
}

