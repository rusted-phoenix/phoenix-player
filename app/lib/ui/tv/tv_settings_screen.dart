import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/browse/application/pick_activity.dart';
import '../../features/accounts/application/accounts_providers.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/details/presentation/source_picker.dart' show formatBytes;
import '../../features/player/application/storage_space.dart';
import '../../features/player/presentation/subtitle_preview.dart';
import '../../features/recommendations/application/recommendation_editor.dart'
    show recEditorApplyingProvider, recEditorDirtyProvider, recommendationEditorProvider;
import '../../features/sources/presentation/sources_section.dart';
import '../../features/update/presentation/update_status_row.dart';
import '../../l10n/l10n.dart';
import '../../src/rust/api/accounts.dart' as accounts_api;
import '../../src/rust/api/discover.dart' as discover_api;
import '../../src/rust/api/store.dart' as store;
import '../../src/rust/api/stream.dart' as stream_api;
import '../../src/rust/api/types.dart' show NetInterfaceItem;
import '../desktop/desktop_settings_screen.dart'
    show SettingsAboutPane, settingsSectionIcons, subtitleBgOptions, subtitleColorOptions, subtitleLanguageOptions;
import '../theme/phoenix_focus.dart';
import '../theme/phoenix_theme.dart';
import 'tv_phone_setup.dart';
import 'tv_recommendations_section.dart';
import 'tv_theme.dart';
import 'tv_widgets.dart';
import '../../features/diagnostics/application/error_report.dart';

/// Android TV Settings: the sections in a list on the left, the chosen
/// section's settings as big rows on the right.
///
/// Moving through the list shows each section at once; OK or Right goes into
/// its rows. OK on a row flips a switch, or opens the choices in a side panel.
/// Back from the rows returns to the list; Back on the list leaves Settings.
/// Sources & addons, Accounts, the update status and About reuse the desktop
/// widgets inside the right pane.
class TvSettingsScreen extends ConsumerStatefulWidget {
  const TvSettingsScreen({
    super.key,
    this.clearCacheAction,
    this.resetRecommendationsAction,
    this.openSources = false,
  });

  /// Open on Sources & addons (where the metadata source is chosen).
  final bool openSources;

  /// Optional override for clearing the torrent cache (widget tests).
  final Future<int> Function()? clearCacheAction;

  /// Optional override for resetting recommendations (widget tests).
  final Future<void> Function()? resetRecommendationsAction;

  @override
  ConsumerState<TvSettingsScreen> createState() => _TvSettingsScreenState();
}

class _TvSettingsScreenState extends ConsumerState<TvSettingsScreen> {
  static const _sectionCount = 10;

  int _active = 0;

  /// The section that takes focus first (focusing a section shows it).
  int? _firstFocus;
  bool _inPane = false;
  final _navNodes = List.generate(_sectionCount, (i) => FocusNode(debugLabel: 'tv-settings-section-$i'));
  final _pane = FocusNode(debugLabel: 'tv-settings-pane', canRequestFocus: false, skipTraversal: true);
  final _scroll = ScrollController();

