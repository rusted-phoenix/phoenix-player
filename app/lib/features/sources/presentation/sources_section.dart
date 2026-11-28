import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart' show AnyhowException;
import 'package:material_ui/material_ui.dart';

import '../../../src/rust/api/sources.dart' as sources_api;
import '../../../ui/theme/phoenix_theme.dart';
import '../../browse/application/library_providers.dart';

enum _SourceKind {
  stremio('Stremio Addon', 'https://addon.example/manifest.json or stremio://…'),
  subtitle('Stremio Subtitles', 'https://subtitles-addon.example/manifest.json');

  const _SourceKind(this.label, this.hint);
  final String label;
  final String hint;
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
    final raw = _urlCtrl.text.trim();
    if (raw.isEmpty) {
      _setNotice('Enter a provider URL first.', error: true);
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
            roles.add('Stream');
          }
          if (info.hasSubtitles) {
            notifier.addSubtitleAddon(info.baseUrl);
            roles.add('Subtitles');
          }
          if (info.hasCatalog && !info.hasStream && !info.hasSubtitles) {
            notifier.setCustomCatalogAddon(info.baseUrl);
            _catalogCtrl.text = info.baseUrl;
            roles.add('Catalog');
          }
          if (roles.isEmpty) {
            // Fallback: manifest didn't declare standard resources; still add as stream addon.
            notifier.addStreamAddon(info.baseUrl);
            roles.add('Stream');
          }
          _urlCtrl.clear();
          _setNotice('Added "${info.name}" (${roles.join(', ')})');
        case _SourceKind.subtitle:
          final norm = sources_api.normalizeCustomSourceUrl(kind: 'subtitle', url: raw);
          notifier.addSubtitleAddon(norm);
          _urlCtrl.clear();
          _setNotice('Added Stremio subtitle addon');
      }
    } catch (e) {
      _setNotice(friendlySourceError(e), error: true);
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _exportJson() async {
    try {
      final json = sources_api.exportSourcesJson();
      await Clipboard.setData(ClipboardData(text: json));
      _setNotice('Copied sources JSON configuration to clipboard.');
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
          title: const Text(
            'Import Sources JSON or URL',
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
                const Text(
                  'Paste either a raw JSON configuration or an https:// URL pointing to a data-only sources JSON bundle.',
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
              child: const Text('Cancel'),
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
                          Navigator.of(dialogCtx).pop(res.message);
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
                  : const Text('Import'),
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
        _catalogNotice = 'Reset to default Cinemeta catalog.';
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
          _catalogNotice =
              'Not a Stremio catalog addon (no catalog resource in /manifest.json).';
          _catalogNoticeError = true;
        });
        return;
      }
      _catalogCtrl.text = info.baseUrl;
      notifier.setCustomCatalogAddon(info.baseUrl);
      if (!mounted) return;
      setState(() {
        _catalogNotice = 'Catalog switched to "${info.name}".';
        _catalogNoticeError = false;
      });
    } catch (e) {
      if (!mounted) return;
      setState(() {
        _catalogNotice =
            'Could not verify Stremio catalog manifest (${friendlySourceError(e)}).';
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
          badge: 'Stremio Stream',
          badgeColor: PhoenixColors.accent,
          url: u,
          onRemove: () => notifier.removeStreamAddon(u),
        ),
      for (final u in settings.subtitleAddons)
        _InstalledSource(
          badge: 'Stremio Subtitles',
          badgeColor: PhoenixColors.healthyGreen,
          url: u,
          onRemove: () => notifier.removeSubtitleAddon(u),
        ),
    ];

    final streamCount = settings.streamAddons.length;
    final statusText = streamCount > 0
        ? '$streamCount stream ${streamCount == 1 ? 'addon' : 'addons'} active'
        : 'No stream addons yet. Add an addon URL or import a JSON config below.';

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
                        const Text(
                          'Stream Addons',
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
              const Text(
                'Phoenix Player comes with no stream sources. Add Stremio addons you trust; requests go straight from your device. Only stream content you have the rights to.',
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
                            DropdownMenuItem(value: k, child: Text(k.label)),
                        ],
                        onChanged: (v) {
                          if (v != null) setState(() => _kind = v);
                        },
                      ),
                    ),
                  );
                  final urlField = PhoenixTextField(
                    controller: _urlCtrl,
                    hintText: _kind.hint,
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
                        : const Text('Add'),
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
                    label: const Text('Import JSON / URL'),
                  ),
                  OutlinedButton.icon(
                    onPressed: _exportJson,
                    style: phoenixOutlinedButtonStyle(),
                    icon: const Icon(Icons.copy_all_rounded, size: 15),
                    label: const Text('Export Config'),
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
              const Text(
                'Metadata Catalog Addon (Optional)',
                style: TextStyle(
                  color: PhoenixColors.textPrimary,
                  fontSize: 13.5,
                  fontWeight: FontWeight.w500,
                ),
              ),
              const SizedBox(height: 2),
              const Text(
                'Defaults to Cinemeta (v3-cinemeta.strem.io). Leave blank for default or enter a Stremio catalog addon URL.',
                style: TextStyle(color: PhoenixColors.textMuted, fontSize: 12),
              ),
              const SizedBox(height: 10),
              Row(
                children: [
                  Expanded(
                    child: PhoenixTextField(
                      controller: _catalogCtrl,
                      hintText: 'Default: https://v3-cinemeta.strem.io',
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
                        : const Text('Save'),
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
                      child: const Text('Reset'),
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
            tooltip: 'Remove source',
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
    return 'HTTP 404 Not Found — no Stremio /manifest.json at that URL';
  }
  return msg.isEmpty ? 'Operation failed.' : msg;
}
