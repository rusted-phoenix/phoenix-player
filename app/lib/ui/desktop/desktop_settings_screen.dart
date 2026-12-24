import 'dart:async';

import 'package:file_selector/file_selector.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/pick_activity.dart';
import '../../features/accounts/presentation/accounts_section.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/details/presentation/source_picker.dart' show formatBytes;
import '../../features/player/application/storage_space.dart';
import '../../features/player/presentation/subtitle_preview.dart';
import '../../features/recommendations/application/recommendation_editor.dart'
    show recEditorApplyingProvider, recEditorDirtyProvider, recommendationEditorProvider;
import '../../features/recommendations/presentation/recommendations_section.dart';
import '../../features/sources/presentation/sources_section.dart';
import '../../features/update/application/update_providers.dart';
import '../../features/update/presentation/update_status_row.dart';
import '../../src/rust/api/app.dart' as rust_app;
import '../../src/rust/api/discover.dart' as discover_api;
import '../../src/rust/api/store.dart' as store;
import '../../src/rust/api/stream.dart' as stream_api;
import '../../src/rust/api/types.dart' show NetInterfaceItem;
import '../mobile/mobile_platform.dart' show openExternalLink;
import '../mobile/mobile_widgets.dart' show MobileAndroidNavScrim;
import '../mobile/mobile_settings_sections.dart';
import '../theme/phoenix_focus.dart';
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_menu.dart';
import '../theme/phoenix_theme.dart';
import 'window_chrome.dart';
import '../../l10n/l10n.dart';
import '../../features/diagnostics/application/error_report.dart';
import '../../features/diagnostics/presentation/phoenix_error_text.dart';
import '../../features/diagnostics/presentation/error_log_panel.dart';