  bool _clearing = false;
  String? _clearNotice;
  bool _resetting = false;
  String? _resetNotice;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) ref.invalidate(cacheStatsProvider);
    });
  }

  @override
  void dispose() {
    for (final n in _navNodes) {
      n.dispose();
    }
    _pane.dispose();
    _scroll.dispose();
    super.dispose();
  }

  void _show(int i) {
    if (i == _active) return;
    setState(() => _active = i);
    if (_scroll.hasClients) _scroll.jumpTo(0);
  }

  /// OK or Right on a section: the focus goes to its topmost control.
  void _enterPane() {
    final candidates = tvFocusCandidates(_pane)
      ..sort((a, b) {
        final byTop = a.rect.top.compareTo(b.rect.top);
        return byTop != 0 ? byTop : a.rect.left.compareTo(b.rect.left);
      });
    if (candidates.isNotEmpty) candidates.first.requestFocus();
  }

  void _backToSections() => _navNodes[_active].requestFocus();

  Future<void> _handleTvBack() async {
    if (_inPane) {
      _backToSections();
      return;
    }
    if (ref.read(recEditorApplyingProvider)) return;
    if (ref.read(recEditorDirtyProvider)) {
      final l = context.l10n;
      final discard = await showTvSidePanel<bool>(
        context,
        width: 400,
        builder: (panelCtx) => Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Text(
              l.recDiscardTitle,
              style: const TextStyle(
                color: PhoenixColors.textPrimary,
                fontSize: PhoenixType.heading,
                fontWeight: FontWeight.w700,
              ),
            ),
            const SizedBox(height: 12),
            Text(
              l.recDiscardBody,
              style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body, height: 1.4),
            ),
            const SizedBox(height: 20),
            TvPanelRow(title: l.recKeepEditing, autofocus: true, onPressed: () => Navigator.of(panelCtx).pop(false)),
            const SizedBox(height: 8),
            TvPanelRow(title: l.recDiscardAction, onPressed: () => Navigator.of(panelCtx).pop(true)),
          ],
        ),
      );
      if (discard != true || !mounted) return;
      ref.read(recommendationEditorProvider.notifier).discard();
    }
    // The current PopScope still sees the pre-discard dirty flag until the
    // next build. Rechecking it with maybePop would re-enter this handler.
    if (mounted) Navigator.of(context).pop();
  }

  /// Keeps the remote inside the pane: Up, Down and Left move only among the
  /// pane's own controls (the app-wide mover could pick a section in the list
  /// that is nearer, which would switch the section). Left with nothing left
  /// of the control goes back to the current section; Up at the top and Down
  /// at the bottom stay put.
  KeyEventResult _onPaneKey(FocusNode _, KeyEvent event) {
    final direction = switch (event.logicalKey) {
      LogicalKeyboardKey.arrowLeft => TraversalDirection.left,
      LogicalKeyboardKey.arrowUp => TraversalDirection.up,
      LogicalKeyboardKey.arrowDown => TraversalDirection.down,
      _ => null,
    };
    if (event is KeyUpEvent || direction == null) return KeyEventResult.ignored;
    final primary = FocusManager.instance.primaryFocus;
    final context = primary?.context;
    if (primary == null || context == null) return KeyEventResult.ignored;
    final left = direction == TraversalDirection.left;
    // A text field (adding an addon) moves its cursor with Left.
    if (left && context.findAncestorStateOfType<EditableTextState>() != null) return KeyEventResult.ignored;
    final others = tvFocusCandidates(_pane, except: primary);
    final i = pickTvFocusTarget(
      primary.rect,
      [for (final n in others) n.rect],
      direction,
      screen: Offset.zero & MediaQuery.sizeOf(context),
    );
    if (i != null) {
      others[i].requestFocus();
    } else if (left) {
      _backToSections();
    }
    return KeyEventResult.handled;
  }

  Future<void> _clearCache() async {
    final l = context.l10n;
    final size = ref.read(cacheStatsProvider).value?.sizeBytes;
    final ok = await _confirmTv(
      context,
      title: l.clearCacheConfirmTitle,
      body: size != null && size > 0
          ? l.clearCacheConfirmBody(formatBytes(size.toDouble()))
          : l.clearCacheConfirmBodyUnknown,
      confirm: l.clearCache,
    );
    if (!ok || !mounted) return;
    setState(() {
      _clearing = true;
      _clearNotice = null;
    });
    try {
      final freed = await (widget.clearCacheAction ?? store.clearTorrentCache)();
      ref.invalidate(cacheStatsProvider);
      ref.invalidate(cachedTorrentHashesProvider);
      if (mounted) {
        setState(() => _clearNotice = freed > 0 ? l.cacheCleared(formatBytes(freed.toDouble())) : l.cacheAlreadyEmpty);
      }
    } catch (e) {
      if (mounted) setState(() => _clearNotice = reportError('settings.clear_cache', e, describe: l.clearCacheFailed, notify: false));
    } finally {
      if (mounted) setState(() => _clearing = false);
    }
  }

  Future<void> _resetRecommendations() async {
    final l = context.l10n;
    final ok = await _confirmTv(
      context,
      title: l.resetRecommendationsConfirmTitle,
      body: l.resetRecommendationsConfirmBody,
      confirm: l.reset,
    );
    if (!ok || !mounted) return;
    setState(() {
      _resetting = true;
      _resetNotice = null;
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
      if (mounted) setState(() => _resetNotice = l.recommendationsResetDone);
    } catch (e) {
      if (mounted) setState(() => _resetNotice = reportError('settings.reset', e, describe: l.resetRecommendationsFailed, notify: false));
    } finally {
      if (mounted) setState(() => _resetting = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final settings = ref.watch(settingsProvider);
    final notifier = ref.read(settingsProvider.notifier);
    final cacheStats = ref.watch(cacheStatsProvider);
    final room = ref.watch(storageRoomProvider);

    String subtitleLanguage(String code) => code.isEmpty
        ? l.off
        : languageLabel(l, subtitleLanguageOptions.firstWhere((o) => o.$1 == code, orElse: () => ('', '')).$2);
    String fromOptions(List<(String, String)> options, String id) =>
        options.firstWhere((o) => o.$1 == id, orElse: () => options.first).$2;
    String downLimit(int k) => k == 0 ? l.unlimited : '${(k / 1024).toStringAsFixed(0)} MB/s';
    String upLimit(int k) => k == 0
        ? l.unlimited
        : k >= 1024
        ? '${(k / 1024).toStringAsFixed(0)} MB/s'
        : '$k KB/s';

    final sections = <({String title, String description, List<Widget> children})>[
      (
        title: l.settingsPlayback,
        description: l.settingsDescPlayback,
        children: [
          TvChoiceRow<int>(
            title: l.preferredQuality,
            subtitle: l.preferredQualitySubtitle,
            value: settings.defaultQualityHeight,
            options: const [720, 1080, 2160],
            label: (h) => '${h}p',
            onChanged: notifier.setDefaultQuality,
          ),
          // No "Download next episode in advance" on TV (see downloadsNextEpisode).
          TvToggleRow(
            title: l.audioPassthrough,
            subtitle: l.audioPassthroughSubtitle,
            value: settings.audioPassthrough,
            onChanged: notifier.setAudioPassthrough,
          ),
          TvToggleRow(
            title: l.compatibilityVideoMode,
            subtitle: l.compatibilityVideoModeTv,
            value: settings.softwareVideoRendering,
            onChanged: notifier.setSoftwareVideoRendering,
          ),
        ],
      ),
      (
        title: l.settingsSubtitles,
        description: l.settingsDescSubtitles,
        children: [
          SubtitlePreview(
            hexColor: settings.subtitleColor,
            scalePct: settings.subtitleScalePct,
            background: settings.subtitleBackground,
          ),
          TvChoiceRow<String>(
            title: l.defaultSubtitleLanguage,
            subtitle: l.defaultSubtitleLanguageSubtitle,
            value: subtitleLanguageOptions.any((o) => o.$1 == (settings.defaultSubtitleLanguage ?? ''))
                ? (settings.defaultSubtitleLanguage ?? '')
                : '',
            options: [for (final o in subtitleLanguageOptions) o.$1],
            label: subtitleLanguage,
            onChanged: (v) => notifier.setDefaultSubtitleLanguage(v.isEmpty ? null : v),
          ),
          TvChoiceRow<int>(
            title: l.subtitleSize,
            subtitle: l.subtitleSizeSubtitle,
            value: const [75, 100, 125, 150].contains(settings.subtitleScalePct) ? settings.subtitleScalePct : 100,
            options: const [75, 100, 125, 150],
            label: (pct) => switch (pct) {
              75 => l.sizeSmall(75),
              125 => l.sizeLarge(125),
              150 => l.sizeExtraLarge(150),
              _ => l.sizeMedium(100),
            },
            onChanged: notifier.setSubtitleScalePct,
          ),
          TvChoiceRow<String>(
            title: l.subtitleColor,
            subtitle: l.subtitleColorSubtitle,
            value: subtitleColorOptions(l).any((o) => o.$1 == settings.subtitleColor)
                ? settings.subtitleColor
                : '#FFFFFF',
            options: [for (final o in subtitleColorOptions(l)) o.$1],
            label: (hex) => fromOptions(subtitleColorOptions(l), hex),
            onChanged: notifier.setSubtitleColor,
          ),
          TvChoiceRow<String>(
            title: l.subtitleStyle,
            subtitle: l.subtitleStyleSubtitle,
            value: subtitleBgOptions(l).any((o) => o.$1 == settings.subtitleBackground)
                ? settings.subtitleBackground
                : 'outline',
            options: [for (final o in subtitleBgOptions(l)) o.$1],
            label: (id) => fromOptions(subtitleBgOptions(l), id),
            onChanged: notifier.setSubtitleBackground,
          ),
        ],
      ),
      (
        title: l.settingsLanguage,
        description: l.settingsDescLanguage,
        children: [
          TvChoiceRow<String>(
            title: l.appLanguage,
            subtitle: l.appLanguageSubtitle,
            value: kUiLanguages.any((o) => o.$1 == settings.uiLanguage) ? settings.uiLanguage! : '',
            options: ['', for (final o in kUiLanguages) o.$1],
            label: (code) => code.isEmpty ? l.systemDefault : kUiLanguages.firstWhere((o) => o.$1 == code).$2,
            onChanged: (v) => notifier.setUiLanguage(v.isEmpty ? null : v),
          ),
          TvChoiceRow<String>(
            title: l.defaultLanguage,
            subtitle: l.defaultLanguageSubtitle,
            value: settings.language,
            options: const ['English', 'Spanish', 'French', 'German', 'Italian'],
            label: (v) => languageLabel(l, v),
            onChanged: notifier.setLanguage,
          ),
        ],
      ),
      (
        title: l.settingsSourcesAddons,
        description: l.settingsDescSources,
        children: [
          // Addon addresses are long: the phone types them.
          TvActionRow(
            title: l.phoneSetupTitle,
            subtitle: l.phoneSetupSubtitle,
            icon: Icons.qr_code_2_rounded,
            onPressed: () => unawaited(showTvPhoneSetup(context, ref)),
          ),
          const SizedBox(height: 12),
          const SourcesSettingsSection(),
        ],
      ),
      (
        title: l.settingsRecommendations,
        description: l.settingsDescRecommendations,
        children: const [TvRecommendationsSection()],
      ),
      (
        title: l.settingsAccounts,
        description: l.settingsDescAccounts,
        children: [
          // Typing keys and passwords with a remote is slow: the phone does it.
          TvActionRow(
            title: l.phoneSetupTitle,
            subtitle: l.phoneSetupSubtitle,
            icon: Icons.qr_code_2_rounded,
            onPressed: () => unawaited(showTvPhoneSetup(context, ref)),
          ),
          // No Client ID / API key fields on TV: the phone page sets them.
          const _TvAccountRows(),
        ],
      ),
      (
        title: l.settingsBandwidth,
        description: l.settingsDescNetwork,
        children: [
          TvToggleRow(
            title: l.allowSeeding,
            subtitle: l.allowSeedingSubtitle,
            value: settings.seedingEnabled,
            onChanged: notifier.setSeedingEnabled,
          ),
          // No "Keep sharing downloaded files": nothing finished is kept on TV
          // (see sharesDownloads).
          TvChoiceRow<int>(
            title: l.downloadSpeedLimit,
            subtitle: l.downloadSpeedLimitSubtitle,
            value: const [0, 2048, 5120, 10240, 25600].contains(settings.downloadLimitKbps)
                ? settings.downloadLimitKbps
                : 0,
            options: const [0, 2048, 5120, 10240, 25600],
            label: downLimit,
            onChanged: notifier.setDownloadLimitKbps,
          ),
          TvChoiceRow<int>(
            title: l.uploadSpeedLimit,
            subtitle: l.uploadSpeedLimitSubtitle,
            value: const [0, 256, 512, 1024, 5120].contains(settings.uploadLimitKbps) ? settings.uploadLimitKbps : 0,
            options: const [0, 256, 512, 1024, 5120],
            label: upLimit,
            onChanged: notifier.setUploadLimitKbps,
          ),
          _TvKillSwitchRow(selected: settings.killSwitchInterface, onChanged: notifier.setKillSwitchInterface),
        ],
      ),
      (
        title: l.settingsStorage,
        description: l.settingsDescStorage,
        children: [
          // No "Keep downloaded files" on TV: videos are always deleted
          // after playback there (see keepsDownloadedFiles).
          TvActionRow(
            title: _clearing ? l.clearing : l.clearCache,
            subtitle:
                _clearNotice ??
                cacheStats.when(
                  loading: () => l.calculatingDiskUsage,
                  error: (_, _) => l.statusUnavailable,
                  data: (stats) => [
                    formatBytes(stats.sizeBytes.toDouble()),
                    if (room != null) l.storageFree(formatBytes(room.freeBytes.toDouble())),
                  ].join('  ·  '),
                ),
            icon: Icons.delete_outline_rounded,
            onPressed: _clearing ? null : _clearCache,
          ),
          TvActionRow(
            title: l.resetRecommendations,
            subtitle: _resetNotice ?? l.personalRecommendationsSubtitle,
            icon: Icons.restart_alt_rounded,
            onPressed: _resetting ? null : _resetRecommendations,
          ),
        ],
      ),
      (
        title: l.settingsUpdates,
        description: l.settingsDescUpdates,
        children: [
          TvToggleRow(
            title: l.checkForUpdates,
            subtitle: l.checkForUpdatesSubtitle,
            value: settings.checkForUpdates,
            onChanged: notifier.setCheckForUpdates,
          ),
          const UpdateStatusRow(),
        ],
      ),
      (title: l.settingsAbout, description: l.settingsDescAbout, children: const [SettingsAboutPane()]),
    ];
    assert(sections.length == _sectionCount && settingsSectionIcons.length == _sectionCount);
    if (_firstFocus == null) {
      final sources = sections.indexWhere((s) => s.title == l.settingsSourcesAddons);
      _firstFocus = widget.openSources && sources >= 0 ? sources : 0;
      _active = _firstFocus!;
    }
    final active = _active.clamp(0, sections.length - 1);
    final section = sections[active];
    final recDirty = ref.watch(recEditorDirtyProvider);
    final recApplying = ref.watch(recEditorApplyingProvider);

    return PopScope(
      // Back in the rows returns to the section list first; unsaved
      // Recommendations drafts prompt before leaving Settings.
      canPop: !_inPane && !recDirty && !recApplying,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop) unawaited(_handleTvBack());
      },
      child: Scaffold(
        backgroundColor: PhoenixColors.bg,
        body: Padding(
          padding: const EdgeInsets.fromLTRB(
            TvMetrics.detailsInset,
            TvMetrics.safeTop,
            TvMetrics.safeRight,
            TvMetrics.safeBottom,
          ),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(
                l.settings,
                style: const TextStyle(
                  color: PhoenixColors.textPrimary,
                  fontSize: PhoenixType.display,
                  fontWeight: FontWeight.w700,
                  letterSpacing: -0.4,
                ),
              ),
              const SizedBox(height: 18),
              Expanded(
                child: Row(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    SizedBox(
                      width: 228,
                      child: SingleChildScrollView(
                        padding: const EdgeInsets.symmetric(horizontal: 4, vertical: 4),
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.stretch,
                          children: [
                            for (var i = 0; i < sections.length; i++) ...[
                              if (i > 0) const SizedBox(height: 4),
                              _NavItem(
                                focusNode: _navNodes[i],
                                autofocus: i == _firstFocus,
                                icon: settingsSectionIcons[i % settingsSectionIcons.length],
                                label: sections[i].title,
                                active: i == active,
                                onFocused: () => _show(i),
                                onActivate: _enterPane,
                              ),
                            ],
                          ],
                        ),
                      ),
                    ),
                    const SizedBox(width: 34),
                    Expanded(
                      child: Focus(
                        focusNode: _pane,
                        onFocusChange: (f) => setState(() => _inPane = f),
                        onKeyEvent: _onPaneKey,
                        child: SingleChildScrollView(
                          key: ValueKey('tv-settings-section-$active'),
                          controller: _scroll,
                          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
                          child: Column(
                            crossAxisAlignment: CrossAxisAlignment.stretch,
                            children: [
                              Text(
                                section.title,
                                style: const TextStyle(
                                  color: PhoenixColors.textPrimary,
                                  fontSize: PhoenixType.heading,
                                  fontWeight: FontWeight.w700,
                                ),
                              ),
                              const SizedBox(height: 4),
                              Text(
                                section.description,
                                style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body),
                              ),
                              const SizedBox(height: 16),
                              for (final (i, child) in section.children.indexed) ...[
                                if (i > 0) const SizedBox(height: 10),
                                child,
                              ],
                              const SizedBox(height: 24),
                            ],
                          ),
                        ),
                      ),
                    ),
                  ],
                ),
              ),
              const SizedBox(height: 12),
              TvKeyHints(
                hints: _inPane
                    ? [TvKeyHint(l.tvKeyOk, l.tvSettingsChange), TvKeyHint(l.back, l.tvSettingsSections)]
                    : [TvKeyHint(l.tvKeyOk, l.tvSettingsOpen), TvKeyHint(l.back, l.close)],
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Asks in a side panel before something that cannot be undone; Cancel has
/// the focus.
/// What OK on the connected Trakt row leads to.
enum _TraktChoice { sync, disconnect }

/// Trakt and OpenSubtitles.com on TV: whether each is connected. OK on
/// connected Trakt offers Sync now and Disconnect, on a signed-in
/// OpenSubtitles.com Sign out; on one that isn't set up it opens
/// [showTvPhoneSetup], where the phone types the keys and logins.
class _TvAccountRows extends ConsumerStatefulWidget {
  const _TvAccountRows();

  @override
  ConsumerState<_TvAccountRows> createState() => _TvAccountRowsState();
}

class _TvAccountRowsState extends ConsumerState<_TvAccountRows> {
  /// Result of the last Sync now, shown on the Trakt row.
  String? _traktNotice;
  bool _syncing = false;

  Future<void> _sync() async {
    final l = context.l10n;
    setState(() {
      _syncing = true;
      _traktNotice = l.tvTraktSyncing;
    });
    String notice;
    try {
      notice = describeTraktSync(await runTraktSync(ref));
    } catch (e) {
      notice = l.syncFailed(friendlyAccountError(e, operation: 'accounts.sync'));
    }
    if (!mounted) return;
    setState(() {
      _syncing = false;
      _traktNotice = notice;
    });
  }

  Future<void> _traktConnected(String username) async {
    final l = context.l10n;
    final choice = await showTvSidePanel<_TraktChoice>(
      context,
      width: 400,
      builder: (panelContext) => _TvPanelBody(
        title: 'Trakt',
        body: l.connectedAs(username),
        rows: [
          TvPanelRow(
            title: l.syncNow,
            icon: Icons.sync_rounded,
            autofocus: true,
            onPressed: _syncing ? null : () => Navigator.of(panelContext).pop(_TraktChoice.sync),
          ),
          TvPanelRow(
            title: l.disconnect,
            icon: Icons.link_off_rounded,
            iconColor: PhoenixColors.badRed,
            onPressed: () => Navigator.of(panelContext).pop(_TraktChoice.disconnect),
          ),
          TvPanelRow(title: l.cancel, icon: Icons.close_rounded, onPressed: () => Navigator.of(panelContext).pop()),
        ],
      ),
    );
    if (!mounted) return;
    switch (choice) {
      case _TraktChoice.sync:
        await _sync();
      case _TraktChoice.disconnect:
        await _signOut(
          title: l.tvTraktDisconnectTitle,
          body: l.tvTraktDisconnectBody,
          confirm: l.disconnect,
          action: accounts_api.traktDisconnect,
        );
        if (mounted) setState(() => _traktNotice = null);
      case null:
        break;
    }
  }

  Future<void> _signOut({
    required String title,
    required String body,
    required String confirm,
    required Future<void> Function() action,
  }) async {
    if (!await _confirmTv(context, title: title, body: body, confirm: confirm)) return;
    try {
      await action();
    } catch (_) {
      // Signed out locally either way; the status rows show the result.
    }
    ref
      ..invalidate(traktStatusProvider)
      ..invalidate(openSubtitlesStatusProvider);
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final trakt = ref.watch(traktStatusProvider).value;
    final os = ref.watch(openSubtitlesStatusProvider).value;
    final traktConnected = trakt?.connected ?? false;
    final osSignedIn = os?.signedIn ?? false;

    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        TvPanelRow(
          title: 'Trakt',
          height: _rowHeight,
          icon: traktConnected ? Icons.check_circle_rounded : Icons.radio_button_unchecked_rounded,
          subtitle: Text(
            switch (trakt) {
              null => '…',
              final t when t.connected && _traktNotice != null => _traktNotice!,
              final t when t.connected => l.connectedAs(t.username ?? ''),
              final t when t.configured => l.phoneSetupClientIdSaved,
              _ => l.phoneSetupNotSetUp,
            },
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
          ),
          onPressed: () =>
              unawaited(traktConnected ? _traktConnected(trakt?.username ?? '') : showTvPhoneSetup(context, ref)),
        ),
        const SizedBox(height: 8),
        TvPanelRow(
          title: 'OpenSubtitles.com',
          height: _rowHeight,
          icon: osSignedIn ? Icons.check_circle_rounded : Icons.radio_button_unchecked_rounded,
          subtitle: Text(
            switch (os) {
              null => '…',
              final o when o.signedIn => l.signedInAs(o.username ?? ''),
              final o when o.configured => l.phoneSetupApiKeyReady,
              _ => l.phoneSetupNotSetUp,
            },
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
          ),
          onPressed: () => unawaited(
            osSignedIn
                ? _signOut(
                    title: l.tvOsSignOutTitle,
                    body: l.tvOsSignOutBody,
                    confirm: l.signOut,
                    action: accounts_api.opensubtitlesLogout,
                  )
                : showTvPhoneSetup(context, ref),
          ),
        ),
      ],
    );
  }
}

/// A side panel's title, text and rows (10 px apart).
class _TvPanelBody extends StatelessWidget {
  const _TvPanelBody({required this.title, required this.body, required this.rows});

  final String title;
  final String body;
  final List<Widget> rows;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      Text(
        title,
        style: const TextStyle(
          color: PhoenixColors.textPrimary,
          fontSize: PhoenixType.heading,
          fontWeight: FontWeight.w700,
        ),
      ),
      const SizedBox(height: 10),
      Text(
        body,
        style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body, height: 1.45),
      ),
      const SizedBox(height: 22),
      for (final (i, row) in rows.indexed) ...[if (i > 0) const SizedBox(height: 10), row],
    ],
  );
}

