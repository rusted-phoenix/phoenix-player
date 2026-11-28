import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart' show AnyhowException;
import 'package:material_ui/material_ui.dart';

import '../../../src/rust/api/sources.dart' as sources_api;
import '../../../ui/theme/phoenix_theme.dart';
import '../../browse/application/library_providers.dart';
import '../../../l10n/l10n.dart';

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
    final inputCtrl = TextEditingController();
    String? dialogError;
    bool importing = false;

    final summary = await showDialog<String>(
      context: context,
      builder: (dialogCtx) => StatefulBuilder(
        builder: (ctx, setDialogState) => AlertDialog(
          backgroundColor: PhoenixColors.bgElevated,
          shape: RoundedRectangleBorder(
            borderRadius: BorderRadius.circular(14),
            side: const BorderSide(color: PhoenixColors.borderMedium),
          ),
          title: Text(
            context.l10n.importSourcesTitle,
            style: TextStyle(
              color: PhoenixColors.textPrimary,
              fontSize: 16,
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
                  context.l10n.importSourcesHint,
                  style: TextStyle(color: PhoenixColors.textSecondary, fontSize: 12.5, height: 1.45),
                ),
                const SizedBox(height: 12),
                TextField(
                  controller: inputCtrl,
                  minLines: 4,
                  maxLines: 9,
                  style: const TextStyle(
                    color: PhoenixColors.textPrimary,
                    fontSize: 12.5,
                    fontFamily: 'monospace',
                  ),
                  decoration: InputDecoration(
                    hintText:
                        '{\n  "stream_addons": ["https://addon.example/manifest.json"],\n  "subtitle_addons": ["https://subtitles-addon.example/manifest.json"]\n}',
                    hintStyle: const TextStyle(color: PhoenixColors.textDim, fontSize: 12),
                    filled: true,
                    fillColor: const Color(0x0DFFFFFF),
                    border: OutlineInputBorder(
                      borderRadius: BorderRadius.circular(8),
                      borderSide: const BorderSide(color: PhoenixColors.borderMedium),
                    ),
                    enabledBorder: OutlineInputBorder(
                      borderRadius: BorderRadius.circular(8),
                      borderSide: const BorderSide(color: PhoenixColors.borderMedium),
                    ),
                    focusedBorder: OutlineInputBorder(
                      borderRadius: BorderRadius.circular(8),
                      borderSide: const BorderSide(color: PhoenixColors.accent),
                    ),
                  ),
                ),
                if (dialogError != null) ...[
                  const SizedBox(height: 8),
                  Text(
                    dialogError!,
                    style: const TextStyle(color: PhoenixColors.badRed, fontSize: 12),
                  ),
                ],
              ],
            ),
          ),
          actions: [
            TextButton(
              onPressed: importing ? null : () => Navigator.of(dialogCtx).pop(),
              style: phoenixTextButtonStyle(),
              child: Text(context.l10n.cancel),
            ),
            FilledButton(
              onPressed: importing
                  ? null
                  : () async {
                      setDialogState(() {
                        importing = true;
                        dialogError = null;
                      });
                      try {
                        final res = await sources_api.importSourcesJson(input: inputCtrl.text);
                        ref
                            .read(settingsProvider.notifier)
                            .reload(includeCatalog: res.catalogUpdated);
                        if (dialogCtx.mounted) {
                          final added = res.streamAddonsAdded + res.subtitleAddonsAdded;
                          Navigator.of(dialogCtx).pop(
                            added == 0 && !res.catalogUpdated
                                ? dialogCtx.l10n.importNothingNew
                                : res.catalogUpdated
                                    ? dialogCtx.l10n.importedSourcesAndCatalog(added)
                                    : dialogCtx.l10n.importedSources(added),
                          );
                        }
                      } catch (e) {
                        setDialogState(() {
                          importing = false;
                          dialogError = friendlySourceError(e);
                        });
                      }
                    },
              style: phoenixAccentButtonStyle(),
              child: importing
                  ? const SizedBox(
                      width: 14,
                      height: 14,
                      child: CircularProgressIndicator(strokeWidth: 2, color: Colors.white),
                    )
                  : Text(context.l10n.import),
            ),
          ],
        ),
      ),
    );
    inputCtrl.dispose();
    if (summary != null) {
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

    final installed = <_InstalledSource>[
      for (final u in settings.streamAddons)
        _InstalledSource(
          badge: context.l10n.badgeStremioStream,
          badgeColor: PhoenixColors.accent,
          url: u,
          onRemove: () => notifier.removeStreamAddon(u),
        ),
      for (final u in settings.subtitleAddons)
        _InstalledSource(
          badge: context.l10n.sourceKindSubtitles,
          badgeColor: PhoenixColors.healthyGreen,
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
          decoration: BoxDecoration(
            color: PhoenixColors.bgElevated,
            borderRadius: BorderRadius.circular(11),
            border: Border.all(color: PhoenixColors.borderSubtle),
          ),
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
                      color: const Color(0x1FEF4A3C),
                      borderRadius: BorderRadius.circular(9),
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
                            fontSize: 14,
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
                                  fontSize: 12,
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
                style: TextStyle(color: PhoenixColors.textSecondary, fontSize: 12.5, height: 1.45),
              ),
              const SizedBox(height: 14),
              LayoutBuilder(
                builder: (context, constraints) {
                  final wide = constraints.maxWidth >= 520;
                  final kindPicker = Container(
                    height: PhoenixMetrics.controlHeight,
                    padding: const EdgeInsets.symmetric(horizontal: 10),
                    decoration: BoxDecoration(
                      color: PhoenixColors.bgSurface,
                      borderRadius: BorderRadius.circular(PhoenixMetrics.controlRadius),
                      border: Border.all(color: PhoenixColors.borderMedium),
                    ),
                    child: DropdownButtonHideUnderline(
                      child: DropdownButton<_SourceKind>(
                        value: _kind,
                        dropdownColor: PhoenixColors.bgSurface,
                        style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: 12.5),
                        icon: const Icon(
                          Icons.keyboard_arrow_down_rounded,
                          size: 16,
                          color: PhoenixColors.textMuted,
                        ),
                        items: [
                          for (final k in _SourceKind.values)
                            DropdownMenuItem(value: k, child: Text(k.label(context.l10n))),
                        ],
                        onChanged: (v) {
                          if (v != null) setState(() => _kind = v);
                        },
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
                    fontSize: 12,
                  ),
                ),
              ],
              if (installed.isNotEmpty) ...[
                const SizedBox(height: 14),
                Container(
                  decoration: BoxDecoration(
                    color: PhoenixColors.bgSurface,
                    borderRadius: BorderRadius.circular(9),
                    border: Border.all(color: PhoenixColors.borderSubtle),
                  ),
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
          decoration: BoxDecoration(
            color: PhoenixColors.bgElevated,
            borderRadius: BorderRadius.circular(11),
            border: Border.all(color: PhoenixColors.borderSubtle),
          ),
          padding: const EdgeInsets.all(18),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                context.l10n.catalogAddonTitle,
                style: TextStyle(
                  color: PhoenixColors.textPrimary,
                  fontSize: 13.5,
                  fontWeight: FontWeight.w500,
                ),
              ),
              const SizedBox(height: 2),
              Text(
                context.l10n.catalogAddonHint,
                style: TextStyle(color: PhoenixColors.textMuted, fontSize: 12),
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
                    fontSize: 12,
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

class _InstalledSource {
  const _InstalledSource({
    required this.badge,
    required this.badgeColor,
    required this.url,
    required this.onRemove,
  });

  final String badge;
  final Color badgeColor;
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
          Container(
            padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 3),
            decoration: BoxDecoration(
              color: item.badgeColor.withValues(alpha: 0.14),
              borderRadius: BorderRadius.circular(6),
              border: Border.all(color: item.badgeColor.withValues(alpha: 0.35)),
            ),
            child: Text(
              item.badge,
              style: TextStyle(
                color: item.badgeColor,
                fontSize: 11,
                fontWeight: FontWeight.w600,
              ),
            ),
          ),
          const SizedBox(width: 10),
          Expanded(
            child: Text(
              item.url,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: 12.5),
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