/// Subtitle languages offered in Settings: (code, English name); '' = off.
const subtitleLanguageOptions = <(String, String)>[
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

/// Subtitle colours offered in Settings: (hex, label).
List<(String, String)> subtitleColorOptions(AppLocalizations l) => [
      ('#FFFFFF', l.colorWhite),
      ('#F5D76E', l.colorWarmYellow),
      ('#7CE0FF', l.colorSoftCyan),
      ('#D0D5DF', l.colorLightGrey),
    ];

/// Subtitle styles offered in Settings: (id, label).
List<(String, String)> subtitleBgOptions(AppLocalizations l) => [
      ('outline', l.subtitleStyleOutline),
      ('box', l.subtitleStyleBox),
      ('none', l.subtitleStyleShadow),
    ];

/// Minimalist Cinema Noir Settings screen backed by `phoenix-store` persistence
/// and real torrent cache inspection & cleanup.
class DesktopSettingsScreen extends ConsumerStatefulWidget {
  const DesktopSettingsScreen({
    super.key,
    this.clearCacheAction,
    this.resetRecommendationsAction,
    this.openSources = false,
  });

  /// Open on Sources & addons (where the metadata source is chosen).
  final bool openSources;

  /// Optional override for clearing torrent cache (used in widget tests).
  final Future<int> Function()? clearCacheAction;

  /// Optional override for resetting recommendations (used in widget tests).
  final Future<void> Function()? resetRecommendationsAction;

  @override
  ConsumerState<DesktopSettingsScreen> createState() => _DesktopSettingsScreenState();
}

class _DesktopSettingsScreenState extends ConsumerState<DesktopSettingsScreen> {
  final _scroll = ScrollController();

  /// Desktop: the one section shown on the right (the list on the left picks it).
  int _activeSection = 0;
  bool _openedSources = false;
  final _cacheDirCtrl = TextEditingController();
  bool _cacheDirSynced = false;
  bool _clearing = false;
  String? _clearNotice;
  bool _clearNoticeIsError = false;
  bool _resettingRecs = false;
  String? _resetRecsNotice;
  bool _resetRecsNoticeIsError = false;
  String? _cacheDirNotice;
  bool _cacheDirNoticeIsError = false;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) ref.invalidate(cacheStatsProvider);
    });
  }

  @override
  void dispose() {
    _scroll.dispose();
    _cacheDirCtrl.dispose();
    super.dispose();
  }

  bool get _recDraftDirty => ref.read(recEditorDirtyProvider);
  bool get _recApplying => ref.read(recEditorApplyingProvider);

  /// Shows section [i] (desktop two-pane layout), asking before discarding an
  /// unsaved Recommendations draft and blocking switches during Apply.
  Future<void> _select(int i) async {
    if (i == _activeSection || _recApplying) return;
    if (_recDraftDirty) {
      final discard = await confirmDiscardRecommendationDraft(context);
      if (!discard || !mounted) return;
      ref.read(recommendationEditorProvider.notifier).discard();
    }
    setState(() => _activeSection = i);
    if (_scroll.hasClients) _scroll.jumpTo(0);
  }

  Future<void> _handleBack() async {
    if (_recApplying) return;
    if (_recDraftDirty) {
      final discard = await confirmDiscardRecommendationDraft(context);
      if (!discard || !mounted) return;
      ref.read(recommendationEditorProvider.notifier).discard();
    }
    if (mounted) context.pop();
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
      setState(() {
        _cacheDirNotice = l.cacheDirSaved;
        _cacheDirNoticeIsError = false;
      });
    } catch (e) {
      if (mounted) {
        setState(() {
          _cacheDirNotice = reportError('settings.folder', e, describe: l.couldNotOpenFolderPicker, notify: false);
          _cacheDirNoticeIsError = true;
        });
      }
    }
  }

  /// Asks before deleting downloaded video: it can't be undone and a large
  /// cache takes long to download again.
  Future<bool> _confirmClearCache() async {
    final l = context.l10n;
    final size = ref.read(cacheStatsProvider).value?.sizeBytes;
    final ok = await showDialog<bool>(
      context: context,
      builder: (ctx) => PhoenixGlassAlert(
        title: Text(
          l.clearCacheConfirmTitle,
          style: const TextStyle(
            color: PhoenixColors.textPrimary,
            fontSize: PhoenixType.lead,
            fontWeight: FontWeight.w600,
          ),
        ),
        content: Text(
          size != null && size > 0
              ? l.clearCacheConfirmBody(formatBytes(size.toDouble()))
              : l.clearCacheConfirmBodyUnknown,
          style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body, height: 1.45),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            style: phoenixTextButtonStyle(),
            child: Text(l.cancel),
          ),
          FilledButton(
            onPressed: () => Navigator.of(ctx).pop(true),
            style: phoenixAccentButtonStyle().copyWith(
              backgroundColor: const WidgetStatePropertyAll(PhoenixColors.badRed),
            ),
            child: Text(l.clearCache),
          ),
        ],
      ),
    );
    return ok ?? false;
  }

  Future<void> _clearCache() async {
    final l = context.l10n;
    if (!await _confirmClearCache() || !mounted) return;
    setState(() {
      _clearing = true;
      _clearNotice = null;
      _clearNoticeIsError = false;
    });
    try {
      final freed = await (widget.clearCacheAction ?? store.clearTorrentCache)();
      ref.invalidate(cacheStatsProvider);
      ref.invalidate(cachedTorrentHashesProvider);
      if (mounted) {
        setState(() {
          _clearNoticeIsError = false;
          _clearNotice = freed > 0
              ? l.cacheCleared(formatBytes(freed.toDouble()))
              : l.cacheAlreadyEmpty;
        });
      }
    } catch (e) {
      if (mounted) {
        setState(() {
          _clearNotice = reportError('settings.clear_cache', e, describe: l.clearCacheFailed, notify: false);
          _clearNoticeIsError = true;
        });
      }
    } finally {
      if (mounted) setState(() => _clearing = false);
    }
  }

  /// Confirms before zeroing learned recommendation history.
  Future<bool> _confirmResetRecommendations() async {
    final l = context.l10n;
    final ok = await showDialog<bool>(
      context: context,
      builder: (ctx) => PhoenixGlassAlert(
        title: Text(
          l.resetRecommendationsConfirmTitle,
          style: const TextStyle(
            color: PhoenixColors.textPrimary,
            fontSize: PhoenixType.lead,
            fontWeight: FontWeight.w600,
          ),
        ),
        content: Text(
          l.resetRecommendationsConfirmBody,
          style: const TextStyle(
            color: PhoenixColors.textSecondary,
            fontSize: PhoenixType.body,
            height: 1.45,
          ),
        ),
        actions: [
          TextButton(
            onPressed: () => Navigator.of(ctx).pop(false),
            style: phoenixTextButtonStyle(),
            child: Text(l.cancel),
          ),
          FilledButton(
            onPressed: () => Navigator.of(ctx).pop(true),
            style: phoenixAccentButtonStyle().copyWith(
              backgroundColor: const WidgetStatePropertyAll(PhoenixColors.badRed),
            ),
            child: Text(l.reset),
          ),
        ],
      ),
    );
    return ok ?? false;
  }

  Future<void> _resetRecommendations() async {
    final l = context.l10n;
    if (!await _confirmResetRecommendations() || !mounted) return;
    setState(() {
      _resettingRecs = true;
      _resetRecsNotice = null;
      _resetRecsNoticeIsError = false;
    });
    try {
      if (widget.resetRecommendationsAction != null) {
        await widget.resetRecommendationsAction!();
      } else {
        await pickActivity.discard();
        await discover_api.resetRecommendations();
        await pickActivity.discard();
      }
      if (!mounted) return;
      ref.read(recommendationResetEpochProvider.notifier).bump();
      ref.invalidate(recommendedMoviesProvider);
      ref.invalidate(recommendedShowsProvider);
      if (mounted) {
        setState(() {
          _resetRecsNotice = l.recommendationsResetDone;
          _resetRecsNoticeIsError = false;
        });
      }
    } catch (e) {
      if (mounted) {
        setState(() {
          _resetRecsNotice = reportError('settings.reset', e, describe: l.resetRecommendationsFailed, notify: false);
          _resetRecsNoticeIsError = true;
        });
      }
    } finally {
      if (mounted) setState(() => _resettingRecs = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final settings = ref.watch(settingsProvider);
    final notifier = ref.read(settingsProvider.notifier);
    final cacheStats = ref.watch(cacheStatsProvider);
    final room = ref.watch(storageRoomProvider);
    if (!_cacheDirSynced) {
      _cacheDirSynced = true;
      _cacheDirCtrl.text = settings.customCacheDir ?? '';
    }

    // Phones: no window/fullscreen, folder pickers, file manager or keyboard.
    final desktop = isDesktopHost;
    // TV: the desktop's section list + pane (a remote walks a list better than
    // nested fold-outs); desktop-only settings stay keyed on [desktop].
    final twoPane = desktop || isTvUi;
    final hPad = desktop ? 32.0 : PhoenixMetrics.phoneGutter;
    final bottomPad = 56.0 + MediaQuery.viewPaddingOf(context).bottom;

    // Everyday settings first, setup and maintenance after.
    final sections = <({String title, List<Widget> children})>[
      (
        title: l.settingsPlayback,
        children: [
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
        ],
      ),
      (
        title: l.settingsSubtitles,
        children: [
                SubtitlePreview(
                  hexColor: settings.subtitleColor,
                  scalePct: settings.subtitleScalePct,
                  background: settings.subtitleBackground,
                ),
                const SizedBox(height: 14),
                _SettingsContainer(
                  children: [
                    _SettingDropdownRow<String>(
                      label: l.defaultSubtitleLanguage,
                      subtitle:
                          l.defaultSubtitleLanguageSubtitle,
                      value: subtitleLanguageOptions.any(
                              (o) => o.$1 == (settings.defaultSubtitleLanguage ?? ''))
                          ? (settings.defaultSubtitleLanguage ?? '')
                          : '',
                      options: [for (final o in subtitleLanguageOptions) o.$1],
                      itemLabel: (code) => code.isEmpty
                          ? l.off
                          : languageLabel(
                              l,
                              subtitleLanguageOptions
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
                      value: subtitleColorOptions(l)
                              .any((o) => o.$1 == settings.subtitleColor)
                          ? settings.subtitleColor
                          : '#FFFFFF',
                      options: [for (final o in subtitleColorOptions(l)) o.$1],
                      itemLabel: (hex) => subtitleColorOptions(l)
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
                      value: subtitleBgOptions(l)
                              .any((o) => o.$1 == settings.subtitleBackground)
                          ? settings.subtitleBackground
                          : 'outline',
                      options: [for (final o in subtitleBgOptions(l)) o.$1],
                      itemLabel: (id) => subtitleBgOptions(l)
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
        ],
      ),
      (
        title: l.settingsLanguage,
        children: [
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
        ],
      ),
      (
        title: l.settingsSourcesAddons,
        children: [
                const SourcesSettingsSection(),
        ],
      ),
      (
        title: l.settingsRecommendations,
        children: [
                const RecommendationsSettingsSection(),
        ],
      ),
      (
        title: l.settingsAccounts,
        children: [
                const AccountsSettingsSection(),
        ],
      ),
      (
        title: l.settingsBandwidth,
        children: [
                _SettingsContainer(
                  children: [
                    _SettingToggleRow(
                      label: l.allowSeeding,
                      subtitle:
                          l.allowSeedingSubtitle,
                      value: settings.seedingEnabled,
                      onChanged: notifier.setSeedingEnabled,
                    ),
                    if (settings.seedingEnabled) ...[
                      const Divider(height: 1, color: PhoenixColors.borderSubtle),
                      _SettingToggleRow(
                        label: l.shareDownloads,
                        subtitle: l.shareDownloadsSubtitle,
                        value: settings.shareDownloads,
                        onChanged: notifier.setShareDownloads,
                      ),
                    ],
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
        ],
      ),
      (
        title: l.settingsStorage,
        children: [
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
                            children: [
                              Expanded(
                                child: PhoenixTextField(
                                  controller: _cacheDirCtrl,
                                  hintText: l.customCacheDirHint,
                                  fontSize: PhoenixType.small,
                                  fillColor: const Color(0x88070709),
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
                                    () {
                                      _cacheDirNotice = l.cacheDirSaved;
                                      _cacheDirNoticeIsError = false;
                                    },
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
                                      () {
                                        _cacheDirNotice = l.cacheDirReset;
                                        _cacheDirNoticeIsError = false;
                                      },
                                    );
                                  },
                                  child: Text(l.reset),
                                ),
                              ],
                            ],
                          ),
                          if (_cacheDirNotice != null && _cacheDirNoticeIsError) ...[
                            const SizedBox(height: 5),
                            PhoenixErrorText(_cacheDirNotice!),
                          ] else if (_cacheDirNotice != null) ...[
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
                      child: SettingsActionRow(
                        text: Column(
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
                                [
                                  formatBytes(stats.sizeBytes.toDouble()),
                                  if (room != null) l.storageFree(formatBytes(room.freeBytes.toDouble())),
                                  stats.path,
                                ].join('  ·  '),
                                maxLines: 1,
                                overflow: TextOverflow.ellipsis,
                                style: const TextStyle(
                                  color: PhoenixColors.textMuted,
                                  fontSize: PhoenixType.small,
                                  fontFeatures: [FontFeature.tabularFigures()],
                                ),
                              ),
                            ),
                            if (_clearNotice != null && _clearNoticeIsError) ...[
                              const SizedBox(height: 4),
                              PhoenixErrorText(_clearNotice!),
                            ] else if (_clearNotice != null) ...[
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
                        actions: [
                          if (desktop)
                          OutlinedButton.icon(
                            onPressed: () {
                              try {
                                rust_app.openCacheDir();
                              } catch (e) {
                                if (mounted) {
                                  setState(() {
                                    _clearNotice = reportError('downloads.folder', e, describe: l.couldNotOpenFolder, notify: false);
                                    _clearNoticeIsError = true;
                                  });
                                }
                              }
                            },
                            icon: const Icon(Icons.folder_open_rounded, size: 15),
                            label: Text(l.openFolder),
                            style: phoenixOutlinedButtonStyle(),
                          ),
                          OutlinedButton(
                            onPressed: _clearing ? null : _clearCache,
                            // Destructive: red text, confirmed in a dialog first.
                            style: phoenixOutlinedButtonStyle(foregroundColor: PhoenixColors.badRed),
                            child: Text(_clearing ? l.clearing : l.clearCache),
                          ),
                        ],
                      ),
                    ),
                    const Divider(height: 1, color: PhoenixColors.borderSubtle),
                    Padding(
                      padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 14),
                      child: SettingsActionRow(
                        text: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              l.personalRecommendations,
                              style: const TextStyle(
                                color: PhoenixColors.textPrimary,
                                fontSize: PhoenixType.body,
                                fontWeight: FontWeight.w500,
                              ),
                            ),
                            const SizedBox(height: 3),
                            Text(
                              l.personalRecommendationsSubtitle,
                              style: const TextStyle(
                                color: PhoenixColors.textMuted,
                                fontSize: PhoenixType.small,
                              ),
                            ),
                            if (_resetRecsNotice != null && _resetRecsNoticeIsError) ...[
                              const SizedBox(height: 4),
                              PhoenixErrorText(_resetRecsNotice!),
                            ] else if (_resetRecsNotice != null) ...[
                              const SizedBox(height: 4),
                              Text(
                                _resetRecsNotice!,
                                style: const TextStyle(
                                  color: PhoenixColors.accent,
                                  fontSize: PhoenixType.caption,
                                  fontWeight: FontWeight.w500,
                                ),
                              ),
                            ],
                          ],
                        ),
                        actions: [
                          OutlinedButton(
                            onPressed: _resettingRecs ? null : _resetRecommendations,
                            style: phoenixOutlinedButtonStyle(foregroundColor: PhoenixColors.badRed),
                            child: Text(l.resetRecommendations),
                          ),
                        ],
                      ),
                    ),
                  ],
                ),
        ],
      ),
      (
        title: l.settingsUpdates,
        children: [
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
        ],
      ),
      (
        title: l.settingsAbout,
        children: const [SettingsAboutPane()],
      ),
    ];

    assert(sections.length == settingsSectionIcons.length);
    if (widget.openSources && !_openedSources) {
      _openedSources = true;
      final i = sections.indexWhere((s) => s.title == l.settingsSourcesAddons);
      if (i >= 0) _activeSection = i;
    }
    final active = _activeSection.clamp(0, sections.length - 1);
    final section = sections[active];
    // One line under each section heading, in the order of `sections`.
    final descriptions = [
      l.settingsDescPlayback,
      l.settingsDescSubtitles,
      l.settingsDescLanguage,
      l.settingsDescSources,
      l.settingsDescRecommendations,
      l.settingsDescAccounts,
      l.settingsDescNetwork,
      l.settingsDescStorage,
      l.settingsDescUpdates,
      l.settingsDescAbout,
    ];
    final description = active < descriptions.length ? descriptions[active] : null;

    return PopScope(
      // Only unsaved Recommendations changes hold the page: a page that can
      // refuse to close has no back swipe on iOS.
      canPop: !ref.watch(recEditorDirtyProvider) && !ref.watch(recEditorApplyingProvider),
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop) unawaited(_handleBack());
      },
      child: DesktopSubpage(
      title: l.settings,
      onBack: () => unawaited(_handleBack()),
      overlay: desktop ? null : const Positioned(left: 0, right: 0, bottom: 0, child: MobileAndroidNavScrim()),
      // Desktop: list + pane centred together, so wide windows don't leave
      // them hugging the left edge.
      child: Align(
                    alignment: Alignment.topCenter,
                    child: ConstrainedBox(
                      constraints: BoxConstraints(maxWidth: twoPane ? PhoenixMetrics.utilityPageMax : double.infinity),
                      child: Row(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      if (twoPane)
                        _SectionNav(
                          titles: [for (final s in sections) s.title],
                          active: active,
                          onTap: (i) => unawaited(_select(i)),
                        ),
                      Expanded(
                        // Builder: on phones the page scrolls under the top bar, so
                        // it starts below it (DesktopSubpage.topInsetOf).
                        child: Builder(
                          builder: (context) => SingleChildScrollView(
                          controller: _scroll,
                          padding: EdgeInsets.fromLTRB(
                            twoPane ? 28 : hPad,
                            desktop ? 30 : DesktopSubpage.topInsetOf(context) + 20,
                            twoPane ? PhoenixMetrics.pageGutter : hPad,
                            bottomPad,
                          ),
                          child: Align(
                            alignment: twoPane ? Alignment.topLeft : Alignment.topCenter,
                            child: ConstrainedBox(
                              constraints: const BoxConstraints(maxWidth: 920),
                              child: twoPane
                                  // Desktop: only the chosen section, under a big heading.
                                  ? Column(
                                      key: ValueKey('settings-section-$active'),
                                      crossAxisAlignment: CrossAxisAlignment.stretch,
                                      children: [
                                        _SectionHeading(
                                          icon: settingsSectionIcons[active % settingsSectionIcons.length],
                                          eyebrow: l.settings,
                                          title: section.title,
                                          description: description,
                                        ),
                                        const SizedBox(height: 22),
                                        ...section.children,
                                      ],
                                    )
                                  // Phones: the same categories, collapsible, one open at a time.
                                  : MobileSettingsSections(
                                      initiallyOpen: widget.openSources ? _activeSection : null,
                                      topInset: DesktopSubpage.topInsetOf(context),
                                      sections: [
                                        for (var i = 0; i < sections.length; i++)
                                          (
                                            icon: settingsSectionIcons[i % settingsSectionIcons.length],
                                            title: sections[i].title,
                                            description: i < descriptions.length ? descriptions[i] : null,
                                            children: sections[i].children,
                                          ),
                                      ],
                                    ),
                            ),
                          ),
                        ),
                        ),
                      ),
                    ],
                  ),
                    ),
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
      // Polled every 2 s: rebuild only when an interface or the switch changed.
      if (mounted && (tripped != _tripped || !_sameInterfaces(ifaces, _ifaces))) {
        setState(() {
          _ifaces = ifaces;
          _tripped = tripped;
        });
      }
    } catch (_) {}
  }

  /// Field-wise compare (the generated `==` compares `addresses` by identity).
  static bool _sameInterfaces(List<NetInterfaceItem> a, List<NetInterfaceItem> b) {
    if (a.length != b.length) return false;
    for (var i = 0; i < a.length; i++) {
      final x = a[i];
      final y = b[i];
      if (x.name != y.name || x.isUp != y.isUp || x.addresses.join(',') != y.addresses.join(',')) {
        return false;
      }
    }
    return true;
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

/// Public home of the project (releases, source, issues).
const projectUrl = 'https://github.com/rusted-phoenix/phoenix-player';

/// The open-source projects and services the app is built on, with what each
/// one does for it. Names stay untranslated.
List<(String, String)> aboutCredits(AppLocalizations l) => [
      ('mpv & FFmpeg', l.aboutCreditPlayback),
      ('librqbit', l.aboutCreditStreaming),
      ('Flutter', l.aboutCreditInterface),
      ('OpenSubtitles', l.aboutCreditSubtitles),
      ('Trakt', l.aboutCreditSync),
      ('TMDB', l.aboutCreditMetadata),
    ];

/// Settings → About: the app's card (logo, name, version, tagline, links),
/// the on-device error log, credits, and the license line.
class SettingsAboutPane extends ConsumerWidget {
  /// Creates the About pane.
  const SettingsAboutPane({super.key});

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l = context.l10n;
    final version = ref.watch(appVersionProvider).value;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _SettingsContainer(
          children: [
            Padding(
              padding: const EdgeInsets.all(22),
              child: Row(
                children: [
                  ClipRRect(
                    borderRadius: BorderRadius.circular(PhoenixRadius.xl),
                    child: const PhoenixMark(size: 72),
                  ),
                  const SizedBox(width: 20),
                  Expanded(
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.start,
                      children: [
                        const Text(
                          'Phoenix Player',
                          style: TextStyle(
                            color: PhoenixColors.textPrimary,
                            fontSize: PhoenixType.heading,
                            fontWeight: FontWeight.w700,
                            letterSpacing: -0.4,
                          ),
                        ),
                        if (version != null) ...[
                          const SizedBox(height: 2),
                          Text(
                            l.aboutVersion(version),
                            style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                          ),
                        ],
                        const SizedBox(height: 8),
                        Text(
                          l.aboutTagline,
                          style: const TextStyle(
                            color: PhoenixColors.textSecondary,
                            fontSize: PhoenixType.body,
                            height: 1.45,
                          ),
                        ),
                      ],
                    ),
                  ),
                ],
              ),
            ),
            const Divider(height: 1, color: PhoenixColors.borderSubtle),
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 13),
              child: Wrap(
                spacing: 10,
                runSpacing: 10,
                children: [
                  OutlinedButton.icon(
                    onPressed: () => unawaited(openExternalLink(projectUrl)),
                    icon: const Icon(Icons.open_in_new_rounded, size: 15),
                    label: Text(l.aboutProjectPage),
                    style: phoenixOutlinedButtonStyle(),
                  ),
                  OutlinedButton.icon(
                    onPressed: () => showLicensePage(
                      context: context,
                      applicationName: 'Phoenix Player',
                      applicationVersion: version,
                      applicationIcon: const Padding(
                        padding: EdgeInsets.all(12),
                        child: PhoenixMark(size: 48),
                      ),
                    ),
                    icon: const Icon(Icons.description_outlined, size: 15),
                    label: Text(l.aboutLicenses),
                    style: phoenixOutlinedButtonStyle(),
                  ),
                ],
              ),
            ),
          ],
        ),
        const SizedBox(height: 26),
        _GroupHeader(title: l.errorLogTitle),
        const _SettingsContainer(children: [ErrorLogPanel()]),
        const SizedBox(height: 26),
        _GroupHeader(title: l.aboutCreditsTitle),
        _SettingsContainer(
          children: [
            for (final (i, (name, role)) in aboutCredits(l).indexed) ...[
              if (i > 0) const Divider(height: 1, color: PhoenixColors.borderSubtle),
              Padding(
                padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 13),
                child: Row(
                  children: [
                    Expanded(
                      child: Text(
                        name,
                        style: const TextStyle(
                          color: PhoenixColors.textPrimary,
                          fontSize: PhoenixType.body,
                          fontWeight: FontWeight.w500,
                        ),
                      ),
                    ),
                    Text(
                      role,
                      style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                    ),
                  ],
                ),
              ),
            ],
          ],
        ),
        const SizedBox(height: 18),
        const TmdbAttribution(),
        const SizedBox(height: 14),
        Text(
          '${l.aboutLicense}\n${l.aboutCopyright('2026')}',
          style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small, height: 1.6),
        ),
      ],
    );
  }
}