Future<bool> _confirmTv(
  BuildContext context, {
  required String title,
  required String body,
  required String confirm,
}) async {
  final l = context.l10n;
  final ok = await showTvSidePanel<bool>(
    context,
    width: 400,
    builder: (panelContext) => Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Text(
          title,
          style: const TextStyle(
            color: PhoenixColors.textPrimary,
            fontSize: PhoenixType.heading,
            fontWeight: FontWeight.w700,
          ),
        ),
        const SizedBox(height: 10),
        Text(
          body,
          style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body, height: 1.45),
        ),
        const SizedBox(height: 22),
        TvPanelRow(
          title: l.cancel,
          icon: Icons.close_rounded,
          autofocus: true,
          onPressed: () => Navigator.of(panelContext).pop(false),
        ),
        const SizedBox(height: 10),
        TvPanelRow(
          title: confirm,
          icon: Icons.delete_outline_rounded,
          iconColor: PhoenixColors.badRed,
          onPressed: () => Navigator.of(panelContext).pop(true),
        ),
      ],
    ),
  );
  return ok ?? false;
}

/// One section in the TV Settings list. Focusing it shows the section.
class _NavItem extends StatefulWidget {
  const _NavItem({
    required this.focusNode,
    required this.autofocus,
    required this.icon,
    required this.label,
    required this.active,
    required this.onFocused,
    required this.onActivate,
  });

