import 'dart:async';

import 'package:file_selector/file_selector.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/accounts/presentation/accounts_section.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/details/presentation/source_picker.dart' show formatBytes;
import '../../features/sources/presentation/sources_section.dart';
import '../../src/rust/api/app.dart' as rust_app;
import '../../src/rust/api/store.dart' as store;
import '../../src/rust/api/stream.dart' as stream_api;
import '../../src/rust/api/types.dart' show NetInterfaceItem;
import '../mobile/mobile_widgets.dart' show MobileAndroidNavScrim;
import '../theme/phoenix_theme.dart';
import 'desktop_shortcuts_dialog.dart';
import 'window_chrome.dart';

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

const _subtitleColorOptions = <(String, String)>[
  ('#FFFFFF', 'White'),
  ('#F5D76E', 'Warm Yellow'),
  ('#7CE0FF', 'Soft Cyan'),
  ('#D0D5DF', 'Light Grey'),
];

const _subtitleBgOptions = <(String, String)>[
  ('outline', 'Crisp Outline'),
  ('box', 'Opaque Box'),
  ('none', 'Minimal Shadow'),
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
    try {
      final initial = _cacheDirCtrl.text.trim();
      final picked = await getDirectoryPath(
        initialDirectory: initial.isEmpty ? null : initial,
        confirmButtonText: 'Select Cache Folder',
      );
      if (picked == null || picked.trim().isEmpty || !mounted) return;
      _cacheDirCtrl.text = picked.trim();
      notifier.setCustomCacheDir(picked.trim());
      setState(() => _cacheDirNotice = 'Saved — restart app to switch cache folder');
    } catch (e) {
      if (mounted) setState(() => _cacheDirNotice = 'Could not open folder picker: $e');
    }
  }

  Future<void> _clearCache() async {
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
              ? 'Cleared ${formatBytes(freed.toDouble())}'
              : 'Cache is already empty';
        });
      }
    } catch (e) {
      if (mounted) setState(() => _clearNotice = 'Failed to clear cache: $e');
    } finally {
      if (mounted) setState(() => _clearing = false);
    }
  }

  @override
  Widget build(BuildContext context) {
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
                DesktopDetailTopBar(title: 'Settings', onBack: () => context.pop()),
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
                        const _GroupHeader(title: 'Sources & Addons'),
                        const SourcesSettingsSection(),
                        const SizedBox(height: 28),
                        const _GroupHeader(title: 'Accounts'),
                        const AccountsSettingsSection(),
                        const SizedBox(height: 28),
                        const _GroupHeader(title: 'Language'),
                        _SettingsContainer(
                          children: [
                            _SettingDropdownRow<String>(
                              label: 'Default Language',
                              subtitle: 'Preferred metadata and audio language',
                              value: settings.language,
                              options: const ['English', 'Spanish', 'French', 'German', 'Italian'],
                              itemLabel: (v) => v,
                              onChanged: (v) {
                                if (v != null) notifier.setLanguage(v);
                              },
                            ),
                          ],
                        ),
                        const SizedBox(height: 28),
                        const _GroupHeader(title: 'Subtitles'),
                        _SettingsContainer(
                          children: [
                            _SettingDropdownRow<String>(
                              label: 'Default Subtitle Language',
                              subtitle:
                                  'Prefers embedded subtitles, then keyless Stremio mirror, then OpenSubtitles.com as last resort',
                              value: _subtitleLanguageOptions.any(
                                      (o) => o.$1 == (settings.defaultSubtitleLanguage ?? ''))
                                  ? (settings.defaultSubtitleLanguage ?? '')
                                  : '',
                              options: [for (final o in _subtitleLanguageOptions) o.$1],
                              itemLabel: (code) => _subtitleLanguageOptions
                                  .firstWhere((o) => o.$1 == code, orElse: () => ('', 'Off'))
                                  .$2,
                              onChanged: (v) {
                                if (v != null) {
                                  notifier.setDefaultSubtitleLanguage(v.isEmpty ? null : v);
                                }
                              },
                            ),
                            const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            _SettingDropdownRow<int>(
                              label: 'Subtitle Size',
                              subtitle: 'Default text scale inside the player',
                              value: const [75, 100, 125, 150].contains(settings.subtitleScalePct)
                                  ? settings.subtitleScalePct
                                  : 100,
                              options: const [75, 100, 125, 150],
                              itemLabel: (pct) => switch (pct) {
                                75 => 'Small (75%)',
                                125 => 'Large (125%)',
                                150 => 'Extra Large (150%)',
                                _ => 'Medium (100%)',
                              },
                              onChanged: (v) {
                                if (v != null) notifier.setSubtitleScalePct(v);
                              },
                            ),
                            const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            _SettingDropdownRow<String>(
                              label: 'Subtitle Color',
                              subtitle: 'Foreground text color for rendered subtitles',
                              value: _subtitleColorOptions
                                      .any((o) => o.$1 == settings.subtitleColor)
                                  ? settings.subtitleColor
                                  : '#FFFFFF',
                              options: [for (final o in _subtitleColorOptions) o.$1],
                              itemLabel: (hex) => _subtitleColorOptions
                                  .firstWhere((o) => o.$1 == hex, orElse: () => ('#FFFFFF', 'White'))
                                  .$2,
                              onChanged: (v) {
                                if (v != null) notifier.setSubtitleColor(v);
                              },
                            ),
                            const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            _SettingDropdownRow<String>(
                              label: 'Subtitle Style',
                              subtitle: 'Outline or dark backdrop behind subtitle text',
                              value: _subtitleBgOptions
                                      .any((o) => o.$1 == settings.subtitleBackground)
                                  ? settings.subtitleBackground
                                  : 'outline',
                              options: [for (final o in _subtitleBgOptions) o.$1],
                              itemLabel: (id) => _subtitleBgOptions
                                  .firstWhere(
                                    (o) => o.$1 == id,
                                    orElse: () => ('outline', 'Crisp Outline'),
                                  )
                                  .$2,
                              onChanged: (v) {
                                if (v != null) notifier.setSubtitleBackground(v);
                              },
                            ),
                          ],
                        ),
                        const SizedBox(height: 28),
                        const _GroupHeader(title: 'Playback'),
                        _SettingsContainer(
                          children: [
                            _SettingDropdownRow<int>(
                              label: 'Preferred quality',
                              subtitle:
                                  'Sources open filtered to this quality (or the closest lower one); Watch Now never auto-picks above it',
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
                                label: 'Start in fullscreen',
                                subtitle: 'Enter fullscreen automatically when playback begins',
                                value: settings.startFullscreen,
                                onChanged: notifier.setStartFullscreen,
                              ),
                            ],
                            const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            _SettingToggleRow(
                              label: 'Download next episode in advance',
                              subtitle:
                                  "Once an episode is fully downloaded, start downloading the next one so it's ready when you press Play next",
                              value: settings.downloadNextEpisode,
                              onChanged: notifier.setDownloadNextEpisode,
                            ),
                            const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            _SettingToggleRow(
                              label: 'Audio passthrough (HDMI / Optical)',
                              subtitle:
                                  'Send raw AC3 / E-AC3 / DTS / TrueHD bitstreams to an external surround receiver',
                              value: settings.audioPassthrough,
                              onChanged: notifier.setAudioPassthrough,
                            ),
                            const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            _SettingToggleRow(
                              label: 'Compatibility video mode',
                              subtitle: desktop
                                  ? 'Use if a video shows black, frozen or wrong colors. Renders on the CPU, max 1080p. Applies to the next video.'
                                  : "Use if a video stays black. The phone's video decoder draws it directly; subtitles aren't shown in this mode. Applies to the next video.",
                              value: settings.softwareVideoRendering,
                              onChanged: notifier.setSoftwareVideoRendering,
                            ),
                          ],
                        ),
                        const SizedBox(height: 28),
                        const _GroupHeader(title: 'Bandwidth & Seeding'),
                        _SettingsContainer(
                          children: [
                            _SettingToggleRow(
                              label: 'Allow seeding while streaming',
                              subtitle:
                                  'Share downloaded pieces with peers (turn off to cap upload to minimal handshake traffic)',
                              value: settings.seedingEnabled,
                              onChanged: notifier.setSeedingEnabled,
                            ),
                            const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            _SettingDropdownRow<int>(
                              label: 'Download Speed Limit',
                              subtitle: 'Applied immediately to the active torrent session',
                              value: const [0, 2048, 5120, 10240, 25600]
                                      .contains(settings.downloadLimitKbps)
                                  ? settings.downloadLimitKbps
                                  : 0,
                              options: const [0, 2048, 5120, 10240, 25600],
                              itemLabel: (k) =>
                                  k == 0 ? 'Unlimited' : '${(k / 1024).toStringAsFixed(0)} MB/s',
                              onChanged: (v) {
                                if (v != null) notifier.setDownloadLimitKbps(v);
                              },
                            ),
                            const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            _SettingDropdownRow<int>(
                              label: 'Upload Speed Limit',
                              subtitle: 'Maximum upload bandwidth when seeding is enabled',
                              value: const [0, 256, 512, 1024, 5120]
                                      .contains(settings.uploadLimitKbps)
                                  ? settings.uploadLimitKbps
                                  : 0,
                              options: const [0, 256, 512, 1024, 5120],
                              itemLabel: (k) => k == 0
                                  ? 'Unlimited'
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
                        const _GroupHeader(title: 'Storage & Cache'),
                        _SettingsContainer(
                          children: [
                            _SettingToggleRow(
                              label: 'Keep downloaded files after playback',
                              subtitle:
                                  'Off: deletes video files on exit to save disk space (per-torrent Resume timestamps are still remembered and seek straight there on replay). On: keeps pieces cached on disk for instant resume of that torrent.',
                              value: settings.keepCacheAfterPlayback,
                              onChanged: notifier.setKeepCache,
                            ),
                            if (desktop) const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            if (desktop) Padding(
                              padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 14),
                              child: Column(
                                crossAxisAlignment: CrossAxisAlignment.start,
                                children: [
                                  const Text(
                                    'Custom Cache Directory',
                                    style: TextStyle(
                                      color: PhoenixColors.textPrimary,
                                      fontSize: 13.5,
                                      fontWeight: FontWeight.w500,
                                    ),
                                  ),
                                  const SizedBox(height: 3),
                                  const Text(
                                    'Leave empty for default cache folder (takes effect on next restart)',
                                    style: TextStyle(color: PhoenixColors.textMuted, fontSize: 12),
                                  ),
                                  const SizedBox(height: 10),
                                  Row(
                                    crossAxisAlignment: CrossAxisAlignment.center,
                                    children: [
                                      Expanded(
                                        child: PhoenixTextField(
                                          controller: _cacheDirCtrl,
                                          hintText: 'Default app cache directory',
                                          fontSize: 12.5,
                                          fillColor: const Color(0x88070709),
                                          borderColor: PhoenixColors.borderSubtle,
                                          focusedBorderColor: PhoenixColors.borderStrong,
                                        ),
                                      ),
                                      const SizedBox(width: 8),
                                      OutlinedButton(
                                        onPressed: () => _browseCacheDir(notifier),
                                        style: phoenixOutlinedButtonStyle(),
                                        child: const Text('Browse…'),
                                      ),
                                      const SizedBox(width: 6),
                                      OutlinedButton(
                                        onPressed: () {
                                          notifier.setCustomCacheDir(_cacheDirCtrl.text);
                                          setState(
                                            () => _cacheDirNotice =
                                                'Saved — restart app to switch cache folder',
                                          );
                                        },
                                        style: phoenixOutlinedButtonStyle(),
                                        child: const Text('Save'),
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
                                                  'Reset to default — restart to apply',
                                            );
                                          },
                                          child: const Text('Reset'),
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
                                        fontSize: 11.5,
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
                                        const Text(
                                          'Torrent Cache',
                                          style: TextStyle(
                                            color: PhoenixColors.textPrimary,
                                            fontSize: 13.5,
                                            fontWeight: FontWeight.w500,
                                          ),
                                        ),
                                        const SizedBox(height: 3),
                                        cacheStats.when(
                                          loading: () => const Text(
                                            'Calculating disk usage…',
                                            style: TextStyle(
                                                color: PhoenixColors.textMuted, fontSize: 12),
                                          ),
                                          error: (_, _) => const Text(
                                            'Unavailable',
                                            style: TextStyle(
                                                color: PhoenixColors.textMuted, fontSize: 12),
                                          ),
                                          data: (stats) => Text(
                                            '${formatBytes(stats.sizeBytes.toDouble())}  ·  ${stats.path}',
                                            maxLines: 1,
                                            overflow: TextOverflow.ellipsis,
                                            style: const TextStyle(
                                              color: PhoenixColors.textMuted,
                                              fontSize: 12,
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
                                              fontSize: 11.5,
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
                                          setState(() => _clearNotice = 'Could not open folder: $e');
                                        }
                                      }
                                    },
                                    icon: const Icon(Icons.folder_open_rounded, size: 15),
                                    label: const Text('Open Folder'),
                                    style: phoenixOutlinedButtonStyle(),
                                  ),
                                  const SizedBox(width: 8),
                                  ],
                                  OutlinedButton(
                                    onPressed: _clearing ? null : _clearCache,
                                    style: phoenixOutlinedButtonStyle(),
                                    child: Text(_clearing ? 'Clearing…' : 'Clear Cache'),
                                  ),
                                ],
                              ),
                            ),
                          ],
                        ),
                        const SizedBox(height: 28),
                        _GroupHeader(title: desktop ? 'Engine & Shortcuts' : 'Engine'),
                        _SettingsContainer(
                          children: [
                            const Padding(
                              padding: EdgeInsets.all(18),
                              child: Text(
                                'Phoenix Player streams through a native Rust BitTorrent '
                                'engine (librqbit) over local HTTP directly into libmpv (media_kit) '
                                'for full HEVC, 10-bit HDR, MKV, AC3/DTS, and embedded subtitle '
                                'support with instant seeking.',
                                style: TextStyle(
                                  color: PhoenixColors.textSecondary,
                                  fontSize: 13,
                                  height: 1.55,
                                ),
                              ),
                            ),
                            if (desktop) const Divider(height: 1, color: PhoenixColors.borderSubtle),
                            if (desktop) Padding(
                              padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 13),
                              child: Row(
                                children: [
                                  const Expanded(
                                    child: Column(
                                      crossAxisAlignment: CrossAxisAlignment.start,
                                      children: [
                                        Text(
                                          'Keyboard & Mouse Shortcuts',
                                          style: TextStyle(
                                            color: PhoenixColors.textPrimary,
                                            fontSize: 13.5,
                                            fontWeight: FontWeight.w500,
                                          ),
                                        ),
                                        SizedBox(height: 2),
                                        Text(
                                          'Press ? anywhere in the app to view navigation, player, and subtitle keys',
                                          style: TextStyle(
                                            color: PhoenixColors.textMuted,
                                            fontSize: 12,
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
                                    label: const Text('View Shortcuts'),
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
    final String subtitle;
    if (selected == null) {
      subtitle = "Pick your VPN's network adapter: if it drops, every torrent pauses "
          "until it's back. Doesn't force traffic through the VPN.";
    } else if (_tripped || !up) {
      subtitle = '$selected is down: all torrents are paused until it reconnects';
    } else {
      subtitle = 'Watching $selected (${watched.addresses.first}): torrents run while it is up';
    }
    String label(String name) {
      if (name.isEmpty) return 'Off';
      final i = _find(name);
      if (i == null) return '$name (not connected)';
      if (!i.isUp || i.addresses.isEmpty) return '$name (down)';
      return '$name (${i.addresses.first})';
    }

    return _SettingDropdownRow<String>(
      label: 'VPN kill switch',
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
          fontSize: 11,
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
        borderRadius: BorderRadius.circular(11),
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
                    fontSize: 13.5,
                    fontWeight: FontWeight.w500,
                  ),
                ),
                const SizedBox(height: 2),
                Text(
                  subtitle,
                  style: const TextStyle(color: PhoenixColors.textMuted, fontSize: 12),
                ),
              ],
            ),
          ),
          const SizedBox(width: 16),
          Container(
            height: PhoenixMetrics.controlHeight,
            padding: const EdgeInsets.symmetric(horizontal: 11),
            decoration: BoxDecoration(
              color: const Color(0x12FFFFFF),
              borderRadius: BorderRadius.circular(PhoenixMetrics.controlRadius),
              border: Border.all(color: PhoenixColors.borderSubtle),
            ),
            child: DropdownButtonHideUnderline(
              child: DropdownButton<T>(
                value: value,
                dropdownColor: const Color(0xFF14151B),
                style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: 12.5),
                items: [
                  for (final o in options)
                    DropdownMenuItem(value: o, child: Text(itemLabel(o))),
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
                    fontSize: 13.5,
                    fontWeight: FontWeight.w500,
                  ),
                ),
                const SizedBox(height: 2),
                Text(
                  subtitle,
                  style: const TextStyle(color: PhoenixColors.textMuted, fontSize: 12),
                ),
              ],
            ),
          ),
          Switch(
            value: value,
            activeTrackColor: PhoenixColors.accent,
            activeThumbColor: PhoenixColors.accentOn,
            onChanged: onChanged,
          ),
        ],
      ),
    );
  }
}