/// TMDB's required attribution: their logo and notice (Settings → About).
class TmdbAttribution extends StatelessWidget {
  const TmdbAttribution({super.key});

  @override
  Widget build(BuildContext context) {
    return Row(
      children: [
        Image.asset(
          'assets/images/tmdb_logo.png',
          height: 26,
          semanticLabel: 'TMDB',
        ),
        const SizedBox(width: 14),
        Expanded(
          child: Text(
            context.l10n.aboutTmdbNotice,
            style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small, height: 1.45),
          ),
        ),
      ],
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
      decoration: phoenixPanelDecoration(),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: children,
      ),
    );
  }
}

/// A Settings row's text with a fixed-width control (a dropdown) beside it,
/// or, when the text would get less room than the control (phones), the
/// control full width under the text instead of squeezing the text into a
/// narrow column.
class SettingsControlRow extends StatelessWidget {
  const SettingsControlRow({
    super.key,
    required this.text,
    required this.control,
    this.controlWidth = PhoenixMetrics.settingsDropdownWidth,
  });

  /// Label and subtitle.
  final Widget text;

  /// The control; it is given its width by this row.
  final Widget control;

  /// The control's width beside the text.
  final double controlWidth;

  static const double _gap = 16;

  /// True when [width] leaves the text less room than the control.
  static bool stacks(double width, {double controlWidth = PhoenixMetrics.settingsDropdownWidth}) =>
      width - _gap - controlWidth < controlWidth;

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, c) {
        if (stacks(c.maxWidth, controlWidth: controlWidth)) {
          return Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [text, const SizedBox(height: 12), control],
          );
        }
        return Row(
          children: [
            Expanded(child: text),
            const SizedBox(width: _gap),
            SizedBox(width: controlWidth, child: control),
          ],
        );
      },
    );
  }
}

