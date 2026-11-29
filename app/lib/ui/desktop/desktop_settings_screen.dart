import 'dart:async';

import 'package:file_selector/file_selector.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/accounts/presentation/accounts_section.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/details/presentation/source_picker.dart' show formatBytes;
import '../../features/sources/presentation/sources_section.dart';
import '../../features/update/presentation/update_status_row.dart';
import '../../src/rust/api/app.dart' as rust_app;
import '../../src/rust/api/store.dart' as store;
import '../../src/rust/api/stream.dart' as stream_api;
import '../../src/rust/api/types.dart' show NetInterfaceItem;
import '../mobile/mobile_widgets.dart' show MobileAndroidNavScrim;
import '../theme/phoenix_theme.dart';
import 'desktop_shortcuts_dialog.dart';
import 'window_chrome.dart';
import '../../l10n/l10n.dart';

const _subtitleLanguageOptions = <(String, String)>[
  ('', 'Off'),
  ('en', 'English'),
  ('es', 'Spanish'),
  ('fr', 'French'),
  ('de', 'German'),
  ('it', 'Italian'),
  ('pt', 'Portuguese'),
  ('pob', 'Portuguese (BR)'),
  ('ru', 'Russian'),
  ('ka', 'Georgian'),
  ('uk', 'Ukrainian'),
  ('tr', 'Turkish'),
  ('ar', 'Arabic'),
  ('ja', 'Japanese'),
  ('ko', 'Korean'),
  ('zh', 'Chinese'),
];

List<(String, String)> _subtitleColorOptions(AppLocalizations l) => [
      ('#FFFFFF', l.colorWhite),
      ('#F5D76E', l.colorWarmYellow),
      ('#7CE0FF', l.colorSoftCyan),
      ('#D0D5DF', l.colorLightGrey),
    ];

List<(String, String)> _subtitleBgOptions(AppLocalizations l) => [
      ('outline', l.subtitleStyleOutline),
      ('box', l.subtitleStyleBox),
      ('none', l.subtitleStyleShadow),
    ];

/// Minimalist Cinema Noir Settings screen backed by `phoenix-store` persistence
/// and real torrent cache inspection & cleanup.
class DesktopSettingsScreen extends ConsumerStatefulWidget {
  const DesktopSettingsScreen({super.key, this.clearCacheAction});

  /// Optional override for clearing torrent cache (used in widget tests).
  final Future<int> Function()? clearCacheAction;

  @override
  ConsumerState<DesktopSettingsScreen> createState() => _DesktopSettingsScreenState();
}