  final FocusNode focusNode;
  final bool autofocus;
  final IconData icon;
  final String label;
  final bool active;
  final VoidCallback onFocused;
  final VoidCallback onActivate;

  @override
  State<_NavItem> createState() => _NavItemState();
}

class _NavItemState extends State<_NavItem> {
  bool _focused = false;

  KeyEventResult _onKey(FocusNode _, KeyEvent event) {
    // Right goes into the section's rows (like OK), not to whatever row is
    // level with this item.
    if (event is KeyUpEvent || event.logicalKey != LogicalKeyboardKey.arrowRight) return KeyEventResult.ignored;
    widget.onActivate();
    return KeyEventResult.handled;
  }

  @override
  Widget build(BuildContext context) {
    final fg = _focused
        ? PhoenixColors.ctaPrimaryOn
        : widget.active
        ? PhoenixColors.textPrimary
        : TvColors.railLabel;
    return Focus(
      canRequestFocus: false,
      skipTraversal: true,
      onKeyEvent: _onKey,
      child: GestureDetector(
        onTap: () {
          widget.onFocused();
          widget.onActivate();
        },
        child: TvFocusable(
          ring: false,
          focusNode: widget.focusNode,
          autofocus: widget.autofocus,
          onActivate: widget.onActivate,
          onFocusChange: (f) {
            setState(() => _focused = f);
            if (f) widget.onFocused();
          },
          child: AnimatedContainer(
            duration: const Duration(milliseconds: 140),
            height: 40,
            padding: const EdgeInsets.symmetric(horizontal: 12),
            decoration: BoxDecoration(
              color: _focused
                  ? Colors.white
                  : widget.active
                  ? TvColors.railActive
                  : Colors.transparent,
              borderRadius: BorderRadius.circular(PhoenixRadius.md),
            ),
            child: Row(
              children: [
                // The red bar marks the section shown on the right.
                Container(
                  width: 3,
                  height: 14,
                  decoration: BoxDecoration(
                    color: widget.active && !_focused ? PhoenixColors.accent : Colors.transparent,
                    borderRadius: BorderRadius.circular(PhoenixRadius.pill),
                  ),
                ),
                const SizedBox(width: 9),
                Icon(widget.icon, size: 19, color: fg),
                const SizedBox(width: 12),
                Expanded(
                  child: Text(
                    widget.label,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                    style: TextStyle(
                      color: fg,
                      fontSize: PhoenixType.lead,
                      fontWeight: _focused || widget.active ? FontWeight.w600 : FontWeight.w500,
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

/// Height of a TV Settings row.
const double _rowHeight = 62;

/// A TV Settings switch: OK flips it.
class TvToggleRow extends StatelessWidget {
  const TvToggleRow({super.key, required this.title, required this.value, required this.onChanged, this.subtitle});

  final String title;
  final String? subtitle;
  final bool value;
  final ValueChanged<bool> onChanged;

  @override
  Widget build(BuildContext context) => Semantics(
    toggled: value,
    child: TvPanelRow(
      height: _rowHeight,
      title: title,
      subtitle: subtitle == null ? null : Text(subtitle!),
      trailing: (focused) => _TvSwitch(value: value, focused: focused),
      onPressed: () => onChanged(!value),
    ),
  );
}

/// A TV Settings choice: shows the current value; OK lists the choices in a
/// side panel with the current one focused and ticked.
class TvChoiceRow<T> extends StatelessWidget {
  const TvChoiceRow({
    super.key,
    required this.title,
    required this.value,
    required this.options,
    required this.label,
    required this.onChanged,
    this.subtitle,
  });

  final String title;
  final String? subtitle;
  final T value;
  final List<T> options;
  final String Function(T) label;
  final ValueChanged<T> onChanged;

  Future<void> _pick(BuildContext context) async {
    final picked = await showTvSidePanel<T>(
      context,
      width: 380,
      builder: (panelContext) => Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(
            title,
            maxLines: 2,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(
              color: PhoenixColors.textPrimary,
              fontSize: PhoenixType.heading,
              fontWeight: FontWeight.w700,
            ),
          ),
          const SizedBox(height: 18),
          Expanded(
            child: SingleChildScrollView(
              clipBehavior: Clip.none,
              padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 4),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  for (final (i, o) in options.indexed) ...[
                    if (i > 0) const SizedBox(height: 8),
                    TvPanelRow(
                      title: label(o),
                      autofocus: o == value,
                      trailing: o == value
                          ? (focused) => Icon(
                              Icons.check_rounded,
                              size: 20,
                              color: focused ? PhoenixColors.ctaPrimaryOn : PhoenixColors.accent,
                            )
                          : null,
                      onPressed: () => Navigator.of(panelContext).pop(o),
                    ),
                  ],
                ],
              ),
            ),
          ),
        ],
      ),
    );
    if (picked != null && picked != value) onChanged(picked as T);
  }

  @override
  Widget build(BuildContext context) => TvPanelRow(
    height: _rowHeight,
    title: title,
    subtitle: subtitle == null ? null : Text(subtitle!),
    trailing: (focused) => _Value(text: label(value), focused: focused),
    onPressed: () => unawaited(_pick(context)),
  );
}

/// A TV Settings action (clear the cache): OK runs it.
class TvActionRow extends StatelessWidget {
  const TvActionRow({super.key, required this.title, required this.onPressed, this.subtitle, this.icon});

  final String title;
  final String? subtitle;
  final IconData? icon;

  /// Null while the action runs.
  final VoidCallback? onPressed;

  @override
  Widget build(BuildContext context) => TvPanelRow(
    height: _rowHeight,
    title: title,
    icon: icon,
    iconColor: PhoenixColors.badRed,
    subtitle: subtitle == null ? null : Text(subtitle!, maxLines: 1, overflow: TextOverflow.ellipsis),
    onPressed: onPressed,
  );
}

class _Value extends StatelessWidget {
  const _Value({required this.text, required this.focused});

  final String text;
  final bool focused;

  @override
  Widget build(BuildContext context) {
    final color = focused ? TvColors.textOnLight : PhoenixColors.textSecondary;
    return ConstrainedBox(
      constraints: const BoxConstraints(maxWidth: 200),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Flexible(
            child: Text(
              text,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(color: color, fontSize: PhoenixType.body, fontWeight: FontWeight.w500),
            ),
          ),
          const SizedBox(width: 4),
          Icon(Icons.chevron_right_rounded, size: 20, color: color),
        ],
      ),
    );
  }
}

/// The on/off pill of a [TvToggleRow].
class _TvSwitch extends StatelessWidget {
  const _TvSwitch({required this.value, required this.focused});

  final bool value;
  final bool focused;

  @override
  Widget build(BuildContext context) {
    final track = value
        ? PhoenixColors.accent
        : focused
        ? TvColors.switchOffOnLight
        : TvColors.switchOff;
    return AnimatedContainer(
      duration: const Duration(milliseconds: 160),
      width: 36,
      height: 20,
      padding: const EdgeInsets.all(2),
      decoration: BoxDecoration(color: track, borderRadius: BorderRadius.circular(PhoenixRadius.pill)),
      child: AnimatedAlign(
        duration: const Duration(milliseconds: 160),
        curve: Curves.easeOutCubic,
        alignment: value ? Alignment.centerRight : Alignment.centerLeft,
        child: Container(
          width: 16,
          height: 16,
          decoration: const BoxDecoration(color: Colors.white, shape: BoxShape.circle),
        ),
      ),
    );
  }
}

/// VPN kill switch on the TV: pick the VPN's network interface from a side
/// panel; the row says whether it is up.
class _TvKillSwitchRow extends StatefulWidget {
  const _TvKillSwitchRow({required this.selected, required this.onChanged});

  final String? selected;
  final ValueChanged<String?> onChanged;

  @override
  State<_TvKillSwitchRow> createState() => _TvKillSwitchRowState();
}

class _TvKillSwitchRowState extends State<_TvKillSwitchRow> {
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
      final same =
          ifaces.length == _ifaces.length &&
          [
            for (var i = 0; i < ifaces.length; i++)
              ifaces[i].name == _ifaces[i].name &&
                  ifaces[i].isUp == _ifaces[i].isUp &&
                  ifaces[i].addresses.join(',') == _ifaces[i].addresses.join(','),
          ].every((b) => b);
      if (mounted && (tripped != _tripped || !same)) {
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
    final l = context.l10n;
    final selected = widget.selected;
    final options = <String>['', ..._ifaces.map((i) => i.name)];
    if (selected != null && _find(selected) == null) options.add(selected);
    final current = selected != null && options.contains(selected) ? selected : '';
    final watched = selected == null ? null : _find(selected);
    final up = watched != null && watched.isUp && watched.addresses.isNotEmpty;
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

    return TvChoiceRow<String>(
      title: l.killSwitch,
      subtitle: subtitle,
      value: current,
      options: options,
      label: label,
      onChanged: (v) {
        widget.onChanged(v.isEmpty ? null : v);
        Future<void>.delayed(const Duration(milliseconds: 1200), _refresh);
      },
    );
  }
}