/// A Settings row's text with its action buttons beside it, or, where the text
/// would be squeezed into a narrow column (phones, the same rule as
/// [SettingsControlRow]), the buttons on their own line under the text.
class SettingsActionRow extends StatelessWidget {
  const SettingsActionRow({super.key, required this.text, required this.actions});

  /// Label, subtitle and any notice under them.
  final Widget text;

  /// The row's buttons, at their natural width.
  final List<Widget> actions;

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, c) {
        if (SettingsControlRow.stacks(c.maxWidth)) {
          return Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              text,
              const SizedBox(height: 12),
              Wrap(spacing: 8, runSpacing: 8, children: actions),
            ],
          );
        }
        return Row(
          children: [
            Expanded(child: text),
            const SizedBox(width: SettingsControlRow._gap),
            for (var i = 0; i < actions.length; i++) ...[
              if (i > 0) const SizedBox(width: 8),
              actions[i],
            ],
          ],
        );
      },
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
      child: SettingsControlRow(
        text: Column(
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
        // Fixed width beside the text so every dropdown's edges line up down
        // the page (long labels ellipsize); full width when stacked.
        control: PhoenixMenuButton<T>(
            selected: value,
            matchAnchorWidth: true,
            onSelected: onChanged,
            items: [for (final o in options) PhoenixMenuItem(value: o, label: itemLabel(o))],
            child: Container(
              height: PhoenixMetrics.controlHeight,
              padding: const EdgeInsets.only(left: 12, right: 8),
              decoration: BoxDecoration(
                color: PhoenixColors.glassFill,
                borderRadius: BorderRadius.circular(PhoenixMetrics.controlRadius),
                border: Border.all(color: PhoenixColors.glassRimStrong),
              ),
              child: Row(
                children: [
                  Expanded(
                    child: Text(
                      itemLabel(value),
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.small),
                    ),
                  ),
                  const Icon(Icons.keyboard_arrow_down_rounded, size: 16, color: PhoenixColors.textMuted),
                ],
              ),
            ),
          ),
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

/// Sticky list of Settings sections (desktop): click to jump, follows scrolling.
/// Heading of the shown Settings section: its icon on a glass tile, the
/// title and one line on what the section covers.
class _SectionHeading extends StatelessWidget {
  const _SectionHeading({required this.icon, required this.eyebrow, required this.title, this.description});

  final IconData icon;
  final String eyebrow;
  final String title;
  final String? description;

  @override
  Widget build(BuildContext context) {
    return Row(
      children: [
        Container(
          width: 64,
          height: 64,
          decoration: phoenixPanelDecoration(radius: PhoenixRadius.lg, shadow: false),
          child: Icon(icon, size: 28, color: PhoenixColors.textPrimary),
        ),
        const SizedBox(width: 18),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              PhoenixEyebrow(eyebrow),
              const SizedBox(height: 2),
              Text(
                title,
                style: const TextStyle(
                  color: PhoenixColors.textPrimary,
                  fontSize: PhoenixType.display,
                  fontWeight: FontWeight.w800,
                  letterSpacing: -0.8,
                  height: 1.1,
                ),
              ),
              if (description != null) ...[
                const SizedBox(height: 4),
                Text(
                  description!,
                  style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body),
                ),
              ],
            ],
          ),
        ),
      ],
    );
  }
}