class _DesktopSettingsScreenState extends ConsumerState<DesktopSettingsScreen> {
  final _cacheDirCtrl = TextEditingController();
  bool _cacheDirSynced = false;
  bool _clearing = false;
  String? _clearNotice;
  String? _cacheDirNotice;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) ref.invalidate(cacheStatsProvider);
    });
  }

  @override
  void dispose() {
    _cacheDirCtrl.dispose();
    super.dispose();
  }

  Future<void> _browseCacheDir(SettingsNotifier notifier) async {
    final l = context.l10n;
    try {
      final initial = _cacheDirCtrl.text.trim();
      final picked = await getDirectoryPath(
        initialDirectory: initial.isEmpty ? null : initial,
        confirmButtonText: l.selectCacheFolder,
      );
      if (picked == null || picked.trim().isEmpty || !mounted) return;
      _cacheDirCtrl.text = picked.trim();
      notifier.setCustomCacheDir(picked.trim());
      setState(() => _cacheDirNotice = l.cacheDirSaved);
    } catch (e) {
      if (mounted) setState(() => _cacheDirNotice = l.couldNotOpenFolderPicker('$e'));
    }
  }

  Future<void> _clearCache() async {
    final l = context.l10n;
    setState(() {
      _clearing = true;
      _clearNotice = null;
    });
    try {
      final freed = await (widget.clearCacheAction ?? store.clearTorrentCache)();
      ref.invalidate(cacheStatsProvider);
      ref.invalidate(cachedTorrentHashesProvider);
      if (mounted) {
        setState(() {
          _clearNotice = freed > 0
              ? l.cacheCleared(formatBytes(freed.toDouble()))
              : l.cacheAlreadyEmpty;
        });
      }
    } catch (e) {
      if (mounted) setState(() => _clearNotice = l.clearCacheFailed('$e'));
    } finally {
      if (mounted) setState(() => _clearing = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final settings = ref.watch(settingsProvider);
    final notifier = ref.read(settingsProvider.notifier);
    final cacheStats = ref.watch(cacheStatsProvider);
    if (!_cacheDirSynced) {
      _cacheDirSynced = true;
      _cacheDirCtrl.text = settings.customCacheDir ?? '';
    }

    // Phones: no window/fullscreen, folder pickers, file manager or keyboard.
    final desktop = isDesktopHost;
    final hPad = desktop ? 32.0 : 16.0;
    final bottomPad = 56.0 + MediaQuery.viewPaddingOf(context).bottom;

    return Scaffold(
      backgroundColor: PhoenixColors.bg,
      body: PhoenixBackdropCanvas(
        child: Stack(
          fit: StackFit.expand,
          children: [
            Column(
              children: [
                DesktopDetailTopBar(title: l.settings, onBack: () => context.pop()),
                const Divider(height: 1, color: PhoenixColors.borderSubtle),
                Expanded(
              child: SingleChildScrollView(
                padding: EdgeInsets.fromLTRB(hPad, desktop ? 30 : 20, hPad, bottomPad),
                child: Center(
                  child: ConstrainedBox(
                    constraints: const BoxConstraints(maxWidth: 780),
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        _GroupHeader(title: l.settingsSourcesAddons),
                        const SourcesSettingsSection(),
                        const SizedBox(height: 28),
                        _GroupHeader(title: l.settingsAccounts),
                        const AccountsSettingsSection(),
                        const SizedBox(height: 28),
                        _GroupHeader(title: l.settingsLanguage),
                        _SettingsContainer(
                          children: [
                            _SettingDropdownRow<String>(
                              label: l.appLanguage,
                              subtitle: l.appLanguageSubtitle,
                              value: kUiLanguages.any((o) => o.$1 == settings.uiLanguage)
                                  ? settings.uiLanguage!
                                  : '',
                              options: ['', for (final o in kUiLanguages) o.$1],
                              itemLabel: (code) => code.isEmpty
                                  ? l.systemDefault
                                  : kUiLanguages.firstWhere((o) => o.$1 == code).$2,
                              onChanged: (v) {
                                if (v != null) notifier.setUiLanguage(v.isEmpty ? null : v);
                              },
                            ),
                            const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            _SettingDropdownRow<String>(
                              label: l.defaultLanguage,
                              subtitle: l.defaultLanguageSubtitle,
                              value: settings.language,
                              options: const ['English', 'Spanish', 'French', 'German', 'Italian'],
                              itemLabel: (v) => languageLabel(l, v),
                              onChanged: (v) {
                                if (v != null) notifier.setLanguage(v);
                              },
                            ),
                          ],
                        ),
                        const SizedBox(height: 28),
                        _GroupHeader(title: l.settingsSubtitles),
                        _SettingsContainer(
                          children: [
                            _SettingDropdownRow<String>(
                              label: l.defaultSubtitleLanguage,
                              subtitle:
                                  l.defaultSubtitleLanguageSubtitle,
                              value: _subtitleLanguageOptions.any(
                                      (o) => o.$1 == (settings.defaultSubtitleLanguage ?? ''))
                                  ? (settings.defaultSubtitleLanguage ?? '')
                                  : '',
                              options: [for (final o in _subtitleLanguageOptions) o.$1],
                              itemLabel: (code) => code.isEmpty
                                  ? l.off
                                  : languageLabel(
                                      l,
                                      _subtitleLanguageOptions
                                          .firstWhere((o) => o.$1 == code, orElse: () => ('', ''))
                                          .$2,
                                    ),
                              onChanged: (v) {
                                if (v != null) {
                                  notifier.setDefaultSubtitleLanguage(v.isEmpty ? null : v);
                                }
                              },
                            ),
                            const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            _SettingDropdownRow<int>(
                              label: l.subtitleSize,
                              subtitle: l.subtitleSizeSubtitle,
                              value: const [75, 100, 125, 150].contains(settings.subtitleScalePct)
                                  ? settings.subtitleScalePct
                                  : 100,
                              options: const [75, 100, 125, 150],
                              itemLabel: (pct) => switch (pct) {
                                75 => l.sizeSmall(75),
                                125 => l.sizeLarge(125),
                                150 => l.sizeExtraLarge(150),
                                _ => l.sizeMedium(100),
                              },
                              onChanged: (v) {
                                if (v != null) notifier.setSubtitleScalePct(v);
                              },
                            ),
                            const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            _SettingDropdownRow<String>(
                              label: l.subtitleColor,
                              subtitle: l.subtitleColorSubtitle,
                              value: _subtitleColorOptions(l)
                                      .any((o) => o.$1 == settings.subtitleColor)
                                  ? settings.subtitleColor
                                  : '#FFFFFF',
                              options: [for (final o in _subtitleColorOptions(l)) o.$1],
                              itemLabel: (hex) => _subtitleColorOptions(l)
                                  .firstWhere((o) => o.$1 == hex, orElse: () => ('#FFFFFF', l.colorWhite))
                                  .$2,
                              onChanged: (v) {
                                if (v != null) notifier.setSubtitleColor(v);
                              },
                            ),
                            const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            _SettingDropdownRow<String>(
                              label: l.subtitleStyle,
                              subtitle: l.subtitleStyleSubtitle,
                              value: _subtitleBgOptions(l)
                                      .any((o) => o.$1 == settings.subtitleBackground)
                                  ? settings.subtitleBackground
                                  : 'outline',
                              options: [for (final o in _subtitleBgOptions(l)) o.$1],
                              itemLabel: (id) => _subtitleBgOptions(l)
                                  .firstWhere(
                                    (o) => o.$1 == id,
                                    orElse: () => ('outline', l.subtitleStyleOutline),
                                  )
                                  .$2,
                              onChanged: (v) {
                                if (v != null) notifier.setSubtitleBackground(v);
                              },
                            ),
                          ],
                        ),
                        const SizedBox(height: 28),
                        _GroupHeader(title: l.settingsPlayback),
                        _SettingsContainer(
                          children: [
                            _SettingDropdownRow<int>(
                              label: l.preferredQuality,
                              subtitle: l.preferredQualitySubtitle,
                              value: settings.defaultQualityHeight,
                              options: const [720, 1080, 2160],
                              itemLabel: (h) => '${h}p',
                              onChanged: (v) {
                                if (v != null) notifier.setDefaultQuality(v);
                              },
                            ),
                            if (desktop) ...[
                              const Divider(height: 1, color: PhoenixColors.borderSubtle),
                              _SettingToggleRow(
                                label: l.startFullscreen,
                                subtitle: l.startFullscreenSubtitle,
                                value: settings.startFullscreen,
                                onChanged: notifier.setStartFullscreen,
                              ),
                            ],
                            const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            _SettingToggleRow(
                              label: l.downloadNextEpisode,
                              subtitle:
                                  l.downloadNextEpisodeSubtitle,
                              value: settings.downloadNextEpisode,
                              onChanged: notifier.setDownloadNextEpisode,
                            ),
                            const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            _SettingToggleRow(
                              label: l.audioPassthrough,
                              subtitle:
                                  l.audioPassthroughSubtitle,
                              value: settings.audioPassthrough,
                              onChanged: notifier.setAudioPassthrough,
                            ),
                            const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            _SettingToggleRow(
                              label: l.compatibilityVideoMode,
                              subtitle: desktop
                                  ? l.compatibilityVideoModeDesktop
                                  : l.compatibilityVideoModeMobile,
                              value: settings.softwareVideoRendering,
                              onChanged: notifier.setSoftwareVideoRendering,
                            ),
                          ],
                        ),
                        const SizedBox(height: 28),
                        _GroupHeader(title: l.settingsBandwidth),
                        _SettingsContainer(
                          children: [
                            _SettingToggleRow(
                              label: l.allowSeeding,
                              subtitle:
                                  l.allowSeedingSubtitle,
                              value: settings.seedingEnabled,
                              onChanged: notifier.setSeedingEnabled,
                            ),
                            const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            _SettingDropdownRow<int>(
                              label: l.downloadSpeedLimit,
                              subtitle: l.downloadSpeedLimitSubtitle,
                              value: const [0, 2048, 5120, 10240, 25600]
                                      .contains(settings.downloadLimitKbps)
                                  ? settings.downloadLimitKbps
                                  : 0,
                              options: const [0, 2048, 5120, 10240, 25600],
                              itemLabel: (k) =>
                                  k == 0 ? l.unlimited : '${(k / 1024).toStringAsFixed(0)} MB/s',
                              onChanged: (v) {
                                if (v != null) notifier.setDownloadLimitKbps(v);
                              },
                            ),
                            const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            _SettingDropdownRow<int>(
                              label: l.uploadSpeedLimit,
                              subtitle: l.uploadSpeedLimitSubtitle,
                              value: const [0, 256, 512, 1024, 5120]
                                      .contains(settings.uploadLimitKbps)
                                  ? settings.uploadLimitKbps
                                  : 0,
                              options: const [0, 256, 512, 1024, 5120],
                              itemLabel: (k) => k == 0
                                  ? l.unlimited
                                  : k >= 1024
                                      ? '${(k / 1024).toStringAsFixed(0)} MB/s'
                                      : '$k KB/s',
                              onChanged: (v) {
                                if (v != null) notifier.setUploadLimitKbps(v);
                              },
                            ),
                            const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            _KillSwitchRow(
                              selected: settings.killSwitchInterface,
                              onChanged: notifier.setKillSwitchInterface,
                            ),
                          ],
                        ),
                        const SizedBox(height: 28),
                        _GroupHeader(title: l.settingsStorage),
                        _SettingsContainer(
                          children: [
                            _SettingToggleRow(
                              label: l.keepDownloadedFiles,
                              subtitle:
                                  l.keepDownloadedFilesSubtitle,
                              value: settings.keepCacheAfterPlayback,
                              onChanged: notifier.setKeepCache,
                            ),
                            if (desktop) const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            if (desktop) Padding(
                              padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 14),
                              child: Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  Text(
                                    l.customCacheDir,
                                    style: TextStyle(
                                      color: PhoenixColors.textPrimary,
                                      fontSize: PhoenixType.body,
                                      fontWeight: FontWeight.w500,
                                    ),
                                  ),
                                  const SizedBox(height: 3),
                                  Text(
                                    l.customCacheDirSubtitle,
                                    style: TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                                  ),
                                  const SizedBox(height: 10),
                                  Row(
                                    crossAxisAlignment: CrossAxisAlignment.center,
                                    children: [
                                      Expanded(
                                        child: PhoenixTextField(
                                          controller: _cacheDirCtrl,
                                          hintText: l.customCacheDirHint,
                                          fontSize: PhoenixType.small,
                                          fillColor: const Color(0x88070709),
                                          borderColor: PhoenixColors.borderSubtle,
                                          focusedBorderColor: PhoenixColors.borderStrong,
                                        ),
                                      ),
                                      const SizedBox(width: 8),
                                      OutlinedButton(
                                        onPressed: () => _browseCacheDir(notifier),
                                        style: phoenixOutlinedButtonStyle(),
                                        child: Text(l.browse),
                                      ),
                                      const SizedBox(width: 6),
                                      OutlinedButton(
                                        onPressed: () {
                                          notifier.setCustomCacheDir(_cacheDirCtrl.text);
                                          setState(
                                            () => _cacheDirNotice =
                                                l.cacheDirSaved,
                                          );
                                        },
                                        style: phoenixOutlinedButtonStyle(),
                                        child: Text(l.save),
                                      ),
                                      if (settings.customCacheDir != null) ...[
                                        const SizedBox(width: 6),
                                        TextButton(
                                          style: phoenixTextButtonStyle(
                                            foregroundColor: PhoenixColors.textMuted,
                                          ),
                                          onPressed: () {
                                            _cacheDirCtrl.clear();
                                            notifier.setCustomCacheDir(null);
                                            setState(
                                              () => _cacheDirNotice =
                                                  l.cacheDirReset,
                                            );
                                          },
                                          child: Text(l.reset),
                                        ),
                                      ],
                                    ],
                                  ),
                                  if (_cacheDirNotice != null) ...[
                                    const SizedBox(height: 5),
                                    Text(
                                      _cacheDirNotice!,
                                      style: const TextStyle(
                                        color: PhoenixColors.accent,
                                        fontSize: PhoenixType.caption,
                                      ),
                                    ),
                                  ],
                                ],
                              ),
                            ),
                            const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            Padding(
                              padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 14),
                              child: Row(
                                children: [
                                  Expanded(
                                    child: Column(
                                      crossAxisAlignment: CrossAxisAlignment.start,
                                      children: [
                                        Text(
                                          l.torrentCache,
                                          style: TextStyle(
                                            color: PhoenixColors.textPrimary,
                                            fontSize: PhoenixType.body,
                                            fontWeight: FontWeight.w500,
                                          ),
                                        ),
                                        const SizedBox(height: 3),
                                        cacheStats.when(
                                          loading: () => Text(
                                            l.calculatingDiskUsage,
                                            style: TextStyle(
                                                color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                                          ),
                                          error: (_, _) => Text(
                                            l.statusUnavailable,
                                            style: TextStyle(
                                                color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                                          ),
                                          data: (stats) => Text(
                                            '${formatBytes(stats.sizeBytes.toDouble())}  ·  ${stats.path}',
                                            maxLines: 1,
                                            overflow: TextOverflow.ellipsis,
                                            style: const TextStyle(
                                              color: PhoenixColors.textMuted,
                                              fontSize: PhoenixType.small,
                                              fontFeatures: [FontFeature.tabularFigures()],
                                            ),
                                          ),
                                        ),
                                        if (_clearNotice != null) ...[
                                          const SizedBox(height: 4),
                                          Text(
                                            _clearNotice!,
                                            style: const TextStyle(
                                              color: PhoenixColors.accent,
                                              fontSize: PhoenixType.caption,
                                              fontWeight: FontWeight.w500,
                                            ),
                                          ),
                                        ],
                                      ],
                                    ),
                                  ),
                                  const SizedBox(width: 16),
                                  if (desktop) ...[
                                  OutlinedButton.icon(
                                    onPressed: () {
                                      try {
                                        rust_app.openCacheDir();
                                      } catch (e) {
                                        if (mounted) {
                                          setState(() => _clearNotice = l.couldNotOpenFolder('$e'));
                                        }
                                      }
                                    },
                                    icon: const Icon(Icons.folder_open_rounded, size: 15),
                                    label: Text(l.openFolder),
                                    style: phoenixOutlinedButtonStyle(),
                                  ),
                                  const SizedBox(width: 8),
                                  ],
                                  OutlinedButton(
                                    onPressed: _clearing ? null : _clearCache,
                                    style: phoenixOutlinedButtonStyle(),
                                    child: Text(_clearing ? l.clearing : l.clearCache),
                                  ),
                                ],
                              ),
                            ),
                          ],
                        ),
                        const SizedBox(height: 28),
                        _GroupHeader(title: l.settingsUpdates),
                        _SettingsContainer(
                          children: [
                            _SettingToggleRow(
                              label: l.checkForUpdates,
                              subtitle: l.checkForUpdatesSubtitle,
                              value: settings.checkForUpdates,
                              onChanged: notifier.setCheckForUpdates,
                            ),
                            const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            const UpdateStatusRow(),
                          ],
                        ),
                        const SizedBox(height: 28),
                        _GroupHeader(title: desktop ? l.settingsEngineShortcuts : l.settingsEngine),
                        _SettingsContainer(
                          children: [
                            Padding(
                              padding: EdgeInsets.all(18),
                              child: Text(
                                l.engineDescription,
                                style: TextStyle(
                                  color: PhoenixColors.textSecondary,
                                  fontSize: PhoenixType.body,
                                  height: 1.55,
                                ),
                              ),
                            ),
                            if (desktop) const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            if (desktop) Padding(
                              padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 13),
                              child: Row(
                                children: [
                                  Expanded(
                                    child: Column(
                                      crossAxisAlignment: CrossAxisAlignment.start,
                                      children: [
                                        Text(
                                          l.shortcutsTitle,
                                          style: TextStyle(
                                            color: PhoenixColors.textPrimary,
                                            fontSize: PhoenixType.body,
                                            fontWeight: FontWeight.w500,
                                          ),
                                        ),
                                        SizedBox(height: 2),
                                        Text(
                                          l.shortcutsSubtitle,
                                          style: TextStyle(
                                            color: PhoenixColors.textMuted,
                                            fontSize: PhoenixType.small,
                                          ),
                                        ),
                                      ],
                                    ),
                                  ),
                                  const SizedBox(width: 16),
                                  OutlinedButton.icon(
                                    onPressed: () =>
                                        unawaited(showKeyboardShortcutsDialog(context)),
                                    icon: const Icon(Icons.keyboard_alt_outlined, size: 15),
                                    label: Text(l.viewShortcuts),
                                    style: phoenixOutlinedButtonStyle(),
                                  ),
                                ],
                              ),
                            ),
                          ],
                        ),
                      ],
                    ),
                  ),
                ),
              ),
            ),
              ],
            ),
            if (!desktop)
              const Positioned(left: 0, right: 0, bottom: 0, child: MobileAndroidNavScrim()),
          ],
        ),
      ),
    );
  }
}

