import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart' show AnyhowException;
import 'package:material_ui/material_ui.dart';

import '../../../src/rust/api/sources.dart' as sources_api;
import '../../../ui/theme/phoenix_glass.dart';
import '../../../ui/theme/phoenix_menu.dart';
import '../../../ui/theme/phoenix_theme.dart';
import '../../browse/application/library_providers.dart';
import '../../../l10n/l10n.dart';
import '../../player/application/storage_space.dart';
import '../../details/presentation/source_picker.dart' show formatBytes;

enum _SourceKind {
  stremio,
  subtitle;

  String label(AppLocalizations l) => switch (this) {
        stremio => l.sourceKindStremio,
        subtitle => l.sourceKindSubtitles,
      };

  String hint(AppLocalizations l) => switch (this) {
        stremio => l.sourceKindStremioHint('https://addon.example/manifest.json', 'stremio://…'),
        subtitle => 'https://subtitles-addon.example/manifest.json',
      };
}

/// Settings → Sources & Addons: user-configured Stremio stream/subtitle/catalog
/// addons and JSON config import/export. Applies live with zero restart.
class SourcesSettingsSection extends ConsumerStatefulWidget {
  const SourcesSettingsSection({super.key});

  @override
  ConsumerState<SourcesSettingsSection> createState() => _SourcesSettingsSectionState();
}

class _SourcesSettingsSectionState extends ConsumerState<SourcesSettingsSection> {
  final _urlCtrl = TextEditingController();
  final _catalogCtrl = TextEditingController();
  bool _catalogSynced = false;
  _SourceKind _kind = _SourceKind.stremio;
  bool _busy = false;
  bool _catalogBusy = false;
  String? _notice;
  bool _noticeIsError = false;
  String? _catalogNotice;
  bool _catalogNoticeError = false;