/// Icons for the Settings sections, in the order the sections are listed.
const settingsSectionIcons = <IconData>[
  Icons.play_circle_outline_rounded,
  Icons.subtitles_outlined,
  Icons.translate_rounded,
  Icons.extension_outlined,
  Icons.auto_awesome_outlined,
  Icons.person_outline_rounded,
  Icons.swap_vert_rounded,
  Icons.folder_outlined,
  Icons.system_update_alt_rounded,
  Icons.info_outline_rounded,
];

/// Desktop Settings section list: picks which section is shown on the right.
class _SectionNav extends StatelessWidget {
  const _SectionNav({required this.titles, required this.active, required this.onTap});

  final List<String> titles;
  final int active;
  final ValueChanged<int> onTap;

  @override
  Widget build(BuildContext context) {
    // TV: below the phone-style top bar, and scrolls (a 540 dp tall screen
    // doesn't fit every section).
    return SingleChildScrollView(
      padding: EdgeInsets.fromLTRB(PhoenixMetrics.pageGutter, DesktopSubpage.topInsetOf(context) + 30, 0, 24),
      child: SizedBox(
        width: 260,
        child: PhoenixGlass(
          tone: GlassTone.island,
          padding: const EdgeInsets.all(8),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              for (var i = 0; i < titles.length; i++)
                _SectionNavItem(
                  label: titles[i],
                  icon: settingsSectionIcons[i % settingsSectionIcons.length],
                  active: i == active,
                  onTap: () => onTap(i),
                ),
            ],
          ),
        ),
      ),
    );
  }
}