/// VPN kill switch: pick the VPN's network interface; shows whether it is up.
class _KillSwitchRow extends StatefulWidget {
  const _KillSwitchRow({required this.selected, required this.onChanged});

  final String? selected;
  final ValueChanged<String?> onChanged;

  @override
  State<_KillSwitchRow> createState() => _KillSwitchRowState();
}

class _KillSwitchRowState extends State<_KillSwitchRow> {
  List<NetInterfaceItem> _ifaces = const [];
  bool _tripped = false;
  Timer? _timer;

  @override
  void initState() {
    super.initState();
    _refresh();
    _timer = Timer.periodic(const Duration(seconds: 2), (_) => _refresh());
  }

  @override
  void dispose() {
    _timer?.cancel();
    super.dispose();
  }

  void _refresh() {
    try {
      final ifaces = stream_api.listNetworkInterfaces();
      final tripped = stream_api.killSwitchStatus().tripped;
      if (mounted) {
        setState(() {
          _ifaces = ifaces;
          _tripped = tripped;
        });
      }
    } catch (_) {}
  }

  NetInterfaceItem? _find(String name) {
    for (final i in _ifaces) {
      if (i.name.toLowerCase() == name.toLowerCase()) return i;
    }
    return null;
  }

  @override
  Widget build(BuildContext context) {
    final selected = widget.selected;
    final options = <String>['', ..._ifaces.map((i) => i.name)];
    if (selected != null && _find(selected) == null) options.add(selected);
    final current = selected != null && options.contains(selected) ? selected : '';
    final watched = selected == null ? null : _find(selected);
    final up = watched != null && watched.isUp && watched.addresses.isNotEmpty;
    final l = context.l10n;
    final String subtitle;
    if (selected == null) {
      subtitle = l.killSwitchHint;
    } else if (_tripped || !up) {
      subtitle = l.killSwitchDown(selected);
    } else {
      subtitle = l.killSwitchWatching(selected, watched.addresses.first);
    }
    String label(String name) {
      if (name.isEmpty) return l.off;
      final i = _find(name);
      if (i == null) return l.interfaceNotConnected(name);
      if (!i.isUp || i.addresses.isEmpty) return l.interfaceDown(name);
      return '$name (${i.addresses.first})';
    }

    return _SettingDropdownRow<String>(
      label: l.killSwitch,
      subtitle: subtitle,
      value: current,
      options: options,
      itemLabel: label,
      onChanged: (v) {
        widget.onChanged(v == null || v.isEmpty ? null : v);
        Future<void>.delayed(const Duration(milliseconds: 1200), _refresh);
      },
    );
  }
}