  @override
  void dispose() {
    _urlCtrl.dispose();
    _catalogCtrl.dispose();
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
    final l = context.l10n;
    final raw = _urlCtrl.text.trim();
    if (raw.isEmpty) {
      _setNotice(l.enterProviderUrl, error: true);
      return;
    }
    final notifier = ref.read(settingsProvider.notifier);
    setState(() {
      _busy = true;
      _notice = null;
      _noticeIsError = false;
    });
    try {
      switch (_kind) {
        case _SourceKind.stremio:
          final info = await sources_api.inspectStremioAddon(url: raw);
          final roles = <String>[];
          if (info.hasStream) {
            notifier.addStreamAddon(info.baseUrl);
            roles.add(l.addonRoleStream);
          }
          if (info.hasSubtitles) {
            notifier.addSubtitleAddon(info.baseUrl);
            roles.add(l.addonRoleSubtitles);
          }
          if (info.hasCatalog && !info.hasStream && !info.hasSubtitles) {
            notifier.setCustomCatalogAddon(info.baseUrl);
            _catalogCtrl.text = info.baseUrl;
            roles.add(l.addonRoleCatalog);
          }
          if (roles.isEmpty) {
            // Fallback: manifest didn't declare standard resources; still add as stream addon.
            notifier.addStreamAddon(info.baseUrl);
            roles.add(l.addonRoleStream);
          }
          _urlCtrl.clear();
          _setNotice(l.addedAddon(info.name, roles.join(', ')));
        case _SourceKind.subtitle:
          final norm = sources_api.normalizeCustomSourceUrl(kind: 'subtitle', url: raw);
          notifier.addSubtitleAddon(norm);
          _urlCtrl.clear();
          _setNotice(l.addedSubtitleAddon);
      }
    } catch (e) {
      _setNotice(friendlySourceError(e), error: true);
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _exportJson() async {
    final l = context.l10n;
    try {
      final json = sources_api.exportSourcesJson();
      await Clipboard.setData(ClipboardData(text: json));
      _setNotice(l.copiedSourcesJson);
    } catch (e) {
      _setNotice(friendlySourceError(e), error: true);
    }
  }

  Future<void> _openImportDialog() async {
    final summary = await showDialog<String>(
      context: context,
      builder: (_) => const _ImportSourcesDialog(),
    );
    if (summary != null && mounted) {
      final updated = ref.read(settingsProvider);
      _catalogCtrl.text = updated.customCatalogAddon ?? '';
      _setNotice(summary);
    }
  }

  Future<void> _saveCatalogAddon() async {
    final raw = _catalogCtrl.text.trim();
    final notifier = ref.read(settingsProvider.notifier);
    if (raw.isEmpty) {
      notifier.setCustomCatalogAddon(null);
      setState(() {
        _catalogNotice = context.l10n.catalogReset;
        _catalogNoticeError = false;
      });
      return;
    }
    setState(() {
      _catalogBusy = true;
      _catalogNotice = null;
      _catalogNoticeError = false;
    });
    try {
      final info = await sources_api.inspectStremioAddon(url: raw);
      if (!info.hasCatalog) {
        if (!mounted) return;
        setState(() {
          _catalogNotice = context.l10n.notACatalogAddon;
          _catalogNoticeError = true;
        });
        return;
      }
      _catalogCtrl.text = info.baseUrl;
      notifier.setCustomCatalogAddon(info.baseUrl);
      if (!mounted) return;
      setState(() {
        _catalogNotice = context.l10n.catalogSwitched(info.name);
        _catalogNoticeError = false;
      });
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _catalogNotice = context.l10n.catalogVerifyFailed(friendlySourceError(e));
        _catalogNoticeError = true;
      });
    } finally {
      if (mounted) setState(() => _catalogBusy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final settings = ref.watch(settingsProvider);
    final notifier = ref.read(settingsProvider.notifier);
    if (!_catalogSynced) {
      _catalogSynced = true;
      _catalogCtrl.text = settings.customCatalogAddon ?? '';
    }
    // Changed elsewhere (the TV's phone setup page): show it, or saving this
    // field would put the old catalog back.
    ref.listen(settingsProvider.select((s) => s.customCatalogAddon), (_, next) {
      if (!_catalogBusy) _catalogCtrl.text = next ?? '';
    });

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
                        Row(
                          children: [
                            Container(
                              width: 6,
                              height: 6,
                              decoration: BoxDecoration(
                                shape: BoxShape.circle,
                                color: streamCount > 0
                                    ? PhoenixColors.healthyGreen
                                    : PhoenixColors.textMuted,
                              ),
                            ),
                            const SizedBox(width: 6),
                            Flexible(
                              child: Text(
                                statusText,
                                overflow: TextOverflow.ellipsis,
                                style: const TextStyle(
                                  color: PhoenixColors.textSecondary,
                                  fontSize: PhoenixType.small,
                                ),
                              ),
                            ),
                          ],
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
                  final wide = constraints.maxWidth >= 520;
                  final kindPicker = PhoenixMenuButton<_SourceKind>(
                    selected: _kind,
                    onSelected: (v) => setState(() => _kind = v),
                    items: [for (final k in _SourceKind.values) PhoenixMenuItem(value: k, label: k.label(context.l10n))],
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
                            _kind.label(context.l10n),
                            style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.small),
                          ),
                          const SizedBox(width: 6),
                          const Icon(Icons.keyboard_arrow_down_rounded, size: 16, color: PhoenixColors.textMuted),
                        ],
                      ),
                    ),
                  );
                  final urlField = PhoenixTextField(
                    controller: _urlCtrl,
                    hintText: _kind.hint(context.l10n),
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

                  if (wide) {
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
                  return Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: [
                      Row(
                        children: [
                          Expanded(child: kindPicker),
                          const SizedBox(width: 8),
                          addBtn,
                        ],
                      ),
                      const SizedBox(height: 8),
                      urlField,
                    ],
                  );
                },
              ),
              if (_notice != null) ...[
                const SizedBox(height: 10),
                Text(
                  _notice!,
                  style: TextStyle(
                    color: _noticeIsError ? PhoenixColors.badRed : PhoenixColors.healthyGreen,
                    fontSize: PhoenixType.small,
                  ),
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
                        _InstalledSourceRow(item: installed[i]),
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
        Container(
          decoration: phoenixPanelDecoration(),
          padding: const EdgeInsets.all(18),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                context.l10n.catalogAddonTitle,
                style: TextStyle(
                  color: PhoenixColors.textPrimary,
                  fontSize: PhoenixType.body,
                  fontWeight: FontWeight.w500,
                ),
              ),
              const SizedBox(height: 2),
              Text(
                context.l10n.catalogAddonHint,
                style: TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
              ),
              const SizedBox(height: 10),
              Row(
                children: [
                  Expanded(
                    child: PhoenixTextField(
                      controller: _catalogCtrl,
                      hintText: context.l10n.catalogAddonPlaceholder('https://v3-cinemeta.strem.io'),
                      onSubmitted: (_) => unawaited(_saveCatalogAddon()),
                    ),
                  ),
                  const SizedBox(width: 8),
                  OutlinedButton(
                    onPressed: _catalogBusy ? null : _saveCatalogAddon,
                    style: phoenixOutlinedButtonStyle(),
                    child: _catalogBusy
                        ? const SizedBox(
                            width: 14,
                            height: 14,
                            child: CircularProgressIndicator(
                              strokeWidth: 2,
                              color: PhoenixColors.textPrimary,
                            ),
                          )
                        : Text(context.l10n.save),
                  ),
                  if (settings.customCatalogAddon != null) ...[
                    const SizedBox(width: 6),
                    TextButton(
                      onPressed: _catalogBusy
                          ? null
                          : () {
                              _catalogCtrl.clear();
                              unawaited(_saveCatalogAddon());
                            },
                      style: phoenixTextButtonStyle(),
                      child: Text(context.l10n.reset),
                    ),
                  ],
                ],
              ),
              if (_catalogNotice != null) ...[
                const SizedBox(height: 8),
                Text(
                  _catalogNotice!,
                  style: TextStyle(
                    color: _catalogNoticeError ? PhoenixColors.badRed : PhoenixColors.healthyGreen,
                    fontSize: PhoenixType.small,
                  ),
                ),
              ],
            ],
          ),
        ),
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
    setState(() {
      _importing = true;
      _error = null;
    });
    try {
      final res = await sources_api.importSourcesJson(input: _inputCtrl.text);
      ref.read(settingsProvider.notifier).reload(includeCatalog: res.catalogUpdated);
      if (!mounted) return;
      final l = context.l10n;
      final added = res.streamAddonsAdded + res.subtitleAddonsAdded;
      Navigator.of(context).pop(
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
        _error = friendlySourceError(e);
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
              Text(
                _error!,
                style: const TextStyle(color: PhoenixColors.badRed, fontSize: PhoenixType.small),
              ),
            ],
          ],
        ),
      ),
      actions: [
        TextButton(
          onPressed: _importing ? null : () => Navigator.of(context).pop(),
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
          PhoenixTag(label: item.badge),
          const SizedBox(width: 10),
          Expanded(
            child: Text(
              item.url,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.small),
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

/// Short, user-facing text for a source/addon error (strips Rust backtraces & cause chains).
String friendlySourceError(Object err) {
  if ('$err'.contains('episode_file_required')) return currentL10n.chooseEpisodeFile;
  final short = parseNotEnoughSpace(err);
  if (short != null) {
    return currentL10n.notEnoughSpace(formatBytes(short.needed.toDouble()), formatBytes(short.available.toDouble()));
  }
  var msg = err is AnyhowException ? err.message : '$err';
  msg = msg
      .replaceFirst(RegExp(r'^AnyhowException\('), '')
      .replaceFirst(RegExp(r'\)$'), '');
  for (final marker in const ['Stack backtrace', 'Caused by:']) {
    final idx = msg.indexOf(marker);
    if (idx >= 0) msg = msg.substring(0, idx);
  }
  msg = msg
      .replaceFirst(RegExp(r'^sources network error:\s*', caseSensitive: false), '')
      .replaceFirst(RegExp(r'^sources parse error:\s*', caseSensitive: false), '')
      .replaceFirst(RegExp(r'^invalid source query:\s*', caseSensitive: false), '')
      .trim();
  if (msg.contains('404 Not Found')) {
    return currentL10n.errorNoManifest;
  }
  return msg.isEmpty ? currentL10n.operationFailed : msg;
}