class _SectionNavItem extends StatefulWidget {
  const _SectionNavItem({
    required this.label,
    required this.icon,
    required this.active,
    required this.onTap,
  });

  final String label;
  final IconData icon;
  final bool active;
  final VoidCallback onTap;

  @override
  State<_SectionNavItem> createState() => _SectionNavItemState();
}

class _SectionNavItemState extends State<_SectionNavItem> {
  bool _hover = false;

  @override
  Widget build(BuildContext context) {
    return TvFocusable(
      onActivate: widget.onTap,
      onFocusChange: (f) => setState(() => _hover = f),
      child: _buildItem(context),
    );
  }

  Widget _buildItem(BuildContext context) {
    final active = widget.active;
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      onEnter: (_) => setState(() => _hover = true),
      onExit: (_) => setState(() => _hover = false),
      child: GestureDetector(
        behavior: HitTestBehavior.opaque,
        onTap: widget.onTap,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 120),
          height: 46,
          margin: const EdgeInsets.only(bottom: 2),
          padding: const EdgeInsets.symmetric(horizontal: 10),
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(PhoenixRadius.md),
            color: active
                ? const Color(0x1FFFFFFF)
                : _hover
                    ? const Color(0x0DFFFFFF)
                    : const Color(0x00FFFFFF),
          ),
          child: Row(
            children: [
              Container(
                width: 28,
                height: 28,
                decoration: BoxDecoration(
                  borderRadius: BorderRadius.circular(PhoenixRadius.sm),
                  color: active ? const Color(0x24FFFFFF) : const Color(0x0FFFFFFF),
                ),
                child: Icon(
                  widget.icon,
                  size: 16,
                  color: active ? PhoenixColors.textPrimary : PhoenixColors.textSecondary,
                ),
              ),
              const SizedBox(width: 12),
              Expanded(
                child: Text(
                  widget.label,
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: TextStyle(
                    color: active || _hover ? PhoenixColors.textPrimary : PhoenixColors.textSecondary,
                    fontSize: PhoenixType.body,
                    fontWeight: active ? FontWeight.w600 : FontWeight.w500,
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}