class _GroupHeader extends StatelessWidget {
  const _GroupHeader({required this.title});

  final String title;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.only(left: 2, bottom: 10),
      child: Text(
        title.toUpperCase(),
        style: const TextStyle(
          color: PhoenixColors.textMuted,
          fontSize: PhoenixType.caption,
          fontWeight: FontWeight.w600,
          letterSpacing: 1.2,
        ),
      ),
    );
  }
}

class _SettingsContainer extends StatelessWidget {
  const _SettingsContainer({required this.children});

  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    return Container(
      decoration: BoxDecoration(
        color: PhoenixColors.bgElevated,
        borderRadius: BorderRadius.circular(PhoenixRadius.lg),
        border: Border.all(color: PhoenixColors.borderSubtle),
      ),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: children,
      ),
    );
  }
}

class _SettingDropdownRow<T> extends StatelessWidget {
  const _SettingDropdownRow({
    required this.label,
    required this.subtitle,
    required this.value,
    required this.options,
    required this.itemLabel,
    required this.onChanged,
  });

  final String label;
  final String subtitle;
  final T value;
  final List<T> options;
  final String Function(T) itemLabel;
  final ValueChanged<T?> onChanged;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 14),
      child: Row(
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  label,
                  style: const TextStyle(
                    color: PhoenixColors.textPrimary,
                    fontSize: PhoenixType.body,
                    fontWeight: FontWeight.w500,
                  ),
                ),
                const SizedBox(height: 2),
                Text(
                  subtitle,
                  style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                ),
              ],
            ),
          ),
          const SizedBox(width: 16),
          // Fixed width so every dropdown's edges line up down the page;
          // long labels ellipsize instead of widening one row.
          Container(
            width: PhoenixMetrics.settingsDropdownWidth,
            height: PhoenixMetrics.controlHeight,
            padding: const EdgeInsets.only(left: 11, right: 8),
            decoration: BoxDecoration(
              color: PhoenixColors.surfaceControl,
              borderRadius: BorderRadius.circular(PhoenixMetrics.controlRadius),
              border: Border.all(color: PhoenixColors.borderSubtle),
            ),
            child: DropdownButtonHideUnderline(
              child: DropdownButton<T>(
                value: value,
                isExpanded: true,
                icon: const Icon(
                  Icons.keyboard_arrow_down_rounded,
                  size: 16,
                  color: PhoenixColors.textMuted,
                ),
                dropdownColor: PhoenixColors.bgPopover,
                borderRadius: BorderRadius.circular(PhoenixRadius.md),
                style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.small),
                items: [
                  for (final o in options)
                    DropdownMenuItem(
                      value: o,
                      child: Text(itemLabel(o), maxLines: 1, overflow: TextOverflow.ellipsis),
                    ),
                ],
                onChanged: onChanged,
              ),
            ),
          ),
        ],
      ),
    );
  }
}

class _SettingToggleRow extends StatelessWidget {
  const _SettingToggleRow({
    required this.label,
    required this.subtitle,
    required this.value,
    required this.onChanged,
  });

  final String label;
  final String subtitle;
  final bool value;
  final ValueChanged<bool> onChanged;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 12),
      child: Row(
        children: [
          Expanded(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(
                  label,
                  style: const TextStyle(
                    color: PhoenixColors.textPrimary,
                    fontSize: PhoenixType.body,
                    fontWeight: FontWeight.w500,
                  ),
                ),
                const SizedBox(height: 2),
                Text(
                  subtitle,
                  style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                ),
              ],
            ),
          ),
          // Colors come from the theme's `switchTheme` (borderless off state).
          Switch(value: value, onChanged: onChanged),
        ],
      ),
    );
  }
}
