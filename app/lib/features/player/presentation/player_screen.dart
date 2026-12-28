import 'dart:async';
import 'dart:convert' show jsonDecode;
import 'dart:io' show Platform;

import 'package:file_selector/file_selector.dart' show XTypeGroup, openFile;
import 'package:flutter/foundation.dart' show ValueListenable, listEquals, visibleForTesting;
import 'package:flutter/gestures.dart' show PointerScrollEvent;
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';
import 'package:media_kit/media_kit.dart';
import 'package:media_kit_video/media_kit_video.dart';
import 'package:window_manager/window_manager.dart';

import '../../../app/close_own_route.dart';
import '../../../app/perf_probe.dart';
import '../../../app/shortcut_keys.dart';
import '../../../app/smooth_wheel.dart';
import '../../../app/stray_clicks.dart';
import '../../../src/rust/api/accounts.dart' as accounts;
import '../../../src/rust/api/cast.dart' as cast_api;
import '../../../src/rust/api/catalog.dart' as catalog;
import '../../../src/rust/api/diagnostics.dart' as diagnostics;
import '../../../src/rust/api/store.dart' as store_api;
import '../../../src/rust/api/stream.dart' as stream;
import '../../../src/rust/api/subtitles.dart' as subs_api;
import '../../../src/rust/api/types.dart';
import '../../../src/rust/frb_generated.dart' show RustLib;
import '../../../ui/desktop/details_common.dart' show mergeAndSortSources, safePickBestSource;
import '../../../ui/desktop/window_chrome.dart';
import '../../../ui/desktop/mini_player_window.dart';
import '../../../ui/mobile/mobile_platform.dart'
    show directVideoEdgeTrim, enterMobilePlayerMode, exitMobilePlayerMode, isAndroidTv, useAndroidDirectVideo;
import '../../../ui/theme/phoenix_glass.dart';
import '../../../ui/theme/phoenix_menu.dart';
import '../../../ui/theme/phoenix_controls.dart';
import '../../../ui/theme/phoenix_focus.dart';
import '../../../ui/theme/phoenix_frost_backdrop.dart';
import '../../../ui/theme/phoenix_theme.dart';
import '../../accounts/application/accounts_providers.dart';
import '../../browse/application/library_providers.dart';
import '../../cast/presentation/cast_picker_dialog.dart';
import '../../details/presentation/source_picker.dart' show formatBytes;
import '../../downloads/application/drop_providers.dart';
import '../../cast/application/cast_error.dart';
import '../application/backup_source.dart';
import '../application/bandwidth_priority.dart';
import '../application/cast_clock.dart';
import '../application/cast_lifecycle.dart';
import '../application/playback_completion.dart';
import '../application/trakt_scrobble.dart';
import '../application/device_decoders.dart';
import '../application/dialogue_boost.dart';
import '../application/keep_awake.dart';
import '../application/next_episode.dart';
import '../application/player_keys.dart';
import '../application/player_timing.dart';
import '../application/resume_point.dart';
import '../application/series_tracks.dart';
import '../application/player_volume.dart';
import '../application/save_on_leave.dart';
import '../application/volume_keys.dart';
import '../application/source_fallback.dart';
import '../application/stall_monitor.dart';
import '../application/stream_cache.dart';
import '../application/storage_space.dart';
import '../../../ui/tv/tv_player_chrome.dart';
import '../application/stream_ids.dart';
import '../application/subtitle_layout.dart';
import '../application/subtitle_selection.dart';
import '../application/subtitle_sync.dart';
import 'episode_file_picker.dart';
import '../application/track_labels.dart';
import '../application/playback_stats.dart';
import 'playback_stats_panel.dart';
import 'downloaded_parts.dart';
import '../../../l10n/l10n.dart';
import '../../diagnostics/application/error_report.dart';
import '../../diagnostics/presentation/phoenix_error_text.dart';
import '../../search/application/title_list.dart';

/// What to play, along with optional resume, persistence, custom torrent file
/// index, and next-episode queue metadata.
class PlayRequest {
  const PlayRequest({
    required this.title,
    required this.source,
    this.season,
    this.episode,
    this.imdbId,
    this.mediaSnapshot,
    this.resumePositionSecs,
    this.fallbackDurationSecs,
    this.fileIndex,
    this.initialCastDevice,
    this.alternatives = const [],
  });

  final String title;
  final SourceItem source;
  final int? season;
  final int? episode;
  final String? imdbId;
  final StoredMediaItem? mediaSnapshot;
  final int? resumePositionSecs;
  final int? fallbackDurationSecs;
  final int? fileIndex;
  final CastDeviceItem? initialCastDevice;
  /// Other torrents for the same title/episode, offered when this one stalls.
  final List<SourceItem> alternatives;

  /// The same title/episode from another torrent (stall → switch source).
  PlayRequest withSource(SourceItem other, {int? resumePositionSecs}) => PlayRequest(
        title: title,
        source: other,
        season: season,
        episode: episode,
        imdbId: imdbId,
        mediaSnapshot: mediaSnapshot,
        resumePositionSecs: resumePositionSecs,
        fallbackDurationSecs: fallbackDurationSecs,
        fileIndex: other.fileIndex,
        alternatives: alternatives,
      );

  /// Lowercase BitTorrent info-hash extracted from [source.magnet], if present.
  String? get infoHash => extractInfoHash(source.magnet);

  /// Storage key matching `phoenix-store` (`tt12345#<hash>` or `tt12345:S01E02#<hash>`).
  String? get progressKey {
    final id = imdbId;
    if (id == null || id.isEmpty) return null;
    return watchProgressKey(
      imdbId: id,
      season: season,
      episode: episode,
      infoHash: infoHash,
    );
  }
}

/// The movie or episode the top open player shows, keyed like its Continue
/// Watching card (`tt1` or `tt1:S01E02`); null when no player is open.
String? currentPlayerScopeKey() => _openPlayers.isEmpty ? null : _openPlayers.last._scopeKey;

final _openPlayers = <_PlayerScreenState>[];

/// Cinema Noir libmpv player:
/// - Custom auto-hiding Cinema Noir transport controls + amber scrub bar
/// - Streams local HTTP from `phoenix-torrent`
/// - Online subtitles via OpenSubtitles v3 + subtitle sync (`sub-delay`) & scale (`sub-scale`)
/// - True desktop fullscreen toggle (`F` key, button, double-click, `startFullscreen` setting)
/// - Auto-resume & 5s progress saving (auto-watched at 90%) + next-episode autoplay
/// - Keyboard shortcuts: `Space`, `←/→` ±10s, `↑/↓` volume, `M` mute, `F` fullscreen,
///   `G`/`H` subtitle delay ±0.5s, `Esc` exit fullscreen or close.
class PlayerScreen extends ConsumerStatefulWidget {
  const PlayerScreen({super.key, required this.request});

  final PlayRequest request;

  @override
  ConsumerState<PlayerScreen> createState() => _PlayerScreenState();
}

class _PlayerScreenState extends ConsumerState<PlayerScreen> {
  late final Player _player = Player(
    // Warnings and errors from mpv itself (video output / decoder failures).
    configuration: PlayerConfiguration(
      title: 'Phoenix Player',
      logLevel: MPVLogLevel.warn,
      // Desktops: mpv draws subtitles (styled ASS, picture subtitles such as
      // PGS, the color / size / background settings). Phones and TVs keep
      // media_kit's Flutter text subtitles: libass there needs a bundled font.
      libass: isDesktopHost,
    ),
  );
  final GlobalKey<VideoState> _videoKey = GlobalKey<VideoState>();

  /// The subtitle lift (logical px above the player's bottom) last applied
  /// (Flutter subtitles), and mpv's `sub-margin-y` last set (desktops).
  double? _appliedSubtitleLift;
  int? _appliedSubMarginY;

  /// Flutter subtitles' look (phones, TVs), rebuilt only when a setting changes:
  /// a new one makes media_kit rebuild its whole video view.
  SubtitleViewConfiguration? _subViewConfig;
  (String, double, String)? _subViewConfigKey;

  SubtitleViewConfiguration _subtitleViewConfig() {
    if (isDesktopHost) return const SubtitleViewConfiguration(visible: false);
    final key = (_subtitleColor, _subScale, _subtitleBackground);
    if (_subViewConfig == null || _subViewConfigKey != key) {
      _subViewConfigKey = key;
      _subViewConfig = SubtitleViewConfiguration(
        style: subtitleTextStyle(hexColor: key.$1, scale: key.$2, background: key.$3),
        padding: EdgeInsets.fromLTRB(16, 0, 16, _appliedSubtitleLift ?? 24),
      );
    }
    return _subViewConfig!;
  }
  // H/W rendering (GPU texture) by default: verified on Windows with 1080p SDR
  // and 2160p 10-bit HDR10 HEVC at full 3840x2160 with ~40% less CPU than S/W
  // media_kit falls back to S/W by itself if H/W setup fails;
  // Settings → "Compatibility video mode" forces S/W for misbehaving GPUs/files.
  // Read once in initState (before first use) so the choice is fixed per player.
  bool _softwareVideo = false;
  // Android only: MediaCodec draws straight onto the surface (no OpenGL), for
  // the emulator and for phones whose GPU driver breaks mpv's renderer.
  bool _directVideo = false;
  late final VideoController _video = VideoController(
    _player,
    configuration: _directVideo
        ? const VideoControllerConfiguration(vo: 'mediacodec_embed', hwdec: 'mediacodec')
        : VideoControllerConfiguration(enableHardwareAcceleration: !_softwareVideo),
  );

  /// mpv couldn't open its video output (audio may still play): show why
  /// instead of a silent black screen.
  bool _videoOutputFailed = false;
  bool _videoOutputNoticeDismissed = false;
  final FocusNode _focusNode = newPlayerFocusNode();
  late PlayRequest _active = widget.request;

  String? _scopeKeyFor(PlayRequest req) {
    final id = req.imdbId ?? req.mediaSnapshot?.imdbId;
    if (id == null || id.isEmpty) return null;
    return watchProgressKey(imdbId: id, season: req.season, episode: req.episode);
  }

  /// What [currentPlayerScopeKey] reports for this player.
  String? get _scopeKey => _scopeKeyFor(_active);

  StreamInfo? _info;
  /// Updated every 1s by the stream-progress poll without triggering a full
  /// [PlayerScreen] rebuild (only `_ProgressBadge` / `CastRemoteOverlay` listen).
  final ValueNotifier<StreamProgress?> _progressNotifier = ValueNotifier<StreamProgress?>(null);

  /// Desktop stats panel (key I): shown, and its once-a-second readings while it is.
  bool _statsVisible = false;
  Timer? _statsTimer;
  final ValueNotifier<PlaybackStats?> _statsNotifier = ValueNotifier<PlaybackStats?>(null);

  /// The playing file's downloaded parts for the seek bar ([kSeekBarSlices] values,
  /// 0 to 255), read while the controls show; `null` until known.
  final ValueNotifier<Uint8List?> _piecesNotifier = ValueNotifier<Uint8List?>(null);
  String? _error;

  /// The stream couldn't start: its file doesn't fit on the device.
  bool _noSpace = false;
  Timer? _poll;
  Timer? _hideControlsTimer;

  /// When a held remote key last seeked (TV), to scan at a steady pace.
  DateTime? _lastTvSeek;

  /// TV: where a seek the viewer is still choosing will land, committed a
  /// moment after the last Left / Right (a torrent re-prioritises on every
  /// real seek, so a held key only moves this target).
  Duration? _tvSeekTarget;
  Timer? _tvSeekTimer;

  /// TV: when the current Left / Right press started (held = faster steps).
  DateTime? _tvSeekHeldSince;
  final _tvPlayNode = FocusNode(debugLabel: 'tv-player-play');
  final _tvTracksNode = FocusNode(debugLabel: 'tv-player-tracks');
  Timer? _osdTimer;
  Timer? _singleTapTimer;
  StreamSubscription<Duration>? _durationSub;
  StreamSubscription<bool>? _completedSub;
  StreamSubscription<bool>? _playingSub;
  StreamSubscription<bool>? _bufferingSub;
  final _waiting = ValueNotifier(false);
  StreamSubscription<PlayerLog>? _logSub;
  StreamSubscription<Tracks>? _tracksSub;
  StreamSubscription<Track>? _trackSub;

  /// Facts media_kit's track model doesn't expose, read from mpv's track-list:
  /// which subtitle tracks are external files (OpenSubtitles downloads), and
  /// which audio/subtitle track mpv actually selected (media_kit reports
  /// `auto` until the user picks one by hand).
  MpvTrackFacts _trackFacts = const MpvTrackFacts();
  bool _refreshingTracks = false;
  bool _tracksRefreshPending = false;
  ListenerId? _windowListenerId;

  final ResumePoint _resume = ResumePoint();
  VideoEndCheck _ends = VideoEndCheck();
  GaveUpCheck _gaveUp = GaveUpCheck();
  MpvTrackFacts? _tracksToRestore;
  final _scrobbles = ScrobbleTracker(); // Trakt scrobbles of the current item
  bool _disposed = false;
  bool _closing = false;
  bool _streamFinalized = false;
  bool _keepCacheAfterPlayback = false;

  /// Read once: the last save runs in [dispose], where `ref` can't be used.
  late final ContinueWatchingNotifier _progressSaves;
  late final SaveOnLeave _saveOnLeave;
  late final LibraryNotifier _library;
  bool _downloadNextEpisode = true;
  String _preferredLanguage = 'English';
  String? _defaultSubtitleLanguage;
  SeriesTracks _series = SeriesTracks(null);
  int _audioDelayMs = 0;
  String _subtitleColor = '#FFFFFF';
  String _subtitleBackground = 'outline';
  bool _audioPassthrough = false;
  DialogueFilter? _dialogue;
  DialogueBoost _boost = DialogueBoost.off;
  int _ticks = 0;

  /// What the last progress save stored (key, position, duration, file), so
  /// repeat saves of the same state are skipped.
  String? _lastSavedProgress;

  /// Progress key the library was last reloaded for after passing 90 %.
  String? _libraryReloadedFor;
  /// Credible viewing tracker for idempotent repeat-completion counting.
  final _completion = PlaybackCompletionTracker();
  DateTime? _lastExternalSampleAt;
  double _lastNonZeroVolume = 100;
  double _playbackRate = 1.0;
  bool _cropToFill = false;
  DateTime? _lastWheelVolumeAt;

  bool _controlsVisible = true;
  /// Where the last double tap landed (touch: left / right third seeks).
  double _doubleTapX = 0;
  final _canvasClicks = DoubleClicks();
  bool _isFullScreen = false;
  final _mini = MiniPlayerWindow();
  bool _enteredFullScreenHere = false;
  bool _drawerOpen = false;
  String? _osdMessage;

  // Subtitle state
  double _subDelaySecs = 0.0;
  /// mpv `sub-speed`: 1 unless an automatic sync fixed a frame-rate mix-up.
  double _subSpeed = 1.0;
  /// The timing from before the last automatic sync (Undo), and the file it fitted
  /// ([subtitlePathKey]); showing another subtitle puts that timing back.
  SubtitleTiming? _timingBeforeSync;
  String? _syncedSubKey;
  bool _syncingSubs = false;
  double _subScale = 1.0;
  bool _loadingOnlineSubs = false;
  String? _onlineSubsError;
  List<SubtitleItem> _onlineSubs = const [];
  String? _activeOnlineSubId;
  String? _activeOnlineSubPath;
  /// Language of [_activeOnlineSubPath], when known (told to the cast device).
  String? _activeOnlineSubLang;
  String? _downloadingSubId;
  bool _userPickedSubtitle = false;
  /// Only the latest subtitle pick takes effect (a slow download can't undo a later one).
  final SubtitlePickGate _subPicks = SubtitlePickGate();
  /// [subtitlePathKey]s of downloaded online subtitles, so the Local list leaves them out.
  final Set<String> _onlineSubKeys = {};
  bool _autoSubApplied = false;
  bool _autoSubInFlight = false;
  bool _mediaOpened = false;
  bool _mediaTracksReady = false;
  bool _fileLoadedSignal = false;
  SubtitleTrack? _lastSubTrack;
  SubtitleItem? _lastOnlineSub;

  // Stall detection / switch source + VPN kill switch state
  final StallMonitor _stall = StallMonitor();
  StallReason? _stallReason;
  final Set<String> _triedSources = {};
  /// The next-best torrent, warmed up in the background while this one stalls (ADR 0052).
  late final BackupSource _backup = BackupSource(
    open: (s) => stream.startStream(
      magnet: s.magnet,
      fileHint: s.fileHint,
      season: _active.season,
      episode: _active.episode,
      fileIndex: s.fileIndex,
      // Never delete anything for a backup: the stalled stream is still playing.
      freeSpace: false,
    ),
    warm: (id, fraction, secs) => stream.warmStream(id: id, positionFraction: fraction, timeoutSecs: secs),
    stop: (id, delete) => stream.stopStream(id: id, deleteFiles: delete),
    mark: (id, backup) => stream.markBackup(id: id, backup: backup),
    knownTorrents: () async => {
      for (final t in await stream.listActiveTorrents()) t.infoHash.toLowerCase(),
    },
    onChanged: _onBackupChanged,
    onFailed: (s) => _triedSources.add(sourceKey(s)),
    // Straight on to the next one: no timer ticks once the stalled stream failed to open.
    nextSource: () =>
        _disposed || _closing || _killSwitchTripped || _castSession != null ? null : _fallbackSource,
  );
  /// Switch source was pressed before the backup was ready: swap as soon as it is.
  bool _switchWhenReady = false;
  final RecoveryCounter _recovery = RecoveryCounter();

  /// Slows other torrents down while this one buffers (ADR 0053).
  final PriorityHold _priority = PriorityHold();
  Timer? _openingTimer;
  bool _killSwitchTripped = false;
  String? _killSwitchInterface;

  // Next-episode preload & countdown card state
  /// The episode after this one (resolved by the player from the catalog + addons).
  PlayRequest? _nextRequest;
  StreamInfo? _preloadedNextInfo;
  String? _preloadingNextMagnet;
  DateTime? _nextDownloadRetryAt;
  double? _nextDownloadedPct;
  bool _nextCountdownDismissed = false;
  int? _nextCountdownSecs;
  bool _playbackEnded = false;

  // Casting / external player state
  CastSessionItem? _castSessionValue;
  CastSessionItem? get _castSession => _castSessionValue;
  set _castSession(CastSessionItem? session) {
    _castSessionValue = session;
    _updateKeepAwake();
    _volumeKeys.setActive(session == null);
  }

  /// Screen on while a video plays here or a cast runs (the phone is the TV's server).
  final KeepAwake _keepAwake = KeepAwake();

  /// Android: volume keys past the system's maximum boost the player.
  late final VolumeBoostKeys _volumeKeys = VolumeBoostKeys(_onBoostKey);
  StreamSubscription<double>? _volumeSub;
  bool _playingHere = false;
  static final _casts = CastLifecycle(cast_api.castStop);
  final _castOwner = Object();
  bool _castBusy = false;
  /// Estimated TV position (DLNA / Chromecast don't report it), for relative seeks.
  final CastClock _castClock = CastClock();
  bool _lastPlaybackWasExternal = false;
  bool _savedExternalOnce = false;
  int? _externalPositionSecs;
  int? _externalDurationSecs;
  int? _pendingLocalSeekSecs;
  /// The subtitle the TV / Chromecast last got (`path|language`), to send only changes.
  String? _castSubtitleKey;
  Timer? _castSubtitleSync;

  /// Starts a subtitle pick by the user; returns its [SubtitlePickGate] ticket.
  int _beginUserSubtitlePick() {
    _userPickedSubtitle = true;
    return _subPicks.begin();
  }

  /// The track mpv already has for the subtitle file at [path], or null.
  SubtitleTrack? _loadedSubtitleTrack(String path) {
    final id = loadedSubtitleTrackId(_trackFacts, path);
    if (id == null) return null;
    for (final t in _player.state.tracks.subtitle) {
      if (t.id == id) return t;
    }
    return null;
  }

  /// Shows a subtitle file from this device (dropped on the player or opened with
  /// Load file). A file that is already loaded is selected again, not added twice.
  Future<void> _loadDroppedSubtitle(String path) async {
    if (_disposed || _closing || !mounted) return;
    final clean = path.trim();
    if (clean.isEmpty) return;
    final name = subtitleFileName(clean);
    final label = name.isNotEmpty ? name : currentL10n.localSubtitle;
    final loaded = _loadedSubtitleTrack(clean);
    _beginUserSubtitlePick();
    try {
      final track = loaded ?? SubtitleTrack.uri(clean, title: label);
      await _player.setSubtitleTrack(track);
      if (!_disposed && mounted) {
        setState(() {
          _lastSubTrack = track;
          _lastOnlineSub = null;
          _activeOnlineSubId = null;
          _activeOnlineSubPath = clean;
          _activeOnlineSubLang = track.language;
        });
        _showOsd(currentL10n.osdSubtitleLoaded(label));
      }
    } catch (e) {
      if (!_disposed && mounted) {
        _showOsd(currentL10n.osdSubtitleLoadFailed);
      }
    }
  }

  /// Desktop: lets the user pick a subtitle file on this computer and shows it.
  Future<void> _openSubtitleFile() async {
    final group = XTypeGroup(
      label: currentL10n.subtitleFilesType,
      extensions: const ['srt', 'vtt', 'ass', 'ssa', 'sub'],
    );
    final file = await openFile(acceptedTypeGroups: [group]);
    if (file == null || _disposed || !mounted) return;
    await _loadDroppedSubtitle(file.path);
  }

  void _rememberSubtitle(SubtitleTrack track) =>
      _series.selectSubtitle(track, _player.state.tracks.subtitle, _trackFacts.externalSubIds);

  /// Shows a subtitle track the player already has: embedded in the video, a local
  /// file loaded earlier, or [SubtitleTrack.no] for off. [path] is the track's file,
  /// for a local one (told to a TV when casting).
  void _selectLoadedSubtitle(SubtitleTrack track, {String? path}) {
    _beginUserSubtitlePick();
    if (path == null) _rememberSubtitle(track);
    if (track.id != 'no') {
      _lastSubTrack = track;
      _lastOnlineSub = null;
    }
    setState(() {
      _activeOnlineSubId = null;
      if (path != null) {
        _activeOnlineSubPath = path;
        _activeOnlineSubLang = track.language;
      }
    });
    unawaited(_player.setSubtitleTrack(track));
  }

  late final Future<void> Function(String path) _subtitleDropCallback = _loadDroppedSubtitle;

  @override
  void initState() {
    super.initState();
    // The wheel sets the volume one step per notch here: keep notches raw.
    SmoothWheel.suspend();
    _openPlayers.add(this);
    pauseTitleList(true);
    activePlayerSubtitleDropHandler = _subtitleDropCallback;
    _progressSaves = ref.read(continueWatchingProvider.notifier);
    _saveOnLeave = SaveOnLeave(_persistProgress);
    _library = ref.read(libraryProvider.notifier);
    final settings = ref.read(settingsProvider);
    _keepCacheAfterPlayback = keepsDownloadedFiles(settings);
    _downloadNextEpisode = downloadsNextEpisode(settings);
    _preferredLanguage = settings.language;
    _softwareVideo = settings.softwareVideoRendering;
    _directVideo = useAndroidDirectVideo(compatibilityMode: _softwareVideo);
    _subScale = (settings.subtitleScalePct / 100.0).clamp(0.5, 2.0);
    _subtitleColor = settings.subtitleColor;
    _subtitleBackground = settings.subtitleBackground;
    _audioPassthrough = settings.audioPassthrough;
    // Phones: landscape with the system bars hidden while the player is open.
    unawaited(enterMobilePlayerMode());
    _isFullScreen = isDesktopFullScreen();
    if (settings.startFullscreen && !_isFullScreen && isDesktopHost) {
      setDesktopFullScreen(true);
      _isFullScreen = isDesktopFullScreen();
      _enteredFullScreenHere = _isFullScreen;
    }
    if (isDesktopHost) {
      try {
        _windowListenerId = WindowManager.instance.addListener((event) {
          if (event is WindowEnteredFullScreenEvent || event is WindowExitedFullScreenEvent) {
            final fs = isDesktopFullScreen();
            if (mounted && fs != _isFullScreen) {
              setState(() => _isFullScreen = fs);
            }
          }
        });
      } catch (_) {}
    }
    _durationSub = _player.stream.duration.listen(_onDuration);
    _completedSub = _player.stream.completed.listen(_onCompleted);
    _playingSub = _player.stream.playing.listen((playing) {
      _playingHere = playing;
      _updateKeepAwake();
      _scrobblePlaying(playing);
      if (playing) {
        _scheduleHideControls();
      } else if (mounted) {
        unawaited(_checkWaiting());
        _hideControlsTimer?.cancel();
        setState(() => _controlsVisible = true);
      }
    });
    _bufferingSub = _player.stream.buffering.listen((_) => unawaited(_checkWaiting()));
    _tracksSub = _player.stream.tracks.listen((_) => unawaited(_refreshTrackFacts()));
    // Volume boost up to 200 % (mpv's own ceiling is 130 %); set once, before
    // any volume change (media_kit runs both after the player is ready, in order).
    final mpv = _player.platform;
    if (mpv is NativePlayer) {
      unawaited(mpv.setProperty('volume-max', kMaxPlayerVolume.round().toString()).catchError((Object _) {}));
      if (!_audioPassthrough) {
        _boost = settings.dialogueBoost;
        _dialogue = DialogueFilter(
          () => mpv.getProperty('audio-params/channels'),
          (filter) {
            if (_disposed || _closing) return;
            unawaited(mpv.command(['af', 'set', filter], waitForInitialization: false));
          },
        );
        ref.listenManual(settingsProvider.select((s) => s.dialogueBoost), (_, level) {
          _boost = level;
          unawaited(_dialogue?.refresh(level));
        });
      }
    }
    _volumeKeys.attach();
    _volumeSub = _player.stream.volume.listen((v) => _volumeKeys.setBoosted(isBoostedVolume(v)));
    // The picture's size places desktop subtitles (mpvSubMarginY): rebuild once known.
    _player.stream.height.listen((_) {
      if (!_disposed && mounted) setState(() {});
    });
    _trackSub = _player.stream.track.listen((_) {
      unawaited(_refreshTrackFacts());
      _scheduleCastSubtitleSync();
    });
    _logSub = _player.stream.log.listen((log) {
      if (_isVideoOutputFailure(log) && !_videoOutputFailed && !_disposed && mounted) {
        logError('player.video', log.text.toLowerCase().contains('could not initialize video chain')
            ? DiagnosticFailure.videoChain : DiagnosticFailure.videoOutput);
        setState(() => _videoOutputFailed = true);
      }
    });
    _start(_active);
    _scheduleHideControls();
  }

  int? _chosenFileIndex;

  Future<StreamInfo> _openStream(PlayRequest req) async {
    Future<StreamInfo> open(int? index) => stream.startStream(
      magnet: req.source.magnet,
      fileHint: req.source.fileHint,
      season: req.season,
      episode: req.episode,
      fileIndex: index,
      freeSpace: !_keepCacheAfterPlayback,
    );
    try {
      return await open(req.fileIndex ?? req.source.fileIndex);
    } catch (e) {
      bool wanted() => !_disposed && !_closing && mounted && req == _active;
      if (!needsEpisodeFileChoice(e) || !wanted()) rethrow;
      _openingTimer?.cancel();
      final index = await chooseEpisodeFile(context, req.source.magnet, stillWanted: wanted);
      if (index == null || !wanted()) rethrow;
      _chosenFileIndex = index;
      return open(index);
    }
  }

  Future<void> _start(PlayRequest req, {
    StreamInfo? previous,
    StreamInfo? preload,
    bool sharedPack = false,
  }) async {
    bool current() => !_disposed && !_closing && req == _active;
    if (!current()) {
      if (previous != null) await _finalizeStream(previous.id);
      if (preload != null) await _finalizeStream(preload.id);
      return;
    }
    _chosenFileIndex = null;
    _lastSavedProgress = null;
    _resume.open(null);
    _ends = VideoEndCheck();
    _gaveUp = GaveUpCheck();
    _tracksToRestore = null;
    _stall.reset();
    _stallReason = null;
    _recovery.reset();
    _switchWhenReady = false;
    // A backup warmed for the last stream (another episode now) is no use.
    unawaited(_backup.drop());
    _openingTimer?.cancel();
    _openingTimer = Timer.periodic(const Duration(seconds: 1), (_) => _tickOpening(req));
    _streamFinalized = false;
    _lastPlaybackWasExternal = false;
    _savedExternalOnce = false;
    _externalPositionSecs = null;
    _externalDurationSecs = null;
    _lastExternalSampleAt = null;
    _pendingLocalSeekSecs = null;
    _ticks = 0;
    _completion.beginOrContinue(_scopeKeyFor(req));
    _series = SeriesTracks.load(req.imdbId, req.season, req.episode);
    _defaultSubtitleLanguage = _series.preferredSubtitle(ref.read(settingsProvider).defaultSubtitleLanguage);
    _trackFacts = const MpvTrackFacts();
    // A sync of the last file's subtitle is no use now; the next file starts from the
    // timing before any sync.
    if (_syncingSubs) subs_api.cancelSubtitleSync();
    if (_timingBeforeSync case final before?) {
      _subDelaySecs = before.delay;
      _subSpeed = before.speed;
    }
    _timingBeforeSync = null;
    _syncedSubKey = null;
    _subPicks.begin();
    _onlineSubKeys.clear();
    _downloadingSubId = null;
    _onlineSubs = const [];
    _onlineSubsError = null;
    _activeOnlineSubId = null;
    _activeOnlineSubPath = null;
    _activeOnlineSubLang = null;
    _userPickedSubtitle = false;
    _autoSubApplied = false;
    _autoSubInFlight = false;
    _mediaOpened = false;
    _mediaTracksReady = false;
    _fileLoadedSignal = false;
    _lastSubTrack = null;
    _lastOnlineSub = null;
    _nextCountdownDismissed = false;
    _nextCountdownSecs = null;
    _preloadingNextMagnet = null;
    _nextRequest = null;
    _nextDownloadRetryAt = null;
    _nextDownloadedPct = null;
    _playbackEnded = false;
    _noSpace = false;
    if (req.imdbId != null && req.imdbId!.isNotEmpty) {
      unawaited(_fetchOnlineSubtitles(req));
    }
    var operation = 'player.stream';
    try {
      final info = await acquireStream<StreamInfo>(
        previous: previous,
        preload: preload,
        sharedPack: sharedPack,
        current: current,
        release: (item) => _finalizeStream(item.id),
        open: () => _openStream(req),
      );
      if (info == null) return;
      if (req == _active) _openingTimer?.cancel();
      if (!current()) {
        await _finalizeStream(info.id);
        return;
      }
      setState(() => _info = info);
      unawaited(_resolveNextEpisode(req));
      // Ensure NativeVideoController finished attaching vo=libmpv & texture
      // callbacks BEFORE opening the media stream so video never starts audio-only.
      operation = 'player.video';
      await _video.platform.future;
      if (_disposed || _closing || req != _active) return;
      try {
        diagnostics.videoInitialized();
      } catch (_) {
        // A missing diagnostic hook must never block playback.
      }
      await _tuneForStreaming();
      if (!current()) return;
      _attachPerfStats();
      _poll?.cancel();
      _poll = Timer.periodic(const Duration(seconds: 1), (_) => _refresh());
      operation = req.initialCastDevice == null ? 'player.open' : 'cast.start';
      if (req.initialCastDevice != null) {
        await _startCastingTo(req.initialCastDevice!, info);
      } else {
        await _openLocal(info);
      }
    } catch (e) {
      if (!_disposed && !_closing && req == _active) {
        _openingTimer?.cancel();
        _refreshKillSwitch();
        final short = parseNotEnoughSpace(e);
        setState(() {
          _noSpace = short != null;
          // Short text, no Rust error chain or backtrace (e.g. the VPN kill
          // switch refusal); only a code goes to the error log.
          _error = reportError(operation, e, notify: false);
          // Couldn't open this torrent at all: offer another one right away.
          if (!_killSwitchTripped) _stallReason = StallReason.noPeers;
        });
        // Warm that one now: no timer ticks once opening has failed.
        _tendBackup(playing: false);
      }
    }
  }

  /// One second of opening the torrent (metadata, first peers) without a stream yet.
  void _tickOpening(PlayRequest req) {
    if (_disposed || _closing || req != _active || _info != null || _error != null) {
      _openingTimer?.cancel();
      return;
    }
    _refreshKillSwitch();
    final reason = _stall.tickOpening(blocked: _killSwitchTripped);
    // Also rebuild while the card is up so its seconds counter moves.
    if ((reason != _stallReason || reason != null) && mounted) {
      setState(() => _stallReason = reason);
    }
    _tendBackup(playing: false);
    _tendPriority(waiting: true);
  }

  void _refreshKillSwitch() {
    try {
      final ks = stream.killSwitchStatus();
      _killSwitchInterface = ks.watchedInterface;
      if (ks.tripped != _killSwitchTripped && mounted && !_disposed) {
        setState(() => _killSwitchTripped = ks.tripped);
      }
    } catch (_) {}
  }

  /// Best other torrent for what is playing, or `null`.
  /// Only sources that fit on the device (and that a TV decodes) count.
  SourceItem? get _fallbackSource {
    final fits = ref.read(sourcePlayableProvider);
    return pickFallbackSource(
      current: _active.source,
      alternatives: _active.alternatives,
      tried: _triedSources,
      pick: (pool, maxHeight) => safePickBestSource(pool.where(fits).toList(), maxHeight),
    );
  }

  /// Switch source: swaps to the warmed backup at once, or as soon as it is ready
  /// (ADR 0052). Without a backup on its way, opens [alt] directly as before.
  void _requestSwitch(SourceItem alt) {
    if (_disposed || _closing) return;
    final backup = _backup.source;
    if (backup != null && sourceKey(backup) == sourceKey(alt)) {
      if (_backup.state == BackupState.ready) {
        unawaited(_useBackup());
      } else {
        setState(() => _switchWhenReady = true);
      }
      return;
    }
    unawaited(_backup.drop());
    unawaited(_switchSource(alt));
  }

  /// Plays the ready backup in place of the stalled stream.
  Future<void> _useBackup() async {
    final taken = _backup.take();
    if (taken == null) return;
    _switchWhenReady = false;
    await _switchSource(taken.$1, warmed: taken.$2);
  }

  void _onBackupChanged() {
    if (_disposed || _closing || !mounted) return;
    setState(() {
      // The backup ended with nothing left to try: Switch source works as a plain
      // button again instead of waiting forever.
      if (!_backup.active) _switchWhenReady = false;
    });
    if (_switchWhenReady && _backup.state == BackupState.ready) unawaited(_useBackup());
  }

  /// Where playback continues, as a share of the file (0..1) for warming a backup.
  double get _playbackFraction {
    final state = _player.state;
    var dur = state.duration.inSeconds;
    if (dur <= 0) dur = _active.fallbackDurationSecs ?? 0;
    var pos = _localPosition.inSeconds;
    if (pos < kMinResumeSecs) pos = _active.resumePositionSecs ?? 0;
    return dur > 0 ? (pos / dur).clamp(0.0, 1.0) : 0.0;
  }

  /// Once a second: warm a backup while the stall card shows, swap to it when asked,
  /// and drop it once the stalled stream has played smoothly again for a while.
  void _tendBackup({required bool playing}) {
    if (_disposed || _closing) return;
    final recovered = _recovery.tick(playing: playing);
    if (_killSwitchTripped || _castSession != null) {
      unawaited(_backup.drop());
      return;
    }
    if (_stallReason != null) {
      if (!_backup.active) {
        final alt = _fallbackSource;
        if (alt != null) {
          unawaited(_backup.prepare(alt, _playbackFraction));
        } else if (_switchWhenReady) {
          // Every other source failed: back to the card's "no other source".
          setState(() => _switchWhenReady = false);
        }
      }
      return;
    }
    if (recovered && _backup.active && !_switchWhenReady) unawaited(_backup.drop());
  }

  /// Once a second: keep what plays (and a warming backup) at full speed while the
  /// player buffers or opens, by slowing other torrents down (ADR 0053).
  void _tendPriority({required bool waiting, bool allowed = true}) {
    switch (_priority.tick(waiting: waiting, allowed: allowed)) {
      case PriorityAction.hold:
        final backup = _backup.source;
        try {
          stream.holdStreamPriority(
            streamIds: [?_info?.id, ?_backup.streamId],
            // Torrents still being added are known only by their info-hash.
            magnets: [
              for (final s in [_active.source, ?backup])
                if (extractInfoHash(s.magnet) != null) s.magnet,
            ],
          );
        } catch (_) {}
      case PriorityAction.release:
        _releasePriority();
      case PriorityAction.none:
        break;
    }
  }

  void _releasePriority() {
    try {
      stream.releaseStreamPriority();
    } catch (_) {}
  }

  /// Replaces the stalled torrent with [alt], resuming at the current position.
  /// [warmed] is [alt]'s stream when a backup already opened it.
  Future<void> _switchSource(SourceItem alt, {StreamInfo? warmed}) async {
    if (_disposed || _closing) {
      // The player owns a taken backup: close it rather than leave it running.
      if (warmed != null) await _finalizeStream(warmed.id);
      return;
    }
    final cur = _active;
    _triedSources.add(sourceKey(cur.source));
    final pos = _localPosition.inSeconds;
    final resume = pos >= kMinResumeSecs ? pos : cur.resumePositionSecs;
    final next = cur.withSource(alt, resumePositionSecs: resume);
    final previous = _info;
    final preload = _preloadedNextInfo;
    _preloadedNextInfo = null;
    _nextRequest = null;
    final paused = _scrobbles.playingChanged(false);
    if (paused != null) _scrobble(paused);
    _poll?.cancel();
    _progressNotifier.value = null;
    _piecesNotifier.value = null;
    setState(() {
      _active = next;
      _info = null;
      _error = null;
      _stallReason = null;
      _nextCountdownSecs = null;
    });
    await _stopForTransition();
    if (preload != null) await _finalizeStream(preload.id);
    if (!_disposed && !_closing) {
      _showOsd(currentL10n.osdTryingSource(alt.quality, currentL10n.seedCount(alt.seeds)));
    }
    await _start(next, previous: previous, preload: warmed,
        sharedPack: cur.infoHash != null && cur.infoHash == next.infoHash);
  }

  /// Auto-selects subtitles in strict priority order:
  /// 1. Embedded subtitle inside the media file (always checked first)
  /// 2. Keyless Stremio v3 mirror (no daily quota)
  /// 3. Official OpenSubtitles.com API (last resort; uses daily quota)
  void _tryAutoSelectSubtitle() {
    final pref = _defaultSubtitleLanguage;
    if (!_mediaTracksReady || _userPickedSubtitle || _autoSubApplied) return;
    final embedded = _series.pickSubtitle(
      _player.state.tracks.subtitle,
      _trackFacts.externalSubIds,
      pref,
    );
    if (embedded != null) {
      _autoSubApplied = true;
      _lastSubTrack = embedded;
      _subPicks.begin();
      unawaited(_player.setSubtitleTrack(embedded));
      final name = languageName(embedded.language);
      _showOsd(name == null
          ? currentL10n.osdSubtitlesOn
          : currentL10n.osdSubtitlesLanguage(languageLabel(currentL10n, name)));
      return;
    }
    // Never fall back to online subtitles until mpv has opened the file and
    // reported its embedded tracks (avoids online subs beating embedded ones
    // while the torrent is still buffering).
    if (pref == null || pref.isEmpty || _onlineSubs.isEmpty || _autoSubInFlight) return;
    final candidates = pickOnlineSubtitleCandidates(_onlineSubs, pref);
    if (candidates.isEmpty) return;
    _autoSubInFlight = true;
    unawaited(_applyOnlineAutoSubtitleFallback(_active, candidates));
  }

  Future<void> _applyOnlineAutoSubtitleFallback(
    PlayRequest req,
    List<SubtitleItem> candidates,
  ) async {
    try {
      for (final sub in candidates) {
        if (_disposed ||
            _closing ||
            !mounted ||
            req != _active ||
            _userPickedSubtitle ||
            _autoSubApplied) {
          return;
        }
        final ok = await _selectOnlineSubtitle(sub, userInitiated: false);
        if (req != _active) return;
        if (ok) {
          _autoSubApplied = true;
          return;
        }
      }
    } finally {
      if (req == _active) _autoSubInFlight = false;
    }
  }

  /// Reads mpv's own `track-list` in a single JSON FFI call (falling back to
  /// per-index properties if needed) and coalesces back-to-back events so the
  /// panel lists only truly embedded subtitles and ticks the real active track.
  Future<void> _refreshTrackFacts({bool fileLoaded = false}) async {
    final p = _player.platform;
    if (p is! NativePlayer || _disposed) return;
    if (fileLoaded) _fileLoadedSignal = true;
    if (_refreshingTracks) {
      _tracksRefreshPending = true;
      return;
    }
    _refreshingTracks = true;
    try {
      do {
        _tracksRefreshPending = false;
        final request = _active;
        final next = await _readTrackFactsOnce(p);
        if (request != _active || _closing) continue;
        if (!_disposed && !_closing && _boost != DialogueBoost.off) {
          unawaited(_dialogue?.refresh(_boost));
        }
        if (next != null && !_disposed && mounted && next != _trackFacts) {
          setState(() => _trackFacts = next);
          _leaveSyncedSubtitle();
        }
        if (!_disposed && mounted) {
          if (_mediaOpened &&
              _resume.trusted &&
              (_fileLoadedSignal || _player.state.duration > Duration.zero)) {
            _mediaTracksReady = true;
            final audio = _series.pickAudio(_player.state.tracks.audio);
            if (audio != null) unawaited(_player.setAudioTrack(audio));
          }
          _tryAutoSelectSubtitle();
        }
      } while (_tracksRefreshPending && !_disposed);
    } finally {
      _refreshingTracks = false;
    }
  }

  Future<MpvTrackFacts?> _readTrackFactsOnce(NativePlayer p) async {
    try {
      final raw = await p.getProperty('track-list');
      final decoded = jsonDecode(raw);
      if (decoded is List) {
        final external = <String>{};
        final files = <String, String>{};
        String? audio;
        String? sub;
        for (final entry in decoded) {
          if (entry is! Map) continue;
          final type = entry['type'];
          if (type != 'sub' && type != 'audio') continue;
          final id = entry['id']?.toString();
          if (id == null || id.isEmpty) continue;
          final selected = entry['selected'] == true;
          if (type == 'audio') {
            if (selected) audio = id;
          } else {
            if (entry['external'] == true) {
              external.add(id);
              final file = entry['external-filename'];
              if (file is String && file.isNotEmpty) files[id] = file;
            }
            if (selected) sub = id;
          }
        }
        return MpvTrackFacts(
          externalSubIds: external,
          externalSubFiles: files,
          selectedAudioId: audio,
          selectedSubId: sub,
        );
      }
    } catch (_) {
      // Fall back to per-index queries if this libmpv build doesn't serialize track-list.
    }
    try {
      final count = int.tryParse(await p.getProperty('track-list/count')) ?? 0;
      final external = <String>{};
      final files = <String, String>{};
      String? audio;
      String? sub;
      for (var i = 0; i < count; i++) {
        final type = await p.getProperty('track-list/$i/type');
        if (type != 'sub' && type != 'audio') continue;
        final id = await p.getProperty('track-list/$i/id');
        final selected = await p.getProperty('track-list/$i/selected') == 'yes';
        if (type == 'audio') {
          if (selected) audio = id;
        } else {
          if (await p.getProperty('track-list/$i/external') == 'yes') {
            external.add(id);
            final file = await p.getProperty('track-list/$i/external-filename');
            if (file.isNotEmpty) files[id] = file;
          }
          if (selected) sub = id;
        }
      }
      return MpvTrackFacts(
        externalSubIds: external,
        externalSubFiles: files,
        selectedAudioId: audio,
        selectedSubId: sub,
      );
    } catch (_) {
      return null;
    }
  }

  Future<void> _fetchOnlineSubtitles(PlayRequest req) async {
    final imdb = req.imdbId;
    if (imdb == null || imdb.isEmpty) return;
    if (mounted) {
      setState(() {
        _loadingOnlineSubs = true;
        _onlineSubsError = null;
      });
    }
    try {
      final list = await subs_api.searchSubtitles(
        imdbId: imdb,
        season: req.season,
        episode: req.episode,
        preferredLang: _defaultSubtitleLanguage ?? _preferredLanguage,
      );
      if (!_disposed && req == _active && mounted) {
        setState(() {
          _onlineSubs = list;
          _loadingOnlineSubs = false;
        });
        _tryAutoSelectSubtitle();
      }
    } catch (e) {
      if (!_disposed && req == _active && mounted) {
        setState(() {
          _onlineSubsError = reportError('subtitles.search', e, describe: currentL10n.couldNotLoadSubtitles, notify: false);
          _loadingOnlineSubs = false;
        });
      }
    }
  }

  Future<bool> _selectOnlineSubtitle(SubtitleItem item, {bool userInitiated = true}) async {
    // The automatic pick never waits on a download; the user's latest pick always wins.
    if (!userInitiated && _downloadingSubId != null) return false;
    final req = _active;
    final ticket = userInitiated ? _beginUserSubtitlePick() : _subPicks.current;
    setState(() => _downloadingSubId = item.id);
    try {
      final localPath = await subs_api.downloadSubtitle(
        id: item.id,
        url: item.url,
        langCode: item.langCode,
      );
      // Another episode / source started meanwhile, or another subtitle was picked.
      if (_disposed || !mounted || req != _active || !_subPicks.isLatest(ticket)) return false;
      _onlineSubKeys.add(subtitlePathKey(localPath));
      if (!userInitiated && _userPickedSubtitle) return false;
      // Picked before: select the track mpv already has instead of loading it twice.
      final track = _loadedSubtitleTrack(localPath) ??
          SubtitleTrack.uri(
            localPath,
            title: item.releaseName ?? item.filename ?? item.languageName,
            language: item.langCode,
          );
      await _player.setSubtitleTrack(track);
      if (_disposed || !mounted || req != _active || !_subPicks.isLatest(ticket)) return false;
      if (userInitiated) _series.selectOnlineSubtitle(item.langCode);
      setState(() {
        _lastSubTrack = track;
        _lastOnlineSub = item;
        _activeOnlineSubId = item.id;
        _activeOnlineSubPath = localPath;
        _activeOnlineSubLang = item.langCode;
      });
      _showOsd(currentL10n.osdSubtitlesLanguage(languageLabel(currentL10n, item.languageName)));
      return true;
    } catch (e) {
      if (mounted && userInitiated && _subPicks.isLatest(ticket)) {
        logError('subtitles.load', e);
        _showOsd(currentL10n.osdSubtitleDownloadFailed);
      }
      return false;
    } finally {
      // On every way out: a flag left set would block every later subtitle pick
      // (the first line above), e.g. after the next episode started mid-download.
      if (!_disposed && mounted && req == _active && _downloadingSubId == item.id) {
        setState(() => _downloadingSubId = null);
      }
      if (isOpenSubtitlesComItem(item) && !_disposed && mounted) {
        ref.invalidate(openSubtitlesStatusProvider);
      }
    }
  }

  void _selectAudio(AudioTrack track) {
    _series.selectAudio(track, _player.state.tracks.audio);
    unawaited(_player.setAudioTrack(track));
  }

  void _setAudioDelay(num milliseconds) {
    final delay = snapAudioDelay(milliseconds);
    if (delay == _audioDelayMs) return;
    setState(() => _audioDelayMs = delay);
    final mpv = _player.platform;
    if (mpv is NativePlayer) {
      unawaited(mpv.setProperty('audio-delay', (delay / 1000).toStringAsFixed(2)));
    }
  }

  Future<void> _setSubDelay(double next) async {
    // Hundredths: desktop steps by 0.5 s, TV by 0.25 s, a sync finds any value.
    final delay = snapSubDelay(next);
    setState(() => _subDelaySecs = delay);
    final platform = _player.platform;
    if (platform is NativePlayer) {
      await platform.setProperty('sub-delay', delay.toStringAsFixed(2));
    }
    _showOsd(currentL10n.osdSubtitleSync(formatSubDelay(delay)));
  }

  /// Puts [timing] on the subtitles (delay and speed together).
  Future<void> _applySubTiming(SubtitleTiming timing) async {
    setState(() {
      _subDelaySecs = snapSubDelay(timing.delay);
      _subSpeed = timing.speed;
    });
    final platform = _player.platform;
    if (platform is NativePlayer) {
      await platform.setProperty('sub-speed', mpvSubSpeed(timing.speed));
      await platform.setProperty('sub-delay', _subDelaySecs.toStringAsFixed(2));
    }
  }

  /// The "Sync automatically" button: shown for a subtitle file on this device while
  /// playing here (not casting).
  SubtitleAutoSync get _subtitleAutoSync {
    final file = activeSubtitleFile(_player.state.track.subtitle, _trackFacts);
    final undo = _timingBeforeSync == null ? null : () => unawaited(_undoSubtitleSync());
    if (_syncingSubs) return SubtitleAutoSync(busy: true, onUndo: undo);
    if (file == null || _info == null || _castSession != null) {
      return SubtitleAutoSync(onUndo: undo);
    }
    return SubtitleAutoSync(onSync: () => unawaited(_autoSyncSubtitles(file)), onUndo: undo);
  }

  /// Fits the timing of subtitle [file] to the speech around the playback position, in
  /// the part of the video already downloaded (ADR 0050).
  Future<void> _autoSyncSubtitles(String file) async {
    final info = _info;
    final mpv = _player.platform;
    if (info == null || mpv is! NativePlayer || _syncingSubs || _disposed) return;
    final request = _active;
    setState(() => _syncingSubs = true);
    try {
      // Unknown (an older mpv, an external audio file): the first audio stream, as stereo.
      Future<int?> number(String prop) async {
        try {
          return int.tryParse(await mpv.getProperty(prop));
        } catch (_) {
          return null;
        }
      }
      final ffIndex = await number('current-tracks/audio/ff-index');
      final channels = await number('current-tracks/audio/demux-channel-count');
      final state = _player.state;
      final durationSecs = state.duration > Duration.zero
          ? state.duration.inMilliseconds / 1000
          : (request.fallbackDurationSecs ?? 0).toDouble();
      final before = (delay: _subDelaySecs, speed: _subSpeed);
      final result = await subs_api.syncSubtitle(
        req: subs_api.SubtitleSyncRequest(
          streamId: info.id,
          subtitlePath: file,
          audioFfIndex: ffIndex,
          audioChannels: channels ?? 2,
          positionSecs: state.position.inMilliseconds / 1000,
          durationSecs: durationSecs,
          currentDelaySecs: before.delay,
          currentSpeed: before.speed,
        ),
      );
      final still = activeSubtitleFile(_player.state.track.subtitle, _trackFacts);
      if (_disposed || !mounted || request != _active || still == null ||
          subtitlePathKey(still) != subtitlePathKey(file)) {
        return;
      }
      if (result.status == subs_api.SubtitleSyncStatus.improved) {
        // Undo goes back to before the first sync of this file, not to a sync of it.
        _timingBeforeSync ??= before;
        _syncedSubKey = subtitlePathKey(file);
        await _applySubTiming(timingAfterSync(before, result));
      }
      if (subtitleSyncMessage(currentL10n, result) case final message?) _showOsd(message);
    } catch (e) {
      logError('subtitles.sync', e);
      if (!_disposed && mounted) _showOsd(currentL10n.osdSubtitleSyncFailed);
    } finally {
      if (!_disposed && mounted) setState(() => _syncingSubs = false);
    }
  }

  Future<void> _undoSubtitleSync() async {
    final before = _timingBeforeSync;
    if (before == null) return;
    _timingBeforeSync = null;
    _syncedSubKey = null;
    await _applySubTiming(before);
    _showOsd(currentL10n.osdSubtitleSyncUndone);
  }

  /// Another subtitle is showing than the one a sync fitted: its timing goes back.
  void _leaveSyncedSubtitle() {
    final synced = _syncedSubKey;
    if (synced == null || _syncingSubs) return;
    final now = activeSubtitleFile(_player.state.track.subtitle, _trackFacts);
    if (now != null && subtitlePathKey(now) == synced) return;
    final before = _timingBeforeSync;
    _timingBeforeSync = null;
    _syncedSubKey = null;
    if (before != null) unawaited(_applySubTiming(before));
  }

  Future<void> _setSubScale(double scale) async {
    setState(() => _subScale = scale);
    final platform = _player.platform;
    if (platform is NativePlayer) {
      await platform.setProperty('sub-scale', scale.toStringAsFixed(2));
    }
    if (mounted && !_disposed) {
      try {
        ref.read(settingsProvider.notifier).setSubtitleScalePct((scale * 100).round());
      } catch (_) {}
    }
    _showOsd(currentL10n.osdSubtitleSize((scale * 100).round()));
  }

  Future<void> _setPlaybackRate(double rate) async {
    final clamped = ((rate * 4).round() / 4.0).clamp(0.5, 2.0);
    setState(() => _playbackRate = clamped);
    await _player.setRate(clamped);
    _showOsd(currentL10n.osdSpeed(formatPlaybackRate(clamped)));
    _showControls();
  }

  void _toggleCropToFill() {
    setState(() => _cropToFill = !_cropToFill);
    _showOsd(_cropToFill ? currentL10n.osdCropToFill : currentL10n.osdFitToScreen);
    _showControls();
    _focusNode.requestFocus();
  }

  void _toggleSubtitlesQuick() {
    final currentId = _player.state.track.subtitle.id == 'auto'
        ? (_trackFacts.selectedSubId ?? 'no')
        : _player.state.track.subtitle.id;
    final currentlyOn = currentId != 'no' || _activeOnlineSubId != null;
    if (currentlyOn) {
      final activeTrack = _player.state.track.subtitle;
      if (activeTrack.id != 'auto' && activeTrack.id != 'no') {
        _lastSubTrack = activeTrack;
      } else if (_trackFacts.selectedSubId != null) {
        for (final t in _player.state.tracks.subtitle) {
          if (t.id == _trackFacts.selectedSubId) {
            _lastSubTrack = t;
            break;
          }
        }
      }
      _beginUserSubtitlePick();
      _rememberSubtitle(SubtitleTrack.no());
      setState(() => _activeOnlineSubId = null);
      unawaited(_player.setSubtitleTrack(SubtitleTrack.no()));
      _showOsd(currentL10n.osdSubtitlesOff);
    } else {
      if (_lastOnlineSub != null) {
        unawaited(_selectOnlineSubtitle(_lastOnlineSub!));
      } else if (_lastSubTrack != null && _lastSubTrack!.id != 'no') {
        _beginUserSubtitlePick();
        _rememberSubtitle(_lastSubTrack!);
        unawaited(_player.setSubtitleTrack(_lastSubTrack!));
        _showOsd(currentL10n.osdSubtitlesOn);
      } else {
        final pick = pickQuickToggleSubtitle(
          allSubtitleTracks: _player.state.tracks.subtitle,
          externalSubIds: _trackFacts.externalSubIds,
          onlineSubs: _onlineSubs,
          preferredCode: _defaultSubtitleLanguage ?? _preferredLanguage,
        );
        if (pick.embedded != null) {
          _beginUserSubtitlePick();
          _lastSubTrack = pick.embedded;
          _rememberSubtitle(pick.embedded!);
          unawaited(_player.setSubtitleTrack(pick.embedded!));
          _showOsd(currentL10n.osdSubtitlesOn);
        } else if (pick.online != null) {
          unawaited(_selectOnlineSubtitle(pick.online!));
        } else {
          _showOsd(currentL10n.osdNoSubtitles);
        }
      }
    }
    _showControls();
  }

  void _toggleMini() {
    if (_closing || !isDesktopHost) return;
    if (_mini.showing) {
      _mini.leave();
    } else {
      _mini.enter();
    }
    setState(() {
      _drawerOpen = false;
      _isFullScreen = isDesktopFullScreen();
    });
    _showControls();
    _focusNode.requestFocus();
  }

  void _toggleFullScreen() {
    if (!isDesktopHost) return;
    if (_mini.showing) return _toggleMini();
    final target = !_isFullScreen;
    setDesktopFullScreen(target);
    final actual = isDesktopFullScreen();
    setState(() => _isFullScreen = actual);
    _showOsd(actual ? currentL10n.osdFullscreen : currentL10n.osdWindowed);
    _focusNode.requestFocus();
  }

  Future<void> _openCastPicker() async {
    final info = _info;
    if (info == null) return;
    _hideControlsTimer?.cancel();
    final picked = await showCastPickerDialog(context);
    if (picked != null && !_disposed && mounted) {
      await _startCastingTo(picked, info);
    } else {
      _scheduleHideControls();
    }
  }

  /// Opens the stream where playback goes on.
  Future<void> _openWhereItGoesOn(StreamInfo info) {
    final at = _resume.open(_pendingLocalSeekSecs ?? _active.resumePositionSecs);
    _pendingLocalSeekSecs = null;
    return openToResume(_player, info.url, at);
  }

  /// Where the player here is; zero while it reports a spot outside the file.
  Duration get _localPosition => _resume.trusted ? _player.state.position : Duration.zero;

  /// Tells Trakt that the player here plays or stopped.
  void _scrobblePlaying(bool playing) {
    // While casting to a TV, the TV's own play / pause counts (_syncTvCast).
    // Opening the file again at its beginning isn't a pause.
    if (_networkCasting || _closing || _resume.startingOver) return;
    final action = _scrobbles.playingChanged(playing);
    if (action != null) _scrobble(action);
  }

  /// The saved spot lies behind the end of the file: plays it from the beginning.
  Future<void> _startOver() async {
    final info = _info;
    if (info == null) return;
    await _resume.startOver(() => openAtStart(_player, info.url));
    if (_disposed || _closing) return;
    _scrobblePlaying(_player.state.playing);
    // Its tracks may have been reported before this was through.
    await _refreshTrackFacts();
  }

  Future<void> _openLocal(StreamInfo info) async {
    _mediaOpened = true;
    await _openWhereItGoesOn(info);
    if (!_disposed && !_closing && _playbackRate != 1.0) {
      unawaited(_player.setRate(_playbackRate));
    }
  }

  Future<void> _startCastingTo(CastDeviceItem device, StreamInfo info) async {
    bool current() => !_disposed && !_closing && mounted && identical(_info, info);
    if (_castBusy || !current()) return;
    final wasPlaying = _player.state.playing;
    setState(() => _castBusy = true);
    try {
      final localPos = _localPosition.inSeconds;
      final localDur = _player.state.duration.inSeconds;
      final resumeSecs = localPos >= kMinResumeSecs
          ? localPos
          : (_active.resumePositionSecs != null && _active.resumePositionSecs! >= kMinResumeSecs
              ? _active.resumePositionSecs
              : null);
      _castClock.start((resumeSecs ?? localPos).toDouble());
      if (_mediaOpened) await _player.pause();
      if (!current()) return;
      // The subtitle the player shows goes to the TV too (external players get the file).
      final sub = await _castSubtitle(toDevice: device.kind != 'external');
      await _casts.start<CastSessionItem>(
        owner: _castOwner,
        current: current,
        load: () => cast_api.castStream(
          device: device,
          streamUrl: info.url,
          fileName: info.fileName,
          title: _active.title,
          posterUrl: _active.mediaSnapshot?.poster,
          subtitlePath: sub.path,
          subtitleLanguage: sub.language,
          startPositionSecs: resumeSecs,
        ),
        attach: (session) {
          _castSubtitleKey = '${sub.path}|${sub.language}';
          final isExternal = device.kind == 'external';
          _lastPlaybackWasExternal = isExternal;
          _savedExternalOnce = false;
          if (isExternal) {
            _externalPositionSecs = session.positionSecs ?? resumeSecs;
            _externalDurationSecs = session.durationSecs ?? (localDur > 0 ? localDur : null);
          }
          setState(() {
            _castSession = session;
            _controlsVisible = true;
          });
          _showOsd(
            isExternal && resumeSecs != null
                ? currentL10n.osdOpeningAt(device.name, formatTimestamp(resumeSecs))
                : isExternal
                    ? currentL10n.osdOpeningIn(device.name)
                    : currentL10n.castingTo(device.name),
          );
        },
      );
    } catch (e) {
      if (current()) {
        _showOsd(currentL10n.osdCastFailed(friendlyCastError(e, operation: 'cast.start')));
        if (!_mediaOpened) {
          await _openLocal(info);
        } else if (wasPlaying) {
          await _player.play();
        }
      }
    } finally {
      if (!_disposed && mounted) setState(() => _castBusy = false);
    }
  }

  /// The subtitle file and language a TV, Chromecast ([toDevice]) or external player
  /// should show for what the player shows now. An embedded track can't be pulled out
  /// of a video that is still downloading, so a TV gets an online subtitle in its
  /// language instead; an external player reads embedded tracks itself.
  Future<({String? path, String? language})> _castSubtitle({bool toDevice = true}) async {
    final src = castSubtitleSource(
      current: _player.state.track.subtitle,
      allSubtitleTracks: _player.state.tracks.subtitle,
      externalSubIds: _trackFacts.externalSubIds,
      externalSubFiles: _trackFacts.externalSubFiles,
      selectedSubId: _trackFacts.selectedSubId,
      externalPath: _activeOnlineSubPath,
      externalLanguage: _activeOnlineSubLang,
    );
    final embedded = src.embedded;
    if (embedded == null) return (path: src.path, language: src.language);
    if (!toDevice) return (path: null, language: null);
    final lang = src.language?.trim() ?? '';
    final candidates = lang.isEmpty ? const <SubtitleItem>[] : pickOnlineSubtitleCandidates(_onlineSubs, lang);
    for (final sub in candidates.take(3)) {
      try {
        final path = await subs_api
            .downloadSubtitle(id: sub.id, url: sub.url, langCode: sub.langCode)
            .timeout(const Duration(seconds: 10));
        return (path: path, language: sub.langCode);
      } catch (_) {
        // Try the next one.
      }
    }
    final name = languageName(lang) ?? embedded.title ?? lang;
    _showOsd(currentL10n.castSubtitleUnavailable(languageLabel(currentL10n, name)));
    return (path: null, language: null);
  }

  /// A subtitle picked while casting to a TV or Chromecast is sent there, once the
  /// player has settled on it.
  void _scheduleCastSubtitleSync() {
    final sess = _castSession;
    if (sess == null || sess.device.kind == 'external' || _castBusy) return;
    _castSubtitleSync?.cancel();
    _castSubtitleSync = Timer(const Duration(milliseconds: 700), () => unawaited(_syncCastSubtitle()));
  }

  Future<void> _syncCastSubtitle() async {
    final sess = _castSession;
    if (_disposed || sess == null || sess.device.kind == 'external') return;
    final sub = await _castSubtitle();
    final key = '${sub.path}|${sub.language}';
    if (_disposed || _castSession != sess || key == _castSubtitleKey) return;
    _castSubtitleKey = key;
    try {
      await cast_api.castSetSubtitle(subtitlePath: sub.path, subtitleLanguage: sub.language);
      final lang = languageName(sub.language);
      _showOsd(
        sub.path == null
            ? currentL10n.osdSubtitlesOff
            : lang == null
                ? currentL10n.osdSubtitlesOn
                : currentL10n.osdSubtitlesLanguage(languageLabel(currentL10n, lang)),
      );
    } catch (e) {
      _castSubtitleKey = null;
      _showOsd(currentL10n.osdRemoteError(friendlyCastError(e, operation: 'cast.control')));
    }
  }

  Future<void> _toggleCastPlayPause() async {
    final sess = _castSession;
    if (sess == null || sess.device.kind == 'external') return;
    try {
      if (sess.playing) {
        await cast_api.castPause();
      } else {
        await cast_api.castResume();
      }
      if (mounted) {
        setState(() {
          _castSession = CastSessionItem(
            device: sess.device,
            mediaUrl: sess.mediaUrl,
            title: sess.title,
            playing: !sess.playing,
            positionSecs: sess.positionSecs,
            durationSecs: sess.durationSecs,
            converting: sess.converting,
          );
        });
      }
    } catch (e) {
      _showOsd(currentL10n.osdRemoteError(friendlyCastError(e, operation: 'cast.control')));
    }
  }

  Future<void> _seekCastRelative(double deltaSecs) async {
    final sess = _castSession;
    if (sess == null || sess.device.kind == 'external') return;
    final next = _castClock.seekTarget(deltaSecs);
    try {
      await cast_api.castSeek(positionSecs: next);
      _castClock.start(next);
      _showOsd(currentL10n.osdCastSeek(formatTimestamp(next.round())));
    } catch (e) {
      _showOsd(currentL10n.osdSeekError(friendlyCastError(e, operation: 'cast.seek')));
    }
  }

  Future<void> _stopCastingAndResumeLocal() async {
    final info = _info;
    final tv = _castSession;
    final fromTv = tv != null && tv.device.kind != 'external';
    // Save where the TV or external player got to before handing back to libmpv.
    if (_lastPlaybackWasExternal || fromTv) {
      await _persistProgress();
      if (_disposed || _closing) return;
    }
    final resumeAt = _lastPlaybackWasExternal
        ? _externalPositionSecs
        : (fromTv ? _castClock.positionSecs.round() : null);
    try {
      await _casts.stop(_castOwner);
    } catch (_) {}
    if (!_disposed && !_closing && mounted && identical(_info, info)) {
      _lastPlaybackWasExternal = false;
      setState(() => _castSession = null);
      if (info != null) {
        if (_player.state.duration == Duration.zero) {
          if (resumeAt != null && resumeAt >= kMinResumeSecs) _pendingLocalSeekSecs = resumeAt;
          _mediaOpened = true;
          await _openWhereItGoesOn(info);
          if (_playbackRate != 1.0) {
            unawaited(_player.setRate(_playbackRate));
          }
        } else {
          if (resumeAt != null && resumeAt >= kMinResumeSecs) {
            await _player.seek(Duration(seconds: resumeAt));
          }
          await _player.play();
        }
      }
      _showOsd(
        resumeAt != null && resumeAt >= kMinResumeSecs
            ? currentL10n.osdResumedLocalAt(formatTimestamp(resumeAt))
            : currentL10n.osdResumedLocal,
      );
    }
  }

  void _showControls() {
    if (!_controlsVisible && mounted) {
      _refreshPieces();
      setState(() => _controlsVisible = true);
    }
    _scheduleHideControls();
  }

  void _scheduleHideControls() {
    _hideControlsTimer?.cancel();
    if (!_player.state.playing || _drawerOpen) return;
    // A TV viewer sits further away and moves with a remote: a bit longer.
    _hideControlsTimer = Timer(Duration(seconds: isTvUi ? 5 : 3), () {
      if (!_disposed && mounted && _player.state.playing && !_drawerOpen) {
        setState(() => _controlsVisible = false);
        // The remote goes back to seeking / pausing, not to a hidden button.
        if (isTvUi) _focusNode.requestFocus();
      }
    });
  }

  void _showOsd(String text) {
    _osdTimer?.cancel();
    if (mounted) setState(() => _osdMessage = text);
    _osdTimer = Timer(const Duration(milliseconds: 1400), () {
      if (!_disposed && mounted) setState(() => _osdMessage = null);
    });
  }

  void _onDuration(Duration dur) {
    if (dur.inSeconds <= 0) return;
    final streamId = _info?.id;
    if (streamId != null) {
      try {
        stream.setStreamDuration(id: streamId, durationSecs: dur.inMilliseconds / 1000.0);
      } catch (_) {}
    }
    final at = _resume.openedAt;
    final resumed = _resume.check(dur);
    // Subtitles picked now would be gone when the file is opened again.
    if (_mediaOpened && !_mediaTracksReady && resumed != ResumeCheck.startOver) {
      unawaited(_refreshTrackFacts(fileLoaded: true));
    }
    switch (resumed) {
      case ResumeCheck.nothing:
        break;
      case ResumeCheck.resumed:
        unawaited(pauseAtEnd(_player, true));
        final tracks = _tracksToRestore;
        _tracksToRestore = null;
        if (tracks != null) {
          unawaited(reselectTracks(_player, tracks, title: _lastSubTrack?.title, language: _activeOnlineSubLang));
        }
        _showOsd(currentL10n.osdResumedAt(formatTimestamp(at.inSeconds)));
      case ResumeCheck.startOver:
        unawaited(_startOver());
    }
  }

  /// Follows the TV's reported position (polled in Rust) and keeps the cast
  /// overlay's position and play state current.
  void _syncTvCast(CastSessionItem cast) {
    CastSessionItem? live;
    try {
      live = cast_api.activeCastSession();
    } catch (_) {
      debugPrint('cast poll failed');
    }
    final playing = live?.playing ?? false;
    _castClock.sync(live?.positionSecs, playing: playing);
    // Trakt hears what the TV does: that's what the user is watching.
    final action = _scrobbles.playingChanged(playing);
    if (action != null) _scrobble(action);
    final next = CastSessionItem(
      device: cast.device,
      mediaUrl: cast.mediaUrl,
      title: cast.title,
      playing: playing,
      positionSecs: _castClock.positionSecs.round(),
      durationSecs: live?.durationSecs ?? cast.durationSecs,
      // Can flip on mid-cast: Rust moves to a converted copy when the TV fails.
      converting: live?.converting ?? cast.converting,
    );
    if (mounted &&
        (next.playing != cast.playing ||
            next.positionSecs != cast.positionSecs ||
            next.durationSecs != cast.durationSecs ||
            next.converting != cast.converting)) {
      setState(() => _castSession = next);
    }
  }

  /// Applies a fresh external player snapshot from Rust without wiping valid cached values.
  void _absorbExternalSnapshot(CastSessionItem? snap) {
    if (snap == null) return;
    final now = DateTime.now();
    if (snap.positionSecs != null) {
      final wallDelta = _lastExternalSampleAt == null
          ? 0
          : now.difference(_lastExternalSampleAt!).inSeconds;
      _completion.onExternalSample(
        positionSecs: snap.positionSecs!,
        wallDeltaSecs: wallDelta,
        playing: snap.playing,
      );
      _lastExternalSampleAt = now;
      _externalPositionSecs = snap.positionSecs;
    }
    if (snap.durationSecs != null && snap.durationSecs! > 0) {
      _externalDurationSecs = snap.durationSecs;
    }
  }

  /// Returns `(positionSecs, durationSecs)` from the active playback source
  /// (the TV while casting, live telemetry for VLC/mpv, else built-in libmpv).
  (int, int) _currentPlaybackPosition() {
    final cast = _castSession;
    if (cast != null && cast.device.kind != 'external') {
      final localDur = _player.state.duration.inSeconds;
      final dur = (cast.durationSecs != null && cast.durationSecs! > 0)
          ? cast.durationSecs!
          : (localDur > 0 ? localDur : (_active.fallbackDurationSecs ?? 0));
      return (_castClock.positionSecs.round(), dur);
    }
    if (_lastPlaybackWasExternal) {
      final pos = _externalPositionSecs ?? 0;
      final dur = (_externalDurationSecs != null && _externalDurationSecs! > 0)
          ? _externalDurationSecs!
          : (_active.fallbackDurationSecs ?? 0);
      return (pos, dur);
    }
    return (_localPosition.inSeconds, _player.state.duration.inSeconds);
  }

  /// A TV (DLNA / Chromecast) cast is playing instead of the player here.
  bool get _networkCasting => _castSession != null && _castSession!.device.kind != 'external';

  /// Sends Trakt `stop` when leaving the current item, if anything was sent for it.
  void _leaveScrobble() {
    final stop = _scrobbles.leave();
    if (stop != null) _scrobble(stop);
  }

  /// Reports playback to Trakt (no-op when not connected or no IMDb id). The
  /// progress is the TV's while casting and VLC/mpv's for an external player.
  void _scrobble(String action, {double? progress}) {
    final req = _active;
    final imdb = req.imdbId;
    if (imdb == null || imdb.isEmpty) return;
    final double pct;
    if (progress != null) {
      pct = progress;
    } else if (_networkCasting || _lastPlaybackWasExternal) {
      final (pos, dur) = _currentPlaybackPosition();
      pct = dur > 0 ? (pos / dur * 100).clamp(0.0, 100.0) : 0.0;
    } else {
      final dur = _player.state.duration.inMilliseconds;
      pct = dur > 0 ? (_localPosition.inMilliseconds / dur * 100).clamp(0.0, 100.0) : 0.0;
    }
    try {
      accounts.traktScrobble(
        action: action,
        imdbId: imdb,
        season: req.season,
        episode: req.episode,
        progress: pct,
      );
    } catch (_) {
      debugPrint('trakt scrobble failed');
    }
  }

  void _onCompleted(bool completed) {
    if (_disposed || _closing) return;
    if (completed && !_resume.trusted) return;
    final end = completed ? _checkEnd() : null;
    if (end != null && end != VideoEnd.playedOut) {
      unawaited(_waitForTheRest(play: end == VideoEnd.brokeOff));
      return;
    }
    if (completed != _playbackEnded && mounted) setState(() => _playbackEnded = completed);
    if (!completed) return;
    _scrobble(_scrobbles.completed(), progress: 100);
    unawaited(_persistProgress(forceCompleted: true));
  }

  VideoEnd _checkEnd() {
    var complete = false;
    try {
      final progress = stream.streamProgress(id: _info!.id);
      complete = progress.size > 0 && progress.downloaded >= progress.size;
    } catch (_) {}
    return _ends.check(
      positionSecs: _player.state.position.inSeconds,
      durationSecs: _player.state.duration.inSeconds,
      complete: complete,
    );
  }

  /// The stream broke off midway: opens the file again where it stopped. It waits there,
  /// with the offer to switch source, and goes on when somebody has the rest.
  Future<void> _waitForTheRest({required bool play}) async {
    final info = _info;
    if (info == null) return;
    if (_mediaTracksReady) _tracksToRestore = _trackFacts;
    await openToResume(_player, info.url, _resume.open(_player.state.position.inSeconds), play: play);
  }

  /// The player gives up on a file nobody has the beginning of, after some minutes. Opens it
  /// again when there is something to read: the user may have chosen to keep waiting.
  Future<void> _openGivenUp(StreamInfo info, int downloaded) async {
    final mpv = _player.platform;
    if (mpv is! NativePlayer) return;
    final idle = await mpv.getProperty('idle-active') == 'yes';
    if (_disposed || _closing || _castSession != null || !identical(info, _info)) return;
    if (!_gaveUp.openAgain(idle: idle, downloaded: downloaded)) return;
    await openToResume(_player, info.url, _resume.open(_resume.openedAt.inSeconds), play: _player.state.playing);
  }

  /// Looks up the episode after [req] (show's episode list + that episode's addon
  /// sources). Works however playback started (show page, Continue Watching, `--play`).
  Future<void> _resolveNextEpisode(PlayRequest req) async {
    final imdb = req.imdbId;
    final season = req.season;
    final episode = req.episode;
    if (imdb == null || imdb.isEmpty || season == null || episode == null) return;
    // The page may close or move on while the lookups run; `ref` must not be
    // read after that.
    bool stillWanted() => !_disposed && !_closing && req == _active && mounted;
    try {
      ShowDetail? detail;
      final found = await lookUpNextEpisode(
        season: season,
        episode: episode,
        current: req.source,
        nowUnixSecs: DateTime.now().millisecondsSinceEpoch ~/ 1000,
        loadEpisodes: () async => (detail = await catalog.showDetail(imdbId: imdb)).episodes,
        loadSources: (next) async => mergeAndSortSources(
          next.sources,
          (await catalog.fetchEpisodeSources(
            imdbId: imdb,
            season: next.season,
            episode: next.episode,
          )).sources,
        ),
        stillWanted: stillWanted,
        readFits: () => ref.read(sourcePlayableProvider),
        pick: safePickBestSource,
      );
      if (found == null || !stillWanted()) return;
      final (episode: next, :source, :sources) = found;
      final showTitle = req.mediaSnapshot?.title ?? detail?.show_.title ?? req.title;
      final code = episodeLabel(next.season, next.episode);
      setState(() {
        _nextRequest = PlayRequest(
          title: '$showTitle · $code',
          source: source,
          season: next.season,
          episode: next.episode,
          imdbId: imdb,
          mediaSnapshot: req.mediaSnapshot,
          fileIndex: source.fileIndex,
          alternatives: sources,
        );
      });
    } catch (_) {
      debugPrint('next episode lookup failed');
    }
  }

  /// Starts downloading [next] in full (called once this episode is fully downloaded,
  /// so it never takes bandwidth from what is playing).
  Future<void> _startNextEpisodeDownload(PlayRequest next) async {
    if (_preloadingNextMagnet == next.source.magnet || _preloadedNextInfo != null) return;
    _preloadingNextMagnet = next.source.magnet;
    try {
      final info = await stream.startStream(
        magnet: next.source.magnet,
        fileHint: next.source.fileHint,
        season: next.season,
        episode: next.episode,
        fileIndex: next.fileIndex ?? next.source.fileIndex,
        // Never delete anything for a prefetch: the episode playing is one of
        // this session's streams.
        freeSpace: false,
      );
      if (_disposed || _closing || _nextRequest != next) {
        await _finalizeStream(info.id);
        return;
      }
      _preloadedNextInfo = info;
    } catch (e) {
      if (_disposed || _closing || _nextRequest != next) return;
      // Doesn't fit: don't try again (it starts, with room made, when played).
      if (parseNotEnoughSpace(e) != null || needsEpisodeFileChoice(e)) return;
      // No peers yet, VPN kill switch, ...: try again in a minute.
      debugPrint('next episode download failed');
      _preloadingNextMagnet = null;
      _nextDownloadRetryAt = DateTime.now().add(const Duration(minutes: 1));
    }
  }

  Future<void> _stopForTransition() async {
    try {
      await _player.stop();
    } catch (_) {
      debugPrint('stop before transition failed');
    }
  }

  Future<void> _finalizeStream(String id) async {
    try {
      await stream.stopStream(id: id, deleteFiles: !_keepCacheAfterPlayback);
      if (mounted && !_disposed && !_closing) {
        ref.invalidate(cachedTorrentHashesProvider);
        ref.invalidate(cacheStatsProvider);
      }
    } catch (_) {
      debugPrint('stopStream failed');
    }
  }

  Future<void> _playNextEpisode() async {
    final next = _nextRequest;
    if (next == null || _disposed || _closing) return;
    _leaveScrobble();
    final saved = _persistProgress();
    final preloaded = _preloadedNextInfo;
    _preloadedNextInfo = null;
    _nextRequest = null;
    final previous = _info;
    final oldHash = _active.infoHash;
    final sameTorrent = (oldHash != null && oldHash == next.infoHash) ||
        (previous != null && preloaded != null && sharesTorrentWith(previous.id, [preloaded.id]));
    _poll?.cancel();
    _progressNotifier.value = null;
    _piecesNotifier.value = null;
    setState(() {
      _active = next;
      _info = null;
      _error = null;
      _nextCountdownSecs = null;
      _nextCountdownDismissed = false;
    });
    await _stopForTransition();
    await saved;
    await _start(next, previous: previous, preload: preloaded, sharedPack: sameTorrent);
  }

  String _mpvLangCodes(String label) => switch (label.toLowerCase()) {
        'spanish' => 'spa,es,eng,en',
        'french' => 'fra,fre,fr,eng,en',
        'german' => 'deu,ger,de,eng,en',
        'italian' => 'ita,it,eng,en',
        _ => 'eng,en',
      };

  /// libmpv cache, preferred audio language, passthrough & subtitle readability settings.
  /// mpv's fatal "can't open the video output" lines (e.g. no EGL context).
  static bool _isVideoOutputFailure(PlayerLog log) {
    if (log.level != 'fatal' && log.level != 'error') return false;
    final text = log.text.toLowerCase();
    return text.contains('initializing the selected video_out') ||
        text.contains('initializing the vo window') ||
        // No decoder / converter for this format (e.g. 10-bit HEVC without a
        // matching hardware decoder): no picture either.
        text.contains('could not initialize video chain');
  }

  Future<void> _tuneForStreaming() async {
    final platform = _player.platform;
    if (platform is NativePlayer) {
      final (backColor, borderSize, shadowOffset) = switch (_subtitleBackground) {
        'box' => ('#A6000000', '0', '0'),
        'none' => ('#00000000', '0.8', '1.5'),
        _ => ('#00000000', '2.5', '1'),
      };
      await Future.wait([
        // Phones and TVs: the torrent is already on disk and mpv has no writable
        // temp dir there ("Failed to create file cache"), so its cache stays in
        // memory; smaller on TVs, which have little of it.
        for (final p in streamCacheProperties(tv: isTvUi, diskCache: isDesktopHost).entries)
          platform.setProperty(p.key, p.value),
        for (final p in seekProperties.entries) platform.setProperty(p.key, p.value),
        platform.setProperty('network-timeout', '120'),
        platform.setProperty('alang', _mpvLangCodes(_preferredLanguage)),
        platform.setProperty('audio-delay', (_audioDelayMs / 1000).toStringAsFixed(2)),
        // A reused player can otherwise carry a numeric ID into the next file.
        if (_series.id != null) ...[
          platform.setProperty('aid', 'auto'),
          platform.setProperty('sid', _series.subtitlesOff ? 'no' : 'auto'),
        ],
        platform.setProperty('sub-scale', _subScale.toStringAsFixed(2)),
        platform.setProperty('sub-delay', _subDelaySecs.toStringAsFixed(2)),
        platform.setProperty('sub-speed', mpvSubSpeed(_subSpeed)),
        platform.setProperty('sub-color', _subtitleColor),
        platform.setProperty('sub-back-color', backColor),
        platform.setProperty('sub-border-size', borderSize),
        platform.setProperty('sub-shadow-offset', shadowOffset),
        if (_audioPassthrough) platform.setProperty('audio-spdif', 'ac3,eac3,dts,dts-hd,truehd'),
      ]);
      // `PHOENIX_MPV_OPTS=key=value;key=value` (testing, desktop): extra mpv
      // properties set last, e.g. to compare decoders (docs/TESTING.md). `;`
      // between them: mpv values often hold commas (`audio-spdif=ac3,eac3`).
      final extra = isDesktopHost ? Platform.environment['PHOENIX_MPV_OPTS'] : null;
      for (final kv in extra?.split(';') ?? const <String>[]) {
        final i = kv.indexOf('=');
        if (i > 0) await platform.setProperty(kv.substring(0, i).trim(), kv.substring(i + 1).trim());
      }
    }
  }

  /// mpv's counters added to each perf log line while this player plays.
  static const _perfProps = [
    'hwdec-current',
    'video-params/w',
    'video-params/h',
    'video-params/pixelformat',
    'container-fps',
    'estimated-vf-fps',
    'frame-drop-count',
    'decoder-frame-drop-count',
    'vo-delayed-frame-count',
    'mistimed-frame-count',
    'demuxer-cache-duration',
    'paused-for-cache',
  ];
  Future<String> Function()? _perfStats;
  DateTime? _perfSeekStart;

  /// `PHOENIX_PERF_LOG` (docs/TESTING.md): mpv's decoder, dropped and late
  /// frames on every perf log line, and a line with each seek's time.
  void _attachPerfStats() {
    final platform = _player.platform;
    if (!PerfProbe.enabled || platform is! NativePlayer || _perfStats != null) return;
    Future<String> stats() async {
      final out = StringBuffer('mpv');
      for (final p in _perfProps) {
        final v = await platform.getProperty(p, waitForInitialization: false);
        final n = double.tryParse(v);
        out.write(' $p=${n != null && v.contains('.') ? n.toStringAsFixed(2) : v}');
      }
      return out.toString();
    }

    _perfStats = stats;
    PerfProbe.mediaStats = stats;
    unawaited(platform.observeProperty('seeking', (v) async {
      if (v == 'yes') {
        _perfSeekStart ??= DateTime.now();
      } else if (v == 'no') {
        final start = _perfSeekStart;
        _perfSeekStart = null;
        if (start == null) return;
        final ms = DateTime.now().difference(start).inMilliseconds;
        final pos = await platform.getProperty('time-pos', waitForInitialization: false);
        PerfProbe.event('seek ${ms}ms to=$pos');
      }
    }));
  }

  /// Shows or hides the desktop stats panel; it reads mpv and the torrent only while shown.
  void _toggleStats() {
    _statsTimer?.cancel();
    _statsTimer = null;
    final show = !_statsVisible;
    setState(() => _statsVisible = show);
    if (!show) {
      _statsNotifier.value = null;
      return;
    }
    unawaited(_sampleStats());
    _statsTimer = Timer.periodic(const Duration(seconds: 1), (_) => unawaited(_sampleStats()));
  }

  bool _statsSampling = false;

  Future<void> _sampleStats() async {
    final platform = _player.platform;
    if (_statsSampling || _disposed || !_statsVisible || _castSession != null) return;
    if (platform is! NativePlayer) return;
    _statsSampling = true;
    try {
      final reading = await PlaybackStatsSampler(
        readProperty: (p) => platform.getProperty(p, waitForInitialization: false),
        readProgress: () {
          final id = _info?.id;
          return id == null ? null : stream.streamProgress(id: id);
        },
      ).sample();
      if (!_disposed && _statsVisible) _statsNotifier.value = reading;
    } finally {
      _statsSampling = false;
    }
  }

  /// Reads which parts of the playing file are downloaded (seek bar). Built-in playback only.
  void _refreshPieces() {
    final id = _info?.id;
    if (id == null || _castSession != null || _disposed) return;
    Uint8List? next;
    try {
      next = stream.streamPieces(id: id, slices: kSeekBarSlices);
    } catch (_) {
      return;
    }
    if (next != null && !listEquals(next, _piecesNotifier.value)) _piecesNotifier.value = next;
  }

  Future<void> _checkWaiting() async {
    if (_disposed) return;
    final waiting = await waitsForData(_player);
    if (!_disposed) _waiting.value = waiting;
  }

  void _refresh() {
    final id = _info?.id;
    if (id == null || _disposed || _closing) return;
    unawaited(_checkWaiting());
    final cast = _castSession;
    // The decoder may still have been opening at track-selection time.
    if (cast == null && _boost != DialogueBoost.off) unawaited(_dialogue?.refresh(_boost));
    if (cast != null && cast.device.kind != 'external') _syncTvCast(cast);
    // Sync live playback position from external players (VLC/mpv) and auto-close
    // the player screen + flush Continue Watching as soon as the external window exits.
    if (_castSession != null && _castSession!.device.kind == 'external') {
      try {
        final live = cast_api.activeCastSession();
        if (live == null) {
          // Recover the final polled timestamp preserved by Rust right when VLC/mpv exited.
          _absorbExternalSnapshot(cast_api.takeLastEndedCastSession());
          _castSession = null;
          unawaited(_closePlayer());
          return;
        }
        final prev = _castSession!;
        _absorbExternalSnapshot(live);
        final (extPos, extDur) = _currentPlaybackPosition();
        if (extDur > 0) {
          final action = _scrobbles.playingChanged(live.playing);
          if (action != null) _scrobble(action);
          if (!_savedExternalOnce && extPos >= kMinResumeSecs) {
            _savedExternalOnce = true;
            unawaited(_persistProgress());
          }
        }
        if (mounted &&
            (live.positionSecs != prev.positionSecs ||
                live.durationSecs != prev.durationSecs ||
                live.playing != prev.playing)) {
          setState(() => _castSession = live);
        }
      } catch (_) {
        debugPrint('external player poll failed');
      }
    }
    _ticks++;
    StreamProgress? progress;
    try {
      progress = stream.streamProgress(id: id);
    } catch (_) {}
    if (progress != null &&
        (_controlsVisible || _castSession != null || _drawerOpen) &&
        !_disposed &&
        mounted) {
      _progressNotifier.value = progress;
    }
    _refreshKillSwitch();
    if (_controlsVisible || _drawerOpen) _refreshPieces();
    if (progress != null && _castSession == null) {
      final state = _player.state;
      final reason = _stall.tick(
        downloaded: progress.downloaded,
        size: progress.size,
        peersLive: progress.peersLive,
        waiting: _waiting.value || state.duration == Duration.zero,
        // Checking existing data, or paused on purpose, isn't a stall.
        blocked: _killSwitchTripped ||
            progress.state == 'initializing' ||
            progress.state == 'paused',
      );
      // Also rebuild while the card is up so its seconds counter moves.
      if ((reason != _stallReason || reason != null) && mounted) {
        setState(() => _stallReason = reason);
      }
      if (_mediaOpened && state.duration == Duration.zero) unawaited(_openGivenUp(_info!, progress.downloaded));
      _tendBackup(playing: state.playing && !_waiting.value && state.duration > Duration.zero);
    }
    _tendPriority(
      waiting: _waiting.value || _player.state.duration == Duration.zero,
      allowed: _castSession == null,
    );
    final next = _nextRequest;
    // Download the next episode as soon as this one is fully on disk: from then on it
    // needs no bandwidth, so the next one downloads for free while this one plays.
    if (next != null &&
        _downloadNextEpisode &&
        _preloadedNextInfo == null &&
        progress != null &&
        progress.size > 0 &&
        progress.downloaded >= progress.size &&
        (_nextDownloadRetryAt == null || DateTime.now().isAfter(_nextDownloadRetryAt!))) {
      unawaited(_startNextEpisodeDownload(next));
    }
    final preloadedId = _preloadedNextInfo?.id;
    if (preloadedId != null && (_nextCountdownSecs != null || _playbackEnded)) {
      try {
        final p = stream.streamProgress(id: preloadedId);
        final pct = p.size > 0 ? (p.downloaded / p.size).clamp(0.0, 1.0) : 0.0;
        if (pct != _nextDownloadedPct && mounted) setState(() => _nextDownloadedPct = pct);
      } catch (_) {}
    }
    // Up Next card in the final 60 s (and after the end, see _onCompleted).
    if (next != null && _castSession == null && !_nextCountdownDismissed) {
      final dur = _player.state.duration.inSeconds;
      final pos = _localPosition.inSeconds;
      final remaining = dur - pos;
      if (dur > 90 && pos > 30 && remaining <= 60 && remaining > 0) {
        if (mounted && _nextCountdownSecs != remaining) {
          setState(() => _nextCountdownSecs = remaining);
        }
      } else if (_nextCountdownSecs != null && mounted) {
        setState(() => _nextCountdownSecs = null);
      }
    }
    if (_networkCasting) {
      _completion.onPositionSample(
        positionSecs: _castClock.positionSecs.round(),
        playing: _castSession?.playing ?? false,
      );
    } else if (!_lastPlaybackWasExternal) {
      final st = _player.state;
      _completion.onPositionSample(
        positionSecs: st.position.inSeconds,
        playing: st.playing && !_waiting.value && st.duration > Duration.zero,
      );
    }
    if (_ticks % 5 == 0) {
      unawaited(_persistProgress());
    }
  }

  Future<void> _persistProgress({bool forceCompleted = false}) async {
    if (_disposed || !mounted) return;
    final request = _active;
    final (rawPos, dur) = _currentPlaybackPosition();
    // Capture the entire immutable WatchProgressItem and completion payload
    // synchronously from the current request before any `await`, so an
    // immediate Next Episode or source switch cannot mix metadata across items.
    final snapshot = buildPlaybackProgressSnapshot<PlayRequest>(
      request: request,
      progressKey: request.progressKey,
      mediaSnapshot: request.mediaSnapshot,
      season: request.season,
      episode: request.episode,
      infoHash: request.infoHash,
      magnet: request.source.magnet,
      fileIndex: _chosenFileIndex ?? request.fileIndex ?? request.source.fileIndex,
      sourceLabel: sourceSummaryLabel(request.source),
      rawPositionSecs: rawPos,
      durationSecs: dur,
      minResumeSecs: kMinResumeSecs,
      lastSavedSignature: _lastSavedProgress,
      completionTracker: _completion,
      forceCompleted: forceCompleted,
    );
    if (snapshot == null) return;
    try {
      final result = await persistPlaybackProgress(
        snapshot: snapshot,
        completionTracker: _completion,
        recordCompletion: RustLib.instance.initialized
            ? (completion, durationSecs) => store_api.recordPlaybackCompletion(
                  scopeKey: completion.scopeKey,
                  sessionKey: completion.sessionKey,
                  watchedSecs: BigInt.from(completion.watchedSecs),
                  durationSecs: BigInt.from(durationSecs),
                )
            : null,
        saveProgress: _progressSaves.save,
      );
      if (!result.saved) return;
      if (snapshot.request == _active) _lastSavedProgress = snapshot.signature;
      final item = snapshot.item;
      // Past 90 % the store marks the title / episode watched: reload the
      // library once for it (or after a recorded replay), not on every later save.
      if ((item.positionSecs / item.durationSecs >= 0.90 && _libraryReloadedFor != item.key) ||
          result.recordedCompletion) {
        _libraryReloadedFor = item.key;
        final library = _library..reload();
        // An episode played to the end may finish the whole show.
        if (snapshot.request.season != null) unawaited(library.syncShowWatched(item.media.imdbId));
      }
    } catch (_) {
      debugPrint('persistProgress failed');
    }
  }

  /// Stops audio, saves resume progress, finalizes the torrent stream on disk,
  /// exits fullscreen, and closes the player.
  Future<void> _closePlayer() async {
    if (_closing) return;
    _mini.leave(closing: true);
    if (_lastPlaybackWasExternal) {
      try {
        _absorbExternalSnapshot(
          cast_api.activeCastSession() ?? cast_api.takeLastEndedCastSession(),
        );
      } catch (_) {}
    }
    _leaveScrobble();
    _closing = true;
    _streamFinalized = true;
    final saved = _persistProgress();
    _poll?.cancel();
    _openingTimer?.cancel();
    if (_castSession != null) {
      _castSession = null;
      try {
        await _casts.stop(_castOwner).timeout(const Duration(seconds: 2));
      } catch (_) {}
    }
    if (_isFullScreen || _enteredFullScreenHere) {
      setDesktopFullScreen(false);
      _isFullScreen = false;
    }
    try {
      await _player.stop();
    } catch (_) {}
    await saved;
    // Finalize (delete or pause) torrent stream AFTER players release file handles
    // and BEFORE invalidating cache providers, so Details never sees stale Cached badges.
    final id = _info?.id;
    if (id != null) {
      await _finalizeStream(id);
    }
    final preloadedId = _preloadedNextInfo?.id;
    if (preloadedId != null) {
      await _finalizeStream(preloadedId);
    }
    await _backup.drop();
    if (_priority.reset() == PriorityAction.release) _releasePriority();
    if (mounted) {
      ref.invalidate(cachedTorrentHashesProvider);
      ref.invalidate(cacheStatsProvider);
      closeOwnRoute(context);
    }
  }

  void _handleCanvasTap() {
    if (_drawerOpen) {
      _singleTapTimer?.cancel();
      _singleTapTimer = null;
      setState(() => _drawerOpen = false);
      _scheduleHideControls();
      _focusNode.requestFocus();
      return;
    }
    final isDouble = _canvasClicks.isSecondOn('player-canvas');
    if (_singleTapTimer != null) {
      _singleTapTimer!.cancel();
      _singleTapTimer = null;
      if (isDouble) {
        // Second consecutive, nearby click within 240 ms -> fullscreen without pausing!
        _toggleFullScreen();
        _focusNode.requestFocus();
        return;
      }
    }
    final tapPress = StrayClicks.instance.press;
    _singleTapTimer = Timer(const Duration(milliseconds: 240), () {
      _singleTapTimer = null;
      if (!mounted || _disposed || _closing || _drawerOpen) return;
      if (!(ModalRoute.isCurrentOf(context) ?? true)) return;
      if (tapPress != null && !identical(StrayClicks.instance.press, tapPress)) return;
      unawaited(_player.playOrPause());
      _showControls();
      _focusNode.requestFocus();
    });
  }

  /// Phones: a tap shows / hides the controls (there is no hover), it never
  /// pauses. Closes the subtitle panel first if it is open.
  void _handleTouchTap() {
    if (_drawerOpen) {
      setState(() => _drawerOpen = false);
      _scheduleHideControls();
      return;
    }
    if (_controlsVisible) {
      _hideControlsTimer?.cancel();
      setState(() => _controlsVisible = false);
    } else {
      _showControls();
    }
  }

  /// Phones: double tap on the left / right third seeks -10 s / +10 s, in
  /// the middle toggles play / pause.
  void _handleTouchDoubleTap() {
    final width = MediaQuery.sizeOf(context).width;
    if (_doubleTapX < width / 3) {
      _seekRelative(-10);
    } else if (_doubleTapX > width * 2 / 3) {
      _seekRelative(10);
    } else {
      unawaited(_player.playOrPause());
      _showControls();
    }
  }

  void _seekRelative(int seconds) {
    final platform = _player.platform;
    if (platform is NativePlayer) {
      // mpv adds a relative seek to one still running, so quick presses add up
      // (+10 +10 +10 = +30) even while a slow 4K seek hasn't landed; the
      // position media_kit last reported lags behind until it has.
      unawaited(platform.command(['seek', '$seconds', 'relative+exact']));
    } else {
      final target = _player.state.position + Duration(seconds: seconds);
      final max = _player.state.duration;
      final clamped = target < Duration.zero
          ? Duration.zero
          : (max > Duration.zero && target > max ? max : target);
      unawaited(_player.seek(clamped));
    }
    final abs = seconds.abs();
    final sign = seconds > 0 ? '+' : '-';
    final label = abs >= 60 && abs % 60 == 0 ? '$sign${abs ~/ 60}m' : '$sign${abs}s';
    _showOsd(label);
    _showControls();
  }

  void _handleWheelVolume(PointerScrollEvent event) {
    if (_drawerOpen || _info == null || _error != null || _castSession != null) return;
    final now = DateTime.now();
    if (_lastWheelVolumeAt != null && now.difference(_lastWheelVolumeAt!).inMilliseconds < 80) {
      return;
    }
    _lastWheelVolumeAt = now;
    _stepVolume(event.scrollDelta.dy < 0 ? 5.0 : -5.0);
  }

  /// Sets the player's own volume (0–200 %) and shows it.
  void _setVolume(double volume, {bool showControls = true}) {
    final vol = clampPlayerVolume(volume);
    if (vol > 0) _lastNonZeroVolume = vol;
    unawaited(_player.setVolume(vol));
    _showOsd(currentL10n.osdVolume(vol.round()));
    if (showControls) _showControls();
  }

  /// One wheel notch or key press of [delta] percent; stops at 100 % on the
  /// way into (or out of) the boost.
  void _stepVolume(double delta) => _setVolume(stepPlayerVolume(_player.state.volume, delta));

  /// Phones: a vertical swipe on the right half of the video sets the volume
  /// (up to 200 %), as in other phone players. Null = not a volume swipe.
  double? _swipeStartVolume;
  double _swipeStartY = 0;

  void _onVolumeSwipeStart(DragStartDetails d, double width) {
    final ok = _info != null && _error == null && _castSession == null && !_drawerOpen;
    _swipeStartVolume = ok && d.localPosition.dx > width / 2 ? _player.state.volume : null;
    _swipeStartY = d.localPosition.dy;
  }

  void _onVolumeSwipeUpdate(DragUpdateDetails d, double height) {
    final start = _swipeStartVolume;
    if (start == null) return;
    final vol = swipePlayerVolume(start, d.localPosition.dy - _swipeStartY, height);
    if ((vol - _player.state.volume).abs() < 0.5) return;
    _setVolume(vol, showControls: false);
  }

  /// Android: a hardware volume key the system had no use for (volume up at
  /// the system's maximum, volume down while boosted) moves the boost.
  void _onBoostKey(bool up) {
    if (_disposed || _castSession != null) return;
    _setVolume(hardwareKeyBoostVolume(_player.state.volume, up: up), showControls: false);
  }

  /// A TV remote (ADR 0019): with the controls hidden OK plays / pauses,
  /// Left / Right seek (held: scan), Up / Down bring up the controls with the
  /// focus on play / pause; while a control has the focus the remote moves
  /// between them like on any TV screen. Null = not a TV key, go on as usual.
  KeyEventResult? _onTvKey(KeyEvent event) {
    if (!isTvUi || _castSession != null || event is KeyUpEvent) return null;
    final key = event.logicalKey;
    final repeat = event is KeyRepeatEvent;
    final controlFocused = !_focusNode.hasPrimaryFocus && _focusNode.hasFocus;
    switch (tvPlayerKeyAction(key, controlFocused: controlFocused, repeat: repeat)) {
      case TvPlayerKey.playPause:
        if (_tvSeekTarget != null) {
          // OK while choosing a seek: go there now.
          _commitTvSeek();
          _showControls();
          return KeyEventResult.handled;
        }
        unawaited(_player.playOrPause());
        _showOsd(_player.state.playing ? currentL10n.osdPaused : currentL10n.osdPlaying);
        _showControls();
        return KeyEventResult.handled;
      case TvPlayerKey.seek:
        final secs = tvSeekSecs(key);
        if (secs != null) _tvScrub(secs.sign, repeat);
        return KeyEventResult.handled;
      case TvPlayerKey.showControls:
        _showControls();
        WidgetsBinding.instance.addPostFrameCallback((_) => _focusFirstControl());
        return KeyEventResult.handled;
      case TvPlayerKey.passThrough:
        // Keep the controls up while the remote is busy with them.
        if (controlFocused) _showControls();
        return controlFocused ? KeyEventResult.ignored : null;
      case TvPlayerKey.ignored:
        return KeyEventResult.handled;
    }
  }

  /// TV: moves the seek target one step back (-1) or ahead (+1); a held key
  /// takes bigger steps ([tvScanStepSecs]). The seek happens a moment after
  /// the last step, or at once on OK.
  void _tvScrub(int direction, bool repeat) {
    final now = DateTime.now();
    if (!repeat || _tvSeekHeldSince == null) _tvSeekHeldSince = now;
    final last = _lastTvSeek;
    if (repeat && last != null && now.difference(last) < const Duration(milliseconds: 180)) return;
    _lastTvSeek = now;
    final step = Duration(seconds: tvScanStepSecs(now.difference(_tvSeekHeldSince!)) * direction);
    final max = _player.state.duration;
    var target = (_tvSeekTarget ?? _player.state.position) + step;
    if (target < Duration.zero) target = Duration.zero;
    if (max > Duration.zero && target > max) target = max;
    setState(() => _tvSeekTarget = target);
    _tvSeekTimer?.cancel();
    _tvSeekTimer = Timer(const Duration(milliseconds: 700), _commitTvSeek);
    _showControls();
  }

  /// TV: seeks to the chosen target.
  void _commitTvSeek() {
    _tvSeekTimer?.cancel();
    final target = _tvSeekTarget;
    if (target == null || _disposed || !mounted) return;
    unawaited(_player.seek(target));
    setState(() => _tvSeekTarget = null);
    _scheduleHideControls();
  }

  /// Puts the remote's focus on the TV controls' play / pause button, or the
  /// bottom row's first control.
  void _focusFirstControl() {
    if (!mounted || !_controlsVisible) return;
    if (_tvPlayNode.context != null && _tvPlayNode.canRequestFocus) {
      _tvPlayNode.requestFocus();
      return;
    }
    final controls = tvFocusCandidates(_focusNode, except: _focusNode);
    if (controls.isEmpty) return;
    controls.sort((a, b) {
      final byRow = b.rect.bottom.round().compareTo(a.rect.bottom.round());
      return byRow != 0 ? byRow : a.rect.left.compareTo(b.rect.left);
    });
    // The lowest row, leftmost of the controls on it.
    final bottom = controls.first.rect.bottom;
    final row = controls.where((n) => (n.rect.bottom - bottom).abs() < 24).toList()
      ..sort((a, b) => a.rect.left.compareTo(b.rect.left));
    row.first.requestFocus();
  }

  /// Back on a TV drops a seek being chosen, closes the subtitle panel, then
  /// hides the controls, then leaves (true = it was handled here).
  bool _tvBack() {
    if (!isTvUi) return false;
    if (_tvSeekTarget != null) {
      // Back while choosing a seek: stay where the video is.
      _tvSeekTimer?.cancel();
      setState(() => _tvSeekTarget = null);
      _scheduleHideControls();
      return true;
    }
    if (_drawerOpen) {
      setState(() {
        _drawerOpen = false;
        _controlsVisible = true;
      });
      _scheduleHideControls();
      _focusNode.requestFocus();
      // Back to the button that opened the panel, once the controls take
      // focus again (they are excluded from focus while it is open).
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted && _tvTracksNode.context != null) _tvTracksNode.requestFocus();
      });
      return true;
    }
    if (_controlsVisible && _info != null && _error == null) {
      _hideControlsTimer?.cancel();
      setState(() => _controlsVisible = false);
      _focusNode.requestFocus();
      return true;
    }
    return false;
  }

  /// Height of the controls at the bottom while they show.
  double get _chromeHeight => _mini.showing ? 60 : isTvUi ? kTvPlayerChromeHeight : 132;

  /// Keeps subtitles above the controls while they show (applied after this
  /// frame: called from build).
  void _syncSubtitleLift(bool controlsVisible) {
    final player = MediaQuery.sizeOf(context);
    final lift = subtitleLift(
      controlsVisible: controlsVisible,
      chromeHeight: _chromeHeight,
      playerHeight: player.height,
      bottomInset: MediaQuery.viewPaddingOf(context).bottom,
    );
    final platform = _player.platform;
    if (isDesktopHost && platform is NativePlayer) {
      final w = _player.state.width ?? 0;
      final h = _player.state.height ?? 0;
      final margin = mpvSubMarginY(
        lift: lift,
        player: player,
        video: Size(w.toDouble(), h.toDouble()),
        cover: _cropToFill,
      );
      if (margin == _appliedSubMarginY) return;
      _appliedSubMarginY = margin;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (_disposed || !mounted || _appliedSubMarginY != margin) return;
        unawaited(platform.setProperty('sub-margin-y', '$margin').catchError((Object _) {}));
      });
      return;
    }
    if (lift == _appliedSubtitleLift) return;
    _appliedSubtitleLift = lift;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (_disposed || !mounted || _appliedSubtitleLift != lift) return;
      _videoKey.currentState?.setSubtitleViewPadding(
        EdgeInsets.fromLTRB(16, 0, 16, lift),
        duration: const Duration(milliseconds: 200),
      );
    });
  }

  /// TV chrome repaints: the position moved, play / pause or the length changed.
  late final Stream<Object?> _tvTicks = mergeTicks([
    _player.stream.position,
    _player.stream.playing,
    _player.stream.duration,
    _player.stream.buffer,
  ]);

  /// The TV subtitles & audio panel, from the player's live tracks.
  Widget _tvTracksPanel(DialogueBoost? boost) {
    final l = context.l10n;
    return StreamBuilder<Tracks>(
      stream: _player.stream.tracks,
      initialData: _player.state.tracks,
      builder: (context, tracksSnap) => StreamBuilder<Track>(
        stream: _player.stream.track,
        initialData: _player.state.track,
        builder: (context, activeSnap) {
          final tracks = tracksSnap.data ?? const Tracks();
          final active = activeSnap.data ?? Track();
          // media_kit says 'auto' until a manual pick; mpv knows what it chose.
          final facts = _trackFacts;
          final activeAudioId = active.audio.id == 'auto' ? facts.selectedAudioId : active.audio.id;
          final activeSubId = active.subtitle.id == 'auto' ? (facts.selectedSubId ?? 'no') : active.subtitle.id;
          final embedded = tracks.subtitle
              .where((t) => t.id != 'auto' && t.id != 'no')
              .where((t) => !facts.externalSubIds.contains(t.id))
              .toList();
          final audios = tracks.audio.where((t) => t.id != 'auto' && t.id != 'no').toList();
          void pickSub(SubtitleTrack track, {String? path}) => _selectLoadedSubtitle(track, path: path);
          final locals = localSubtitleTracks(tracks.subtitle, facts, _onlineSubKeys);
          final activeFile = activeSubtitleFileKey(active.subtitle, facts);

          final hasImdb = _active.imdbId != null && _active.imdbId!.isNotEmpty;
          return TvTracksPanel(
            audioDelayMs: _audioDelayMs,
            onChangeAudioDelay: _castSession == null ? _setAudioDelay : null,
            dialogueBoost: boost,
            onChangeDialogueBoost: _audioPassthrough ? null : ref.read(settingsProvider.notifier).setDialogueBoost,
            subtitles: [
              TvTrackOption(
                title: l.off,
                selected: activeSubId == 'no' && _activeOnlineSubId == null,
                onSelect: () => pickSub(SubtitleTrack.no()),
              ),
              for (final (i, t) in embedded.indexed)
                TvTrackOption(
                  title: describeTrack(number: i + 1, title: t.title, language: t.language, codec: t.codec, isAudio: false),
                  selected: _activeOnlineSubId == null && activeSubId == t.id,
                  onSelect: () => pickSub(t),
                ),
              for (final local in locals)
                TvTrackOption(
                  title: local.label,
                  subtitle: l.localSubtitle,
                  selected: _activeOnlineSubId == null && isActiveLocalSubtitle(local, activeFile, activeSubId),
                  onSelect: () => pickSub(local.track, path: local.path),
                ),
            ],
            showOnline: hasImdb,
            onlineLoading: _loadingOnlineSubs,
            online: [
              for (final sub in _onlineSubs)
                TvTrackOption(
                  title: sub.source == 'opensubtitles-com'
                      ? '${languageLabel(l, sub.languageName)} · OpenSubtitles.com'
                      : languageLabel(l, sub.languageName),
                  subtitle: sub.releaseName ?? sub.filename,
                  selected: _activeOnlineSubId == sub.id,
                  loading: _downloadingSubId == sub.id,
                  onSelect: () => _selectOnlineSubtitle(sub),
                ),
            ],
            onlineNote: _onlineSubsError ?? (_onlineSubs.isEmpty ? l.noOnlineSubtitles : null),
            onRefreshOnline: hasImdb ? () => _fetchOnlineSubtitles(_active) : null,
            audio: [
              for (final (i, a) in audios.indexed)
                TvTrackOption(
                  title: describeTrack(
                    number: i + 1,
                    title: a.title,
                    language: a.language,
                    codec: a.codec,
                    channels: a.channels,
                    channelCount: a.channelscount,
                  ),
                  selected: activeAudioId == a.id,
                  onSelect: () => _selectAudio(a),
                ),
            ],
            subScale: _subScale,
            subDelaySecs: _subDelaySecs,
            onChangeSubScale: (v) => unawaited(_setSubScale(v)),
            onChangeSubDelay: (v) => unawaited(_setSubDelay(v)),
            autoSync: _subtitleAutoSync,
          );
        },
      ),
    );
  }

  KeyEventResult _onKey(FocusNode node, KeyEvent event) {
    final tv = _onTvKey(event);
    if (tv != null) return tv;
    if (event is! KeyDownEvent) return KeyEventResult.ignored;
    final key = event.logicalKey;
    // ⌘ on macOS (Ctrl+arrows switch Spaces there), Ctrl elsewhere.
    final ctrl = isShortcutModifierPressed();
    final shift = HardwareKeyboard.instance.isShiftPressed;
    final seekSecs = seekKeySecs(key, ctrl: ctrl, shift: shift);
    if (_castSession != null) {
      // The video plays on the TV / in the external player: keys drive that.
      switch (remoteKeyAction(key)) {
        case RemoteKey.playPause:
          unawaited(_toggleCastPlayPause());
          return KeyEventResult.handled;
        case RemoteKey.seek:
          if (seekSecs != null) unawaited(_seekCastRelative(seekSecs.toDouble()));
          return KeyEventResult.handled;
        case RemoteKey.ignored:
          return KeyEventResult.handled;
        case RemoteKey.asUsual:
          break;
      }
    }
    if (seekSecs != null) {
      _seekRelative(seekSecs);
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.space) {
      unawaited(_player.playOrPause());
      _showOsd(_player.state.playing ? currentL10n.osdPaused : currentL10n.osdPlaying);
      _showControls();
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.arrowUp) {
      _stepVolume(10);
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.arrowDown) {
      _stepVolume(-10);
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.keyM) {
      if (_player.state.volume > 0) {
        _lastNonZeroVolume = _player.state.volume;
        unawaited(_player.setVolume(0));
        _showOsd(currentL10n.osdMuted);
      } else {
        final restored = _lastNonZeroVolume > 0 ? _lastNonZeroVolume : 100.0;
        unawaited(_player.setVolume(restored));
        _showOsd(currentL10n.osdVolume(restored.round()));
      }
      _showControls();
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.keyF) {
      _toggleFullScreen();
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.keyC) {
      _toggleCropToFill();
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.keyV) {
      _toggleSubtitlesQuick();
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.keyJ) {
      unawaited(_setPlaybackRate(_playbackRate - 0.25));
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.keyK) {
      unawaited(_setPlaybackRate(1.0));
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.keyL) {
      unawaited(_setPlaybackRate(_playbackRate + 0.25));
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.keyG) {
      unawaited(_setSubDelay(_subDelaySecs - 0.5));
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.keyH) {
      unawaited(_setSubDelay(_subDelaySecs + 0.5));
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.keyI && isDesktopHost && !isTvUi) {
      _toggleStats();
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.escape) {
      if (_mini.showing) {
        _toggleMini();
        return KeyEventResult.handled;
      }
      if (_drawerOpen) {
        setState(() => _drawerOpen = false);
        _scheduleHideControls();
        return KeyEventResult.handled;
      }
      if (_isFullScreen && isDesktopHost) {
        _toggleFullScreen();
        return KeyEventResult.handled;
      }
      unawaited(_closePlayer());
      return KeyEventResult.handled;
    }
    return KeyEventResult.ignored;
  }

  /// Keeps the screen on while playing here or casting to a device (not while an
  /// external player on this computer has the video: that player keeps it on).
  void _updateKeepAwake() {
    final cast = _castSessionValue;
    _keepAwake.set(
      !_disposed &&
          playerKeepsAwake(
            playingHere: _playingHere,
            castingToDevice: cast != null && cast.device.kind != 'external',
          ),
    );
  }

  @override
  void dispose() {
    _mini.leave(closing: true);
    SmoothWheel.resume();
    _openPlayers.remove(this);
    pauseTitleList(_openPlayers.isNotEmpty);
    _saveOnLeave.dispose();
    _keepAwake.set(false);
    if (identical(activePlayerSubtitleDropHandler, _subtitleDropCallback)) {
      activePlayerSubtitleDropHandler = null;
    }
    // Save progress BEFORE setting _disposed. `ref` is of no use here any more: it throws.
    if (!_closing) {
      _leaveScrobble();
      unawaited(_persistProgress());
    }
    _disposed = true;
    _closing = true;
    // A sync still reading audio for this video is no use any more (and costs a TV's CPU).
    if (_syncingSubs) subs_api.cancelSubtitleSync();
    if (_perfStats != null && identical(PerfProbe.mediaStats, _perfStats)) {
      PerfProbe.mediaStats = null;
    }
    _poll?.cancel();
    _statsTimer?.cancel();
    _openingTimer?.cancel();
    _castSubtitleSync?.cancel();
    _tvSeekTimer?.cancel();
    _tvPlayNode.dispose();
    _tvTracksNode.dispose();
    _hideControlsTimer?.cancel();
    _osdTimer?.cancel();
    _singleTapTimer?.cancel();
    _durationSub?.cancel();
    _completedSub?.cancel();
    _playingSub?.cancel();
    _bufferingSub?.cancel();
    _logSub?.cancel();
    _tracksSub?.cancel();
    _trackSub?.cancel();
    _volumeSub?.cancel();
    _volumeKeys.detach();
    final winId = _windowListenerId;
    if (winId != null) {
      try {
        WindowManager.instance.removeListener(winId);
      } catch (_) {}
    }
    if (_isFullScreen || _enteredFullScreenHere) {
      setDesktopFullScreen(false);
    }
    unawaited(exitMobilePlayerMode());
    if (_castSession != null) {
      unawaited(_casts.stop(_castOwner).catchError((Object _) {}));
    }
    // Always stop and dispose libmpv unconditionally (never call ref.read here!).
    unawaited(
      _player.stop().catchError((_) {}).whenComplete(() => _player.dispose().catchError((_) {})),
    );
    if (!_streamFinalized) {
      _streamFinalized = true;
      final id = _info?.id;
      if (id != null) {
        unawaited(_finalizeStream(id));
      }
      final preloadedId = _preloadedNextInfo?.id;
      if (preloadedId != null) {
        unawaited(_finalizeStream(preloadedId));
      }
    }
    unawaited(_backup.drop());
    if (_priority.reset() == PriorityAction.release) _releasePriority();
    _focusNode.dispose();
    _progressNotifier.dispose();
    _statsNotifier.dispose();
    _piecesNotifier.dispose();
    _waiting.dispose();
    super.dispose();
  }

  // Video moves under the player's popups: they keep a live blur.
  @override
  Widget build(BuildContext context) => PhoenixLiveBackdrop(child: _buildPlayer(context));

  Widget _buildPlayer(BuildContext context) {
    final boost = _drawerOpen && _castSession == null
        ? ref.watch(settingsProvider.select((s) => s.dialogueBoost))
        : null;
    final nextReq = _nextRequest;
    final hasNext = nextReq != null;
    final showChrome = _controlsVisible || _info == null || _error != null || _drawerOpen;
    final touchVolume = !isDesktopHost && !isTvUi;
    _syncSubtitleLift(showChrome);

    return PopScope(
      canPop: false,
      onPopInvokedWithResult: (didPop, _) {
        if (!didPop && !_tvBack()) {
          unawaited(_closePlayer());
        }
      },
      child: Focus(
        focusNode: _focusNode,
        autofocus: true,
        onKeyEvent: _onKey,
        child: MouseRegion(
          cursor: showChrome ? SystemMouseCursors.basic : SystemMouseCursors.none,
          onHover: (_) => _showControls(),
          child: Scaffold(
            backgroundColor: Colors.black,
            // PlayerStage = Stack(fit: StackFit.expand). A plain loose Stack sizes
            // itself from its non-positioned children; when the buffering slot
            // collapsed to SizedBox.shrink() the whole stage (and the Video under
            // Positioned.fill) was laid out at 0x0 → black screen with audio.
            body: PlayerStage(
              children: [
                // Video surface (single-click play/pause, double-click fullscreen, wheel volume)
                Positioned.fill(
                  child: Listener(
                    onPointerSignal: (event) {
                      if (event is PointerScrollEvent) _handleWheelVolume(event);
                    },
                    child: GestureDetector(
                      behavior: HitTestBehavior.opaque,
                      onTap: isDesktopHost ? _handleCanvasTap : _handleTouchTap,
                      onPanStart: _mini.showing ? (_) => _mini.drag() : null,
                      onDoubleTapDown:
                          isDesktopHost ? null : (d) => _doubleTapX = d.localPosition.dx,
                      onDoubleTap: isDesktopHost ? null : _handleTouchDoubleTap,
                      // Phones: swipe up / down on the right half for volume (to 200 %).
                      onVerticalDragStart: touchVolume
                          ? (d) => _onVolumeSwipeStart(d, MediaQuery.sizeOf(context).width)
                          : null,
                      onVerticalDragUpdate: touchVolume
                          ? (d) => _onVolumeSwipeUpdate(d, MediaQuery.sizeOf(context).height)
                          : null,
                      onVerticalDragEnd: touchVolume ? (_) => _swipeStartVolume = null : null,
                      child: RepaintBoundary(
                        // Direct decoder output on phones: a thin green line of the
                        // decoder's padding shows at the picture's edge, so the
                        // picture is zoomed just past it. TVs crop it exactly.
                        child: ClipRect(
                          child: Transform.scale(
                            scale: _directVideo ? directVideoEdgeTrim(tv: isAndroidTv) : 1,
                            child: Video(
                              key: _videoKey,
                              controller: _video,
                              subtitleViewConfiguration: _subtitleViewConfig(),
                              // [KeepAwake] owns it: media_kit's lets the screen sleep
                              // when a cast pauses the local player.
                              wakelock: false,
                              controls: null, // our own controls (media_kit's NoVideoControls is null)
                              fit: _cropToFill ? BoxFit.cover : BoxFit.contain,
                            ),
                          ),
                        ),
                      ),
                    ),
                  ),
                ),

              // Buffering spinner when stream is active and mpv is waiting on pieces
              if (_info != null && _error == null)
                ValueListenableBuilder<bool>(
                  valueListenable: _waiting,
                  builder: (_, waiting, _) {
                    if (!waiting) return const SizedBox.shrink();
                    return const Center(
                      child: SizedBox(
                        width: 40,
                        height: 40,
                        child: CircularProgressIndicator(
                          strokeWidth: 2.5,
                          color: PhoenixColors.accent,
                        ),
                      ),
                    );
                  },
                ),

              // Initial peer connection / error overlay
              if (_info == null || _error != null)
                Positioned.fill(child: _StartingOverlay(title: _active.title, error: _error)),

              // VPN kill switch holding torrents paused
              if (_killSwitchTripped)
                Positioned(
                  top: 60 + MediaQuery.viewPaddingOf(context).top,
                  left: 16,
                  right: 16,
                  child: Center(
                    child: _PlayerNotice(
                      icon: Icons.vpn_lock_rounded,
                      message: _killSwitchInterface != null
                          ? context.l10n.playerVpnDownNamed(_killSwitchInterface!)
                          : context.l10n.playerVpnDown,
                    ),
                  ),
                ),

              // Stalled stream: offer the next-best torrent for the same title/episode
              if (_stallReason != null && !_killSwitchTripped && _castSession == null)
                PlayerCorner(
                  bottom: showChrome ? _chromeHeight : 28,
                  child: StallCard(
                    reason: _stallReason!,
                    opening: _info == null,
                    failed: _error != null,
                    noSpace: _noSpace,
                    noDataSecs: _info == null ? _stall.openingSecs : _stall.noDataSecs,
                    fallback: _backup.source ?? _fallbackSource,
                    backup: _backup.state,
                    switching: _switchWhenReady,
                    onSwitch: _requestSwitch,
                    onDismiss: () {
                      // Keep waiting for this stream: the backup's data goes.
                      unawaited(_backup.drop());
                      setState(() {
                        _switchWhenReady = false;
                        _stall.dismiss();
                        _stallReason = null;
                      });
                    },
                  ),
                ),

              // Active Cast / External Player remote overlay
              if (_castSession != null && _info != null)
                Positioned.fill(
                  child: CastRemoteOverlay(
                    // The top bar (Back, title) stays over it: keep the card below.
                    topClearance: isTvUi
                        ? 0
                        : isDesktopHost
                            ? PhoenixMetrics.shellBarExtent
                            : _kPhoneTopBarHeight + MediaQuery.viewPaddingOf(context).top,
                    session: _castSession!,
                    progressListenable: _progressNotifier,
                    onOpenSubtitles: () => setState(() => _drawerOpen = true),
                    onTogglePlayPause: _toggleCastPlayPause,
                    onSeekRelative: _seekCastRelative,
                    onDisconnect: _stopCastingAndResumeLocal,
                  ),
                ),

              // Video output failed (GPU driver): explain instead of a black screen.
              if (_videoOutputFailed && !_videoOutputNoticeDismissed && _castSession == null)
                Positioned(
                  top: 64 + MediaQuery.viewPaddingOf(context).top,
                  left: 24 + MediaQuery.viewPaddingOf(context).left,
                  right: 24 + MediaQuery.viewPaddingOf(context).right,
                  child: Center(
                    child: _VideoOutputNotice(
                      message: _directVideo
                          ? context.l10n.videoDecodeUnsupported
                          : context.l10n.videoDriverUnsupported,
                      onDismiss: () => setState(() => _videoOutputNoticeDismissed = true),
                    ),
                  ),
                ),

              // Transient OSD pill, above the centered buffering spinner
              if (_osdMessage != null)
                Align(
                  alignment: const Alignment(0, -0.45),
                  child: IgnorePointer(
                    child: Container(
                      padding: const EdgeInsets.symmetric(horizontal: 18, vertical: 10),
                      decoration: BoxDecoration(
                        color: PhoenixColors.glassSmoke,
                        borderRadius: BorderRadius.circular(PhoenixRadius.pill),
                        border: Border.all(color: const Color(0x24FFFFFF)),
                      ),
                      child: Text(
                        _osdMessage!,
                        style: const TextStyle(
                          color: Colors.white,
                          fontSize: PhoenixType.bodyLarge,
                          fontWeight: FontWeight.w600,
                          fontFeatures: [FontFeature.tabularFigures()],
                        ),
                      ),
                    ),
                  ),
                ),

              // TOP CHROME BAR (TV: TvPlayerChrome below)
              if (_mini.showing && showChrome)
                Positioned(
                  left: 8,
                  right: 8,
                  bottom: 8,
                  child: Center(
                    child: PhoenixIsland(
                      children: [
                        PhoenixIconButton(
                          icon: Icons.open_in_full_rounded,
                          tooltip: context.l10n.restorePlayer,
                          onTap: _toggleMini,
                        ),
                        PhoenixIconButton(
                          icon: Icons.replay_10_rounded,
                          tooltip: context.l10n.back10s,
                          onTap: () => _seekRelative(-10),
                        ),
                        StreamBuilder<bool>(
                          stream: _player.stream.playing,
                          initialData: _player.state.playing,
                          builder: (context, snap) => PhoenixIconButton(
                            icon: snap.data == true ? Icons.pause_rounded : Icons.play_arrow_rounded,
                            tooltip: snap.data == true ? context.l10n.pause : context.l10n.play,
                            onTap: () => unawaited(_player.playOrPause()),
                          ),
                        ),
                        PhoenixIconButton(
                          icon: Icons.forward_10_rounded,
                          tooltip: context.l10n.forward10s,
                          onTap: () => _seekRelative(10),
                        ),
                        PhoenixIconButton(
                          icon: Icons.close_rounded,
                          tooltip: context.l10n.close,
                          onTap: () => unawaited(_closePlayer()),
                        ),
                      ],
                    ),
                  ),
                ),
              // Desktop stats panel (key I), under the top bar; never takes the mouse.
              if (_statsVisible && !isTvUi && !_mini.showing && _castSession == null)
                Positioned(
                  top: PhoenixMetrics.shellBarExtent + 8,
                  left: 16,
                  child: IgnorePointer(
                    child: ValueListenableBuilder<PlaybackStats?>(
                      valueListenable: _statsNotifier,
                      builder: (_, stats, _) => PlaybackStatsPanel(stats: stats),
                    ),
                  ),
                ),
              if (!isTvUi && !_mini.showing)
              Positioned(
                top: 0,
                left: 0,
                right: 0,
                child: AnimatedOpacity(
                  opacity: showChrome ? 1.0 : 0.0,
                  duration: const Duration(milliseconds: 200),
                  child: IgnorePointer(
                    ignoring: !showChrome,
                    child: DecoratedBox(
                      decoration: const BoxDecoration(
                        gradient: LinearGradient(
                          begin: Alignment.topCenter,
                          end: Alignment.bottomCenter,
                          colors: [Color(0x66000000), Color(0x1A000000), Colors.transparent],
                        ),
                      ),
                      // Desktop: the app's shared page bar (same Back, title and
                      // window buttons as every other screen).
                      child: isDesktopHost
                          ? DesktopDetailTopBar(
                              onBack: () => unawaited(_closePlayer()),
                              title: _active.title,
                              backTooltip: context.l10n.backEsc,
                              showWindowButtons: !_isFullScreen,
                              trailing: [
                                if (hasNext)
                                  PhoenixTextButton(
                                    icon: Icons.skip_next_rounded,
                                    label: context.l10n.nextEpisode,
                                    active: true,
                                    onTap: _playNextEpisode,
                                  ),
                                ValueListenableBuilder<StreamProgress?>(
                                  valueListenable: _progressNotifier,
                                  // While casting the cast card shows them.
                                  builder: (_, p, _) => p == null || _castSession != null
                                      ? const SizedBox.shrink()
                                      : _ProgressBadge(progress: p, margin: false),
                                ),
                              ],
                            )
                          : SafeArea(
                        bottom: false,
                        child: SizedBox(
                          height: _kPhoneTopBarHeight,
                          child: Row(
                            children: [
                              const SizedBox(width: 20),
                              // Back arrow + title: one frosted pill, one button.
                              Expanded(
                                child: Align(
                                  alignment: Alignment.centerLeft,
                                  child: _BackPill(
                                    title: _active.title,
                                    tooltip: context.l10n.backEsc,
                                    onTap: () => unawaited(_closePlayer()),
                                  ),
                                ),
                              ),
                              const SizedBox(width: 12),
                              if (hasNext)
                                Padding(
                                  padding: const EdgeInsets.only(right: 10),
                                  child: PhoenixTextButton(
                                    icon: Icons.skip_next_rounded,
                                    label: context.l10n.nextEpisode,
                                    active: true,
                                    onTap: _playNextEpisode,
                                  ),
                                ),
                              ValueListenableBuilder<StreamProgress?>(
                                valueListenable: _progressNotifier,
                                // While casting the cast card shows them.
                                builder: (_, p, _) => p == null || _castSession != null
                                    ? const SizedBox.shrink()
                                    : _ProgressBadge(progress: p),
                              ),
                              if (isDesktopHost && !_isFullScreen) const DesktopWindowButtons(),
                              if (!isDesktopHost || _isFullScreen) const SizedBox(width: 12),
                            ],
                          ),
                        ),
                      ),
                    ),
                  ),
                ),
              ),

              // TV: its own controls for the remote (ADR 0019)
              if (isTvUi && _info != null && _error == null && _castSession == null)
                Positioned.fill(
                  child: TvPlayerChrome(
                    visible: showChrome && !_drawerOpen,
                    title: _active.title,
                    read: () => TvPlaybackClock(
                      position: _player.state.position,
                      duration: _player.state.duration,
                      buffer: _player.state.buffer,
                      pieces: _piecesNotifier.value,
                      playing: _player.state.playing,
                    ),
                    ticks: _tvTicks,
                    pendingSeek: _tvSeekTarget,
                    status: ValueListenableBuilder<StreamProgress?>(
                      valueListenable: _progressNotifier,
                      builder: (_, p, _) =>
                          p == null ? const SizedBox.shrink() : _ProgressBadge(progress: p, margin: false),
                    ),
                    playFocusNode: _tvPlayNode,
                    tracksFocusNode: _tvTracksNode,
                    onPlayPause: () {
                      if (_tvSeekTarget != null) {
                        _commitTvSeek();
                      } else {
                        unawaited(_player.playOrPause());
                      }
                      _showControls();
                    },
                    onScrub: _tvScrub,
                    onSeekRelative: _seekRelative,
                    onOpenTracks: () {
                      _hideControlsTimer?.cancel();
                      setState(() => _drawerOpen = true);
                    },
                    onInteract: _showControls,
                    onNextEpisode: hasNext ? () => unawaited(_playNextEpisode()) : null,
                    onOtherSource: _stallReason != null && (_backup.source ?? _fallbackSource) != null
                        ? () => _requestSwitch((_backup.source ?? _fallbackSource)!)
                        : null,
                  ),
                ),

              // BOTTOM CINEMA NOIR TRANSPORT BAR
              if (!isTvUi && !_mini.showing && _info != null && _error == null && _castSession == null)
                Positioned(
                  left: 0,
                  right: 0,
                  bottom: 0,
                  child: AnimatedOpacity(
                    opacity: showChrome ? 1.0 : 0.0,
                    duration: const Duration(milliseconds: 200),
                    child: IgnorePointer(
                      ignoring: !showChrome,
                      child: _BottomTransportBar(
                        player: _player,
                        pieces: _piecesNotifier,
                        liveUpdates: showChrome,
                        isFullScreen: _isFullScreen,
                        drawerOpen: _drawerOpen,
                        castActive: _castSession != null,
                        playbackRate: _playbackRate,
                        cropToFill: _cropToFill,
                        onSeekRelative: _seekRelative,
                        onChangePlaybackRate: (r) => unawaited(_setPlaybackRate(r)),
                        onToggleCropToFill: _toggleCropToFill,
                        onToggleMute: () {
                          if (_player.state.volume > 0) {
                            _lastNonZeroVolume = _player.state.volume;
                            unawaited(_player.setVolume(0));
                          } else {
                            unawaited(
                              _player.setVolume(_lastNonZeroVolume > 0 ? _lastNonZeroVolume : 100),
                            );
                          }
                        },
                        onVolumeChanged: (v) {
                          if (v > 0) _lastNonZeroVolume = v;
                          unawaited(_player.setVolume(v));
                        },
                        onToggleSubtitlesDrawer: () {
                          setState(() => _drawerOpen = !_drawerOpen);
                          if (_drawerOpen) {
                            _hideControlsTimer?.cancel();
                          } else {
                            _scheduleHideControls();
                          }
                        },
                        onOpenCast: _openCastPicker,
                        onToggleFullScreen: isDesktopHost ? _toggleFullScreen : null,
                        onToggleMini: isDesktopHost && !(Platform.isMacOS && _isFullScreen) ? _toggleMini : null,
                        onInteract: () {
                          _showControls();
                          _focusNode.requestFocus();
                        },
                      ),
                    ),
                  ),
                ),

              // UP NEXT COUNTDOWN CARD (final 60s of an episode)
              if (!_mini.showing && (_nextCountdownSecs != null || _playbackEnded) &&
                  !_nextCountdownDismissed &&
                  hasNext &&
                  !_drawerOpen &&
                  _castSession == null)
                PlayerCorner(
                  right: true,
                  bottom: showChrome ? _chromeHeight : 28,
                  child: UpNextCard(
                    title: nextReq.title,
                    downloadedPct: _preloadedNextInfo == null ? null : _nextDownloadedPct,
                    onPlayNow: () => unawaited(_playNextEpisode()),
                    onDismiss: () => setState(() {
                      _nextCountdownDismissed = true;
                      _nextCountdownSecs = null;
                    }),
                  ),
                ),

              // TV: subtitles & audio as a full-height panel for the remote
              if (_drawerOpen && isTvUi)
                Positioned(top: 0, right: 0, bottom: 0, width: 400, child: _tvTracksPanel(boost)),

              // SUBTITLES & AUDIO SIDE PANEL
              if (_drawerOpen && !isTvUi)
                Positioned(
                  top: 56 + MediaQuery.viewPaddingOf(context).top,
                  right: 16 + MediaQuery.viewPaddingOf(context).right,
                  bottom: 124 + MediaQuery.viewPaddingOf(context).bottom,
                  width: (MediaQuery.sizeOf(context).width - 32).clamp(240.0, 356.0),
                  child: _AudioSubtitlePanel(
                    player: _player,
                    dialogueBoost: boost,
                    onChangeDialogueBoost: _audioPassthrough ? null : ref.read(settingsProvider.notifier).setDialogueBoost,
                    onlineSubs: _onlineSubs,
                    loadingOnline: _loadingOnlineSubs,
                    onlineError: _onlineSubsError,
                    activeOnlineId: _activeOnlineSubId,
                    trackFacts: _trackFacts,
                    downloadingId: _downloadingSubId,
                    hasImdbId: _active.imdbId != null && _active.imdbId!.isNotEmpty,
                    subDelaySecs: _subDelaySecs,
                    subScale: _subScale,
                    autoSync: _subtitleAutoSync,
                    onRefreshOnline: () => _fetchOnlineSubtitles(_active),
                    onSelectOnline: _selectOnlineSubtitle,
                    onSelectEmbeddedSub: _selectLoadedSubtitle,
                    onlineSubKeys: _onlineSubKeys,
                    onSelectLocalSub: (local) => _selectLoadedSubtitle(local.track, path: local.path),
                    onOpenSubtitleFile: isDesktopHost ? () => unawaited(_openSubtitleFile()) : null,
                    onSelectAudio: _selectAudio,
                    audioDelayMs: _audioDelayMs,
                    onChangeAudioDelay: _castSession == null ? _setAudioDelay : null,
                    onChangeSubDelay: _setSubDelay,
                    onChangeSubScale: _setSubScale,
                    onChangeVolume: (v) => _setVolume(v, showControls: false),
                    onClose: () {
                      setState(() => _drawerOpen = false);
                      _scheduleHideControls();
                      _focusNode.requestFocus();
                    },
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

/// Full-bleed layer stack for the player: the video and every overlay always
/// get the whole screen, no matter which overlays are currently collapsed.
///
/// Uses [StackFit.expand] so the stage never shrinks to the size of a
/// non-positioned child (e.g. a hidden spinner's `SizedBox.shrink()`), which
/// previously laid the `Video` out at 0x0 and showed a black screen.
class PlayerStage extends StatelessWidget {
  const PlayerStage({super.key, required this.children});

  final List<Widget> children;

  @override
  Widget build(BuildContext context) {
    return Stack(fit: StackFit.expand, children: children);
  }
}

class _BottomTransportBar extends StatelessWidget {
  const _BottomTransportBar({
    required this.player,
    required this.pieces,
    required this.liveUpdates,
    required this.isFullScreen,
    required this.drawerOpen,
    required this.castActive,
    required this.playbackRate,
    required this.cropToFill,
    required this.onSeekRelative,
    required this.onChangePlaybackRate,
    required this.onToggleCropToFill,
    required this.onToggleMute,
    required this.onVolumeChanged,
    required this.onToggleSubtitlesDrawer,
    required this.onOpenCast,
    required this.onToggleFullScreen,
    required this.onToggleMini,
    required this.onInteract,
  });

  final Player player;

  /// Downloaded parts of the playing file, for the scrub bar.
  final ValueListenable<Uint8List?> pieces;
  final bool liveUpdates;
  final bool isFullScreen;
  final bool drawerOpen;
  final bool castActive;
  final double playbackRate;
  final bool cropToFill;
  final ValueChanged<int> onSeekRelative;
  final ValueChanged<double> onChangePlaybackRate;
  final VoidCallback onToggleCropToFill;
  final VoidCallback onToggleMute;
  final ValueChanged<double> onVolumeChanged;
  final VoidCallback onToggleSubtitlesDrawer;
  final VoidCallback onOpenCast;
  final VoidCallback? onToggleFullScreen;
  final VoidCallback? onToggleMini;
  final VoidCallback onInteract;


  /// Current playback rate as one of the menu choices (null = a custom rate).
  double? get _rateChoice => _rates.where((r) => (playbackRate - r).abs() < 0.01).firstOrNull;

  static const _rates = [0.5, 0.75, 1.0, 1.25, 1.5, 2.0];

  Widget _timeText(String text) => Text(
        text,
        style: const TextStyle(
          color: PhoenixColors.textPrimary,
          fontSize: PhoenixType.small,
          fontWeight: FontWeight.w600,
          fontFeatures: [FontFeature.tabularFigures()],
          shadows: [Shadow(color: Color(0x99000000), blurRadius: 8)],
        ),
      );

  /// Elapsed (left) and total (right) around the scrubber; frozen while the
  /// controls are hidden so position ticks don't rebuild them.
  Widget _times(Widget Function(Duration pos, Duration dur) build) {
    if (!liveUpdates) return build(player.state.position, player.state.duration);
    return StreamBuilder<Duration>(
      stream: player.stream.position,
      initialData: player.state.position,
      builder: (_, posSnap) => StreamBuilder<Duration>(
        stream: player.stream.duration,
        initialData: player.state.duration,
        builder: (_, durSnap) => build(posSnap.data ?? Duration.zero, durSnap.data ?? Duration.zero),
      ),
    );
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final customRate = (playbackRate - 1.0).abs() > 0.01;

    final playback = PhoenixIsland(
      children: [
        StreamBuilder<bool>(
          stream: player.stream.playing,
          initialData: player.state.playing,
          builder: (_, snap) {
            final playing = snap.data ?? false;
            return PhoenixIconButton(
              icon: playing ? Icons.pause_rounded : Icons.play_arrow_rounded,
              iconSize: 26,
              tooltip: playing ? l.pauseSpace : l.playSpace,
              onTap: () {
                unawaited(player.playOrPause());
                onInteract();
              },
            );
          },
        ),
        PhoenixIconButton(icon: Icons.replay_10_rounded, tooltip: l.back10s, onTap: () => onSeekRelative(-10)),
        PhoenixIconButton(icon: Icons.forward_10_rounded, tooltip: l.forward10s, onTap: () => onSeekRelative(10)),
        // Volume (desktop only: phones use the hardware volume keys).
        if (isDesktopHost)
          StreamBuilder<double>(
            stream: player.stream.volume,
            initialData: player.state.volume,
            builder: (_, snap) {
              final vol = clampPlayerVolume(snap.data ?? kNormalPlayerVolume);
              final boosted = isBoostedVolume(vol);
              return Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  PhoenixIconButton(
                    icon: vol <= 0.1
                        ? Icons.volume_off_rounded
                        : vol < 50
                            ? Icons.volume_down_rounded
                            : Icons.volume_up_rounded,
                    tooltip: l.muteM,
                    onTap: () {
                      onToggleMute();
                      onInteract();
                    },
                  ),
                  // 0–200 %: the middle mark is 100 %, past it the boost
                  // (tinted, as in other players) amplifies the sound.
                  Tooltip(
                    message: l.osdVolume(vol.round()),
                    child: SizedBox(
                      width: 112,
                      child: Stack(
                        alignment: Alignment.center,
                        children: [
                          // Under the slider: the thumb covers it at 100 %.
                          const IgnorePointer(
                            child: SizedBox(
                              width: 2,
                              height: 9,
                              child: ColoredBox(color: Color(0x66FFFFFF)),
                            ),
                          ),
                          SliderTheme(
                            data: SliderTheme.of(context).copyWith(
                              trackHeight: 3,
                              thumbShape: const RoundSliderThumbShape(enabledThumbRadius: 6),
                              overlayShape: const RoundSliderOverlayShape(overlayRadius: 12),
                              activeTrackColor: boosted ? PhoenixColors.mediumYellow : Colors.white,
                              inactiveTrackColor: const Color(0x33FFFFFF),
                              thumbColor: boosted ? PhoenixColors.mediumYellow : Colors.white,
                              overlayColor: const Color(0x1FFFFFFF),
                            ),
                            child: Slider(
                              value: vol,
                              min: 0,
                              max: kMaxPlayerVolume,
                              onChanged: (v) {
                                onVolumeChanged(snapPlayerVolume(v));
                                onInteract();
                              },
                            ),
                          ),
                        ],
                      ),
                    ),
                  ),
                  const SizedBox(width: 6),
                ],
              );
            },
          ),
      ],
    );

    return LayoutBuilder(
      builder: (context, constraints) {
        // Narrow windows / phones: the Audio & subtitles button drops its label.
        final compact = constraints.maxWidth < 760;
        final options = PhoenixIsland(
          children: [
            PhoenixMenuButton<double>(
              tooltip: l.playbackSpeedTooltip,
              width: 120,
              selected: _rateChoice,
              onSelected: onChangePlaybackRate,
              items: [for (final r in _rates) PhoenixMenuItem(value: r, label: formatPlaybackRate(r))],
              child: PhoenixTextButton(label: formatPlaybackRate(playbackRate), active: customRate),
            ),
            PhoenixIconButton(
              icon: cropToFill ? Icons.fit_screen_rounded : Icons.aspect_ratio_rounded,
              iconSize: 20,
              tooltip: cropToFill ? l.fitToScreenC : l.cropToFillC,
              onTap: onToggleCropToFill,
            ),
            if (compact)
              PhoenixIconButton(
                icon: Icons.subtitles_outlined,
                iconSize: 20,
                tooltip: l.audioAndSubtitles,
                active: drawerOpen,
                onTap: onToggleSubtitlesDrawer,
              )
            else
              PhoenixTextButton(
                icon: Icons.subtitles_outlined,
                label: l.audioAndSubtitles,
                active: drawerOpen,
                onTap: onToggleSubtitlesDrawer,
              ),
            PhoenixIconButton(
              icon: castActive ? Icons.cast_connected_rounded : Icons.cast_rounded,
              iconSize: 20,
              tooltip: l.castToTvTooltip,
              onTap: onOpenCast,
            ),
            if (onToggleMini != null)
              PhoenixIconButton(
                icon: Icons.picture_in_picture_alt_rounded,
                iconSize: 20,
                tooltip: l.miniPlayer,
                onTap: onToggleMini!,
              ),
            if (onToggleFullScreen != null)
              PhoenixIconButton(
                icon: isFullScreen ? Icons.fullscreen_exit_rounded : Icons.fullscreen_rounded,
                iconSize: 22,
                tooltip: isFullScreen ? l.exitFullscreenF : l.fullscreenF,
                onTap: onToggleFullScreen!,
              ),
          ],
        );

        // No bar box: a soft fade from the bottom edge carries the scrubber,
        // and the buttons sit in two small frosted islands (like the app's
        // top bar).
        return DecoratedBox(
          decoration: const BoxDecoration(
            gradient: LinearGradient(
              begin: Alignment.bottomCenter,
              end: Alignment.topCenter,
              stops: [0.0, 0.45, 1.0],
              colors: [Color(0x73000000), Color(0x26000000), Color(0x00000000)],
            ),
          ),
          child: SafeArea(
            top: false,
            child: Padding(
              padding: const EdgeInsets.fromLTRB(24, 56, 24, 20),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Row(
                    children: [
                      _times((pos, _) => _timeText(formatTimestamp(pos.inSeconds))),
                      const SizedBox(width: 14),
                      // Scrub bar (detaches live position/buffer streams while hidden)
                      Expanded(
                        child: _CinemaScrubBar(
                          player: player,
                          pieces: pieces,
                          liveUpdates: liveUpdates,
                          onInteract: onInteract,
                        ),
                      ),
                      const SizedBox(width: 14),
                      // Keep wall time moving even while paused or waiting for pieces.
                      StreamBuilder<Object?>(
                        stream: liveUpdates
                            ? mergeTicks([
                                player.stream.position,
                                player.stream.duration,
                                Stream<int>.periodic(const Duration(seconds: 5), (i) => i),
                              ])
                            : null,
                        builder: (context, _) {
                          final dur = player.state.duration;
                          final end = playbackEndsAt(DateTime.now(), player.state.position, dur, playbackRate);
                          return _timeText([
                            formatTimestamp(dur.inSeconds),
                            if (end != null) l.tvPlayerEndsAt(TimeOfDay.fromDateTime(end).format(context)),
                          ].join('  ·  '));
                        },
                      ),
                    ],
                  ),
                  const SizedBox(height: 10),
                  Row(
                    children: [
                      playback,
                      const Spacer(),
                      options,
                    ],
                  ),
                ],
              ),
            ),
          ),
        );
      },
    );
  }
}

class _CinemaScrubBar extends StatefulWidget {
  const _CinemaScrubBar({
    required this.player,
    required this.pieces,
    required this.liveUpdates,
    required this.onInteract,
  });

  final Player player;

  /// Downloaded parts of the file, drawn under mpv's read-ahead buffer.
  final ValueListenable<Uint8List?> pieces;
  final bool liveUpdates;
  final VoidCallback onInteract;

  @override
  State<_CinemaScrubBar> createState() => _CinemaScrubBarState();
}

class _CinemaScrubBarState extends State<_CinemaScrubBar> {
  double? _draggingFraction;
  double? _hoverFraction;

  Widget _buildBar(Duration position, Duration duration, Duration buffer) {
    final durMs = duration.inMilliseconds;
    final posMs = position.inMilliseconds;
    final bufMs = buffer.inMilliseconds;
    final played =
        _draggingFraction ?? (durMs > 0 ? (posMs / durMs).clamp(0.0, 1.0) : 0.0);
    final buffered = durMs > 0 ? (bufMs / durMs).clamp(0.0, 1.0) : 0.0;

    return LayoutBuilder(
      builder: (_, constraints) {
        final w = constraints.maxWidth.clamp(1.0, double.infinity);
        double fractionFor(double dx) => (dx / w).clamp(0.0, 1.0);
        void commitSeek(double f) {
          if (durMs > 0) {
            unawaited(
              widget.player.seek(Duration(milliseconds: (durMs * f).round())),
            );
          }
        }

        final active = _hoverFraction != null || _draggingFraction != null;
        final previewFrac = _draggingFraction ?? _hoverFraction;
        final railHeight = active ? 6.0 : 4.0;

        return MouseRegion(
          cursor: SystemMouseCursors.click,
          onHover: (e) => setState(() => _hoverFraction = fractionFor(e.localPosition.dx)),
          onExit: (_) => setState(() => _hoverFraction = null),
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            // On release, not press: a press that turns into a drag would seek
            // twice (here and at the drag's end), and a 4K seek isn't free.
            onTapUp: (d) {
              final f = fractionFor(d.localPosition.dx);
              commitSeek(f);
              widget.onInteract();
            },
            onHorizontalDragStart: (d) {
              setState(() => _draggingFraction = fractionFor(d.localPosition.dx));
              widget.onInteract();
            },
            onHorizontalDragUpdate: (d) {
              setState(() => _draggingFraction = fractionFor(d.localPosition.dx));
              widget.onInteract();
            },
            onHorizontalDragEnd: (_) {
              final f = _draggingFraction;
              setState(() => _draggingFraction = null);
              if (f != null) commitSeek(f);
            },
            child: SizedBox(
              height: 28,
              child: Stack(
                clipBehavior: Clip.none,
                alignment: Alignment.centerLeft,
                children: [
                  if (previewFrac != null && durMs > 0)
                    Positioned(
                      left: (previewFrac * w - 30).clamp(0.0, (w - 60).clamp(0.0, w)),
                      top: -30,
                      child: PhoenixGlass(
                        tone: GlassTone.island,
                        radius: PhoenixRadius.pill,
                        blur: true,
                        shadow: false,
                        child: Padding(
                        padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
                        child: Text(
                          formatTimestamp(((durMs * previewFrac) / 1000).round()),
                          style: const TextStyle(
                            color: Colors.white,
                            fontSize: PhoenixType.caption,
                            fontWeight: FontWeight.w600,
                            fontFeatures: [FontFeature.tabularFigures()],
                          ),
                        ),
                      ),
                      ),
                    ),
                  // Animate only the rail height on hover; widths update directly without
                  // spawning a new implicit animation tween on every mpv position tick.
                  AnimatedContainer(
                    duration: const Duration(milliseconds: 100),
                    height: railHeight,
                    width: w,
                    child: Stack(
                      fit: StackFit.expand,
                      alignment: Alignment.centerLeft,
                      children: [
                        DecoratedBox(
                          decoration: BoxDecoration(
                            color: PhoenixColors.seekTrackShade,
                            borderRadius: BorderRadius.circular(PhoenixRadius.pill),
                          ),
                        ),
                        DecoratedBox(
                          decoration: BoxDecoration(
                            color: const Color(0x33FFFFFF),
                            borderRadius: BorderRadius.circular(PhoenixRadius.pill),
                          ),
                        ),
                        // On disk (green), under what the player has read ahead (white).
                        ValueListenableBuilder<Uint8List?>(
                          valueListenable: widget.pieces,
                          builder: (_, pieces, _) => pieces == null
                              ? const SizedBox.shrink()
                              : DownloadedPartsRail(slices: pieces, color: PhoenixColors.seekDownloaded),
                        ),
                        Align(
                          alignment: Alignment.centerLeft,
                          child: Container(
                            width: w * buffered,
                            decoration: BoxDecoration(
                              color: PhoenixColors.seekBuffered,
                              borderRadius: BorderRadius.circular(PhoenixRadius.pill),
                            ),
                          ),
                        ),
                        Align(
                          alignment: Alignment.centerLeft,
                          child: Container(
                            width: w * played,
                            decoration: BoxDecoration(
                              color: PhoenixColors.accent,
                              borderRadius: BorderRadius.circular(PhoenixRadius.pill),
                            ),
                          ),
                        ),
                      ],
                    ),
                  ),
                  if (active)
                    Positioned(
                      left: (w * played - 6).clamp(0.0, (w - 12).clamp(0.0, w)),
                      child: Container(
                        width: 12,
                        height: 12,
                        decoration: const BoxDecoration(
                          shape: BoxShape.circle,
                          color: Colors.white,
                          boxShadow: [
                            BoxShadow(color: Color(0x99000000), blurRadius: 6),
                          ],
                        ),
                      ),
                    ),
                ],
              ),
            ),
          ),
        );
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    if (!widget.liveUpdates) {
      return _buildBar(
        widget.player.state.position,
        widget.player.state.duration,
        widget.player.state.buffer,
      );
    }
    return StreamBuilder<Duration>(
      stream: widget.player.stream.position,
      initialData: widget.player.state.position,
      builder: (_, posSnap) {
        return StreamBuilder<Duration>(
          stream: widget.player.stream.duration,
          initialData: widget.player.state.duration,
          builder: (_, durSnap) {
            return StreamBuilder<Duration>(
              stream: widget.player.stream.buffer,
              initialData: widget.player.state.buffer,
              builder: (_, bufSnap) => _buildBar(
                posSnap.data ?? Duration.zero,
                durSnap.data ?? Duration.zero,
                bufSnap.data ?? Duration.zero,
              ),
            );
          },
        );
      },
    );
  }
}

class _AudioSubtitlePanel extends StatefulWidget {
  const _AudioSubtitlePanel({
    required this.player,
    required this.dialogueBoost,
    required this.onChangeDialogueBoost,
    required this.onlineSubs,
    required this.loadingOnline,
    required this.onlineError,
    required this.activeOnlineId,
    required this.downloadingId,
    required this.hasImdbId,
    required this.trackFacts,
    required this.subDelaySecs,
    required this.subScale,
    required this.autoSync,
    required this.onRefreshOnline,
    required this.onSelectOnline,
    required this.onSelectEmbeddedSub,
    required this.onlineSubKeys,
    required this.onSelectLocalSub,
    required this.onOpenSubtitleFile,
    required this.onSelectAudio,
    required this.audioDelayMs,
    required this.onChangeAudioDelay,
    required this.onChangeSubDelay,
    required this.onChangeSubScale,
    required this.onChangeVolume,
    required this.onClose,
  });

  final Player player;
  final DialogueBoost? dialogueBoost;
  final ValueChanged<DialogueBoost>? onChangeDialogueBoost;
  final List<SubtitleItem> onlineSubs;
  final bool loadingOnline;
  final String? onlineError;
  final String? activeOnlineId;
  final String? downloadingId;
  final bool hasImdbId;
  final MpvTrackFacts trackFacts;
  final double subDelaySecs;
  final double subScale;
  final SubtitleAutoSync autoSync;
  final VoidCallback onRefreshOnline;
  final ValueChanged<SubtitleItem> onSelectOnline;
  final ValueChanged<SubtitleTrack> onSelectEmbeddedSub;

  /// Downloaded online subtitles ([subtitlePathKey]s), left out of the Local list.
  final Set<String> onlineSubKeys;
  final ValueChanged<LocalSubtitle> onSelectLocalSub;

  /// Opens a file picker for a subtitle file; null where there is none (phones).
  final VoidCallback? onOpenSubtitleFile;
  final ValueChanged<AudioTrack> onSelectAudio;
  final int audioDelayMs;
  final ValueChanged<num>? onChangeAudioDelay;
  final ValueChanged<double> onChangeSubDelay;
  final ValueChanged<double> onChangeSubScale;

  /// Phones: the Audio tab's volume row (0–200 %).
  final ValueChanged<double> onChangeVolume;
  final VoidCallback onClose;

  @override
  State<_AudioSubtitlePanel> createState() => _AudioSubtitlePanelState();
}

class _AudioSubtitlePanelState extends State<_AudioSubtitlePanel> {
  int _tab = 0; // 0 = Subtitles, 1 = Audio, 2 = Sync & Size

  @override
  Widget build(BuildContext context) {
    return PhoenixFrost(
      radius: PhoenixRadius.xl,
      sigma: 30,
      dark: true,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          // Header + tabs
          Padding(
            padding: const EdgeInsets.fromLTRB(14, 12, 8, 8),
            child: PanelTabs(selected: _tab, onSelect: (i) => setState(() => _tab = i), onClose: widget.onClose),
          ),
          const Divider(height: 1, color: PhoenixColors.borderSubtle),
          Expanded(
            child: StreamBuilder<Tracks>(
              stream: widget.player.stream.tracks,
              initialData: widget.player.state.tracks,
              builder: (_, tracksSnap) {
                final tracks = tracksSnap.data ?? const Tracks();
                return StreamBuilder<Track>(
                  stream: widget.player.stream.track,
                  initialData: widget.player.state.track,
                  builder: (_, activeSnap) {
                    final active = activeSnap.data ?? Track();
                    // media_kit says 'auto' until a manual pick; mpv knows what it chose.
                    final facts = widget.trackFacts;
                    final activeAudioId = active.audio.id == 'auto' ? facts.selectedAudioId : active.audio.id;
                    final activeSubId = active.subtitle.id == 'auto'
                        ? (facts.selectedSubId ?? 'no')
                        : active.subtitle.id;
                    if (_tab == 1) {
                      final audios = tracks.audio.where((t) => t.id != 'auto' && t.id != 'no').toList();
                      // Desktop has its volume slider in the controls; phones get it here.
                      // (TVs have their own panel and leave volume to the remote.)
                      final volumeRow = !isDesktopHost && !isTvUi;
                      return ListView(
                        padding: const EdgeInsets.all(8),
                        children: [
                          if (volumeRow) PanelVolumeRow(player: widget.player, onChange: widget.onChangeVolume),
                          if (widget.dialogueBoost case final level?)
                            PanelDialogueBoost(level: level, onChange: widget.onChangeDialogueBoost),
                          if (widget.onChangeAudioDelay case final change?)
                            PanelAudioDelay(milliseconds: widget.audioDelayMs, onChange: change),
                          if (audios.isEmpty)
                            Padding(
                              padding: const EdgeInsets.all(12),
                              child: Text(
                                context.l10n.defaultAudioOnly,
                                style: TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                              ),
                            ),
                          for (final (i, a) in audios.indexed)
                            _TrackOptionRow(
                              title: describeTrack(
                                number: i + 1,
                                title: a.title,
                                language: a.language,
                                codec: a.codec,
                                channels: a.channels,
                                channelCount: a.channelscount,
                              ),
                              selected: activeAudioId == a.id,
                              onTap: () => widget.onSelectAudio(a),
                            ),
                        ],
                      );
                    }
                    if (_tab == 2) {
                      return SyncAndStyleTab(
                        delaySecs: widget.subDelaySecs,
                        scale: widget.subScale,
                        autoSync: widget.autoSync,
                        onChangeDelay: widget.onChangeSubDelay,
                        onChangeScale: widget.onChangeSubScale,
                      );
                    }
                    // Tab 0: Subtitles (Off + Embedded + Local files + Online OpenSubtitles)
                    // Only tracks muxed into the file; files from this device and
                    // downloaded OpenSubtitles files have their own sections below.
                    final embedded = tracks.subtitle
                        .where((t) => t.id != 'auto' && t.id != 'no')
                        .where((t) => !facts.externalSubIds.contains(t.id))
                        .toList();
                    final locals = localSubtitleTracks(tracks.subtitle, facts, widget.onlineSubKeys);
                    final activeFile = activeSubtitleFileKey(active.subtitle, facts);
                    return ListView(
                      padding: const EdgeInsets.all(8),
                      children: [
                        _TrackOptionRow(
                          title: context.l10n.off,
                          selected: activeSubId == 'no' && widget.activeOnlineId == null,
                          onTap: () => widget.onSelectEmbeddedSub(SubtitleTrack.no()),
                        ),
                        _PanelSectionLabel(label: context.l10n.embeddedInFile.toUpperCase()),
                        if (embedded.isEmpty)
                          Padding(
                            padding: EdgeInsets.fromLTRB(12, 2, 12, 6),
                            child: Text(
                              context.l10n.noBuiltInSubtitles,
                              style: TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                            ),
                          ),
                        if (embedded.isNotEmpty) ...[
                          for (final (i, s) in embedded.indexed)
                            _TrackOptionRow(
                              title: describeTrack(
                                number: i + 1,
                                title: s.title,
                                language: s.language,
                                codec: s.codec,
                                isAudio: false,
                              ),
                              selected: widget.activeOnlineId == null && activeSubId == s.id,
                              onTap: () => widget.onSelectEmbeddedSub(s),
                            ),
                        ],
                        if (locals.isNotEmpty || widget.onOpenSubtitleFile != null) ...[
                          Row(
                            children: [
                              Expanded(
                                child: _PanelSectionLabel(label: context.l10n.localSubtitleFiles.toUpperCase()),
                              ),
                              if (widget.onOpenSubtitleFile != null)
                                IconButton(
                                  icon: const Icon(
                                    Icons.folder_open_rounded,
                                    size: 15,
                                    color: PhoenixColors.textMuted,
                                  ),
                                  tooltip: context.l10n.loadSubtitleFile,
                                  visualDensity: VisualDensity.compact,
                                  onPressed: widget.onOpenSubtitleFile,
                                ),
                            ],
                          ),
                          if (locals.isEmpty)
                            Padding(
                              padding: const EdgeInsets.fromLTRB(12, 2, 12, 6),
                              child: Text(
                                context.l10n.noLocalSubtitles,
                                style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                              ),
                            ),
                          for (final local in locals)
                            _TrackOptionRow(
                              title: local.label,
                              selected: widget.activeOnlineId == null &&
                                  isActiveLocalSubtitle(local, activeFile, activeSubId),
                              onTap: () => widget.onSelectLocalSub(local),
                            ),
                        ],
                        if (widget.hasImdbId) ...[
                          Row(
                            children: [
                              Expanded(
                                child: _PanelSectionLabel(label: context.l10n.opensubtitlesOnline.toUpperCase()),
                              ),
                              IconButton(
                                icon: const Icon(
                                  Icons.refresh_rounded,
                                  size: 15,
                                  color: PhoenixColors.textMuted,
                                ),
                                tooltip: context.l10n.reloadOnlineSubtitles,
                                visualDensity: VisualDensity.compact,
                                onPressed: widget.loadingOnline ? null : widget.onRefreshOnline,
                              ),
                            ],
                          ),
                          if (widget.loadingOnline)
                            const Padding(
                              padding: EdgeInsets.all(16),
                              child: Center(
                                child: SizedBox(
                                  width: 18,
                                  height: 18,
                                  child: CircularProgressIndicator(
                                    strokeWidth: 2,
                                    color: PhoenixColors.accent,
                                  ),
                                ),
                              ),
                            )
                          else if (widget.onlineError != null)
                            Padding(
                              padding: const EdgeInsets.all(12),
                              child: PhoenixErrorText(widget.onlineError!),
                            )
                          else if (widget.onlineSubs.isEmpty)
                            Padding(
                              padding: EdgeInsets.all(12),
                              child: Text(
                                context.l10n.noOnlineSubtitles,
                                style: TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                              ),
                            )
                          else
                            for (final sub in widget.onlineSubs)
                              _TrackOptionRow(
                                title: sub.source == 'opensubtitles-com'
                                    ? '${languageLabel(context.l10n, sub.languageName)} · OpenSubtitles.com'
                                    : languageLabel(context.l10n, sub.languageName),
                                subtitle: sub.releaseName ?? sub.filename,
                                selected: widget.activeOnlineId == sub.id,
                                loading: widget.downloadingId == sub.id,
                                onTap: () => widget.onSelectOnline(sub),
                              ),
                        ],
                      ],
                    );
                  },
                );
              },
            ),
          ),
        ],
      ),
    );
  }
}

/// Fine adjustment for headphones and receivers. Zero restores the original timing.
class PanelAudioDelay extends StatelessWidget {
  const PanelAudioDelay({super.key, required this.milliseconds, required this.onChange});

  final int milliseconds;
  final ValueChanged<num> onChange;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final value = l.audioDelayValue(signedDelay(milliseconds));
    return Column(
      children: [
        Row(
          children: [
            Expanded(child: _PanelSectionLabel(label: l.audioDelay.toUpperCase(), color: PhoenixColors.textSecondary)),
            Text(value, style: const TextStyle(fontSize: PhoenixType.small, fontFeatures: [FontFeature.tabularFigures()])),
            IconButton(
              tooltip: l.reset,
              icon: const Icon(Icons.refresh_rounded, size: 18),
              onPressed: milliseconds == 0 ? null : () => onChange(0),
            ),
          ],
        ),
        Slider(
          min: -audioDelayLimitMs.toDouble(),
          max: audioDelayLimitMs.toDouble(),
          divisions: 2 * audioDelayLimitMs ~/ audioDelayStepMs,
          value: milliseconds.toDouble(),
          semanticFormatterCallback: (v) => l.audioDelayValue(signedDelay(v.round())),
          onChanged: onChange,
        ),
      ],
    );
  }
}

/// Desktop and phone audio controls. Passthrough keeps the saved selection.
class PanelDialogueBoost extends StatelessWidget {
  const PanelDialogueBoost({super.key, required this.level, required this.onChange});

  final DialogueBoost level;
  final ValueChanged<DialogueBoost>? onChange;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return Padding(
      padding: const EdgeInsets.only(bottom: 12),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _PanelSectionLabel(label: l.dialogueBoost.toUpperCase(), color: PhoenixColors.textSecondary),
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 8),
            child: Row(
              spacing: 6,
              children: [
                for (final choice in DialogueBoost.values)
                  Expanded(
                    child: Semantics(
                      button: true,
                      selected: choice == level,
                      enabled: onChange != null,
                      child: _SmallActionChip(
                        label: dialogueBoostLabel(l, choice),
                        compact: true,
                        active: choice == level,
                        onTap: onChange == null ? null : () => onChange!(choice),
                      ),
                    ),
                  ),
              ],
            ),
          ),
          if (onChange == null)
            Padding(
              padding: const EdgeInsets.fromLTRB(10, 8, 10, 0),
              child: Text(l.dialogueBoostPassthrough,
                  style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small)),
            ),
        ],
      ),
    );
  }
}

/// Phones: the player's volume in the Audio tab, 0–200 % in 10 % steps (above
/// 100 % boosts quiet audio), live from [player] (public for its test).
@visibleForTesting
class PanelVolumeRow extends StatelessWidget {
  /// Shows [player]'s volume; [onChange] gets the picked one.
  const PanelVolumeRow({super.key, required this.player, required this.onChange});

  final Player player;
  final ValueChanged<double> onChange;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return StreamBuilder<double>(
      stream: player.stream.volume,
      initialData: player.state.volume,
      builder: (context, snap) {
        final vol = clampPlayerVolume(snap.data ?? kNormalPlayerVolume);
        return Padding(
          padding: const EdgeInsets.only(bottom: 8),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              _PanelSectionLabel(label: l.playerVolume.toUpperCase()),
              Padding(
                padding: const EdgeInsets.symmetric(horizontal: 8),
                child: Row(
                  children: [
                    _SmallActionChip(label: '-10%', onTap: () => onChange(stepPlayerVolume(vol, -10))),
                    const SizedBox(width: 8),
                    Expanded(
                      child: Center(
                        child: Text(
                          '${vol.round()}%',
                          style: TextStyle(
                            color: isBoostedVolume(vol) ? PhoenixColors.mediumYellow : PhoenixColors.textPrimary,
                            fontSize: PhoenixType.lead,
                            fontWeight: FontWeight.w600,
                            fontFeatures: const [FontFeature.tabularFigures()],
                          ),
                        ),
                      ),
                    ),
                    const SizedBox(width: 8),
                    _SmallActionChip(label: '+10%', onTap: () => onChange(stepPlayerVolume(vol, 10))),
                  ],
                ),
              ),
              Padding(
                padding: const EdgeInsets.fromLTRB(10, 8, 10, 0),
                child: Text(
                  l.playerVolumeHint,
                  style: TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                ),
              ),
              if ((vol - kNormalPlayerVolume).abs() >= 0.5)
                Center(
                  child: TextButton(
                    onPressed: () => onChange(kNormalPlayerVolume),
                    child: Text(
                      l.playerVolumeReset,
                      style: TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small),
                    ),
                  ),
                ),
            ],
          ),
        );
      },
    );
  }
}

/// The Sync tab of the Audio & subtitles panel: subtitle timing and size
/// (public for its layout test).
@visibleForTesting
class SyncAndStyleTab extends StatelessWidget {
  /// Timing [delaySecs] and size [scale], changed through the callbacks; [autoSync]
  /// adds the "Sync automatically" button.
  const SyncAndStyleTab({
    required this.delaySecs,
    required this.scale,
    required this.onChangeDelay,
    required this.onChangeScale,
    this.autoSync = SubtitleAutoSync.unavailable,
  });

  final double delaySecs;
  final double scale;
  final SubtitleAutoSync autoSync;
  final ValueChanged<double> onChangeDelay;
  final ValueChanged<double> onChangeScale;

  @override
  Widget build(BuildContext context) {
    // Scrolls: a phone on its side leaves the panel little height.
    return SingleChildScrollView(
      padding: const EdgeInsets.all(16),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            context.l10n.subtitleTimingOffset.toUpperCase(),
            style: TextStyle(
              color: PhoenixColors.textDim,
              fontSize: PhoenixType.micro,
              fontWeight: FontWeight.w600,
              letterSpacing: 1.1,
            ),
          ),
          const SizedBox(height: 10),
          Row(
            children: [
              _SmallActionChip(label: '-0.5s', onTap: () => onChangeDelay(delaySecs - 0.5)),
              const SizedBox(width: 8),
              Expanded(
                child: Center(
                  child: Text(
                    '${formatSubDelay(delaySecs)}s',
                    style: const TextStyle(
                      color: PhoenixColors.textPrimary,
                      fontSize: PhoenixType.lead,
                      fontWeight: FontWeight.w600,
                      fontFeatures: [FontFeature.tabularFigures()],
                    ),
                  ),
                ),
              ),
              const SizedBox(width: 8),
              _SmallActionChip(label: '+0.5s', onTap: () => onChangeDelay(delaySecs + 0.5)),
            ],
          ),
          const SizedBox(height: 8),
          Center(
            child: TextButton(
              onPressed: delaySecs == 0 ? null : () => onChangeDelay(0),
              child: Text(
                // The G / H keys only where there is a keyboard.
                isDesktopHost ? context.l10n.resetTiming : context.l10n.resetTimingTouch,
                style: TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small),
              ),
            ),
          ),
          if (autoSync.shown || autoSync.onUndo != null) ...[
            const SizedBox(height: 6),
            _AutoSyncRow(autoSync: autoSync),
          ],
          const SizedBox(height: 18),
          const Divider(height: 1, color: PhoenixColors.borderSubtle),
          const SizedBox(height: 18),
          Text(
            context.l10n.subtitleSize.toUpperCase(),
            style: TextStyle(
              color: PhoenixColors.textDim,
              fontSize: PhoenixType.micro,
              fontWeight: FontWeight.w600,
              letterSpacing: 1.1,
            ),
          ),
          const SizedBox(height: 10),
          Row(
            children: [
              for (final opt in const [
                (label: 'S', value: 0.75),
                (label: 'M', value: 1.0),
                (label: 'L', value: 1.25),
                (label: 'XL', value: 1.5),
              ]) ...[
                Expanded(
                  child: _SmallActionChip(
                    label: opt.label,
                    active: (scale - opt.value).abs() < 0.05,
                    onTap: () => onChangeScale(opt.value),
                  ),
                ),
                if (opt.label != 'XL') const SizedBox(width: 6),
              ],
            ],
          ),
        ],
      ),
    );
  }
}

/// "Sync automatically" (or its progress) and Undo, under the offset.
class _AutoSyncRow extends StatelessWidget {
  const _AutoSyncRow({required this.autoSync});

  final SubtitleAutoSync autoSync;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        if (autoSync.shown)
          _SmallActionChip(
            label: autoSync.busy ? l.subtitleAutoSyncBusy : l.subtitleAutoSync,
            onTap: autoSync.busy ? null : autoSync.onSync,
          ),
        if (autoSync.shown) ...[
          const SizedBox(height: 6),
          Text(
            l.subtitleAutoSyncHint,
            textAlign: TextAlign.center,
            style: TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.micro),
          ),
        ],
        if (autoSync.onUndo case final undo?)
          Center(
            child: TextButton(
              onPressed: autoSync.busy ? null : undo,
              child: Text(
                l.subtitleAutoSyncUndo,
                style: TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small),
              ),
            ),
          ),
      ],
    );
  }
}

class _SmallActionChip extends StatelessWidget {
  const _SmallActionChip({
    required this.label,
    required this.onTap,
    this.active = false,
    this.compact = false,
  });

  final String label;
  final VoidCallback? onTap;
  final bool active;
  final bool compact;

  @override
  Widget build(BuildContext context) {
    return MouseRegion(
      cursor: onTap == null ? SystemMouseCursors.basic : SystemMouseCursors.click,
      child: GestureDetector(
        onTap: onTap,
        child: Container(
          height: 32,
          padding: EdgeInsets.symmetric(horizontal: compact ? 6 : 12),
          alignment: Alignment.center,
          decoration: BoxDecoration(
            color: active && onTap != null ? PhoenixColors.accentTint : const Color(0x14FFFFFF),
            borderRadius: BorderRadius.circular(PhoenixRadius.sm),
            border: Border.all(
              color: active && onTap != null ? PhoenixColors.accent : PhoenixColors.borderSubtle,
            ),
          ),
          child: FittedBox(
            fit: BoxFit.scaleDown,
            child: Text(
              label,
              style: TextStyle(
                color: onTap == null ? PhoenixColors.textMuted : active ? PhoenixColors.accent : PhoenixColors.textPrimary,
                fontSize: PhoenixType.small,
                fontWeight: FontWeight.w600,
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// The tabs of the Audio & subtitles panel and its Close button (public for its layout test).
@visibleForTesting
class PanelTabs extends StatelessWidget {
  const PanelTabs({super.key, required this.selected, required this.onSelect, required this.onClose});

  final int selected;
  final ValueChanged<int> onSelect;
  final VoidCallback onClose;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return Row(
      children: [
        Expanded(
          child: Wrap(
            spacing: 6,
            runSpacing: 2,
            children: [
              for (final (i, label) in [l.settingsSubtitles, l.audio, l.sync].indexed)
                _PanelTab(label: label, active: i == selected, onTap: () => onSelect(i)),
            ],
          ),
        ),
        PhoenixIconButton(size: 34, icon: Icons.close_rounded, tooltip: l.close, onTap: onClose),
      ],
    );
  }
}

class _PanelTab extends StatelessWidget {
  const _PanelTab({required this.label, required this.active, required this.onTap});

  final String label;
  final bool active;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      child: GestureDetector(
        onTap: onTap,
        child: Container(
          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 5),
          decoration: BoxDecoration(
            color: active ? const Color(0x1FFFFFFF) : Colors.transparent,
            borderRadius: BorderRadius.circular(PhoenixRadius.sm),
          ),
          child: Text(
            label,
            style: TextStyle(
              color: active ? Colors.white : PhoenixColors.textMuted,
              fontSize: PhoenixType.small,
              fontWeight: active ? FontWeight.w600 : FontWeight.w500,
            ),
          ),
        ),
      ),
    );
  }
}

class _PanelSectionLabel extends StatelessWidget {
  const _PanelSectionLabel({required this.label, this.color = PhoenixColors.textDim});

  final String label;
  final Color color;

  @override
  Widget build(BuildContext context) {
    return Padding(
      padding: const EdgeInsets.fromLTRB(10, 12, 10, 6),
      child: Text(
        label,
        style: TextStyle(
          color: color,
          fontSize: PhoenixType.micro,
          fontWeight: FontWeight.w600,
          letterSpacing: 1.1,
        ),
      ),
    );
  }
}

class _TrackOptionRow extends StatelessWidget {
  const _TrackOptionRow({
    required this.title,
    this.subtitle,
    required this.selected,
    this.loading = false,
    required this.onTap,
  });

  final String title;
  final String? subtitle;
  final bool selected;
  final bool loading;
  final VoidCallback onTap;

  @override
  Widget build(BuildContext context) {
    return MouseRegion(
      cursor: SystemMouseCursors.click,
      child: GestureDetector(
        onTap: onTap,
        child: Container(
          margin: const EdgeInsets.only(bottom: 2),
          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 8),
          decoration: BoxDecoration(
            color: selected ? const Color(0x1CFFFFFF) : Colors.transparent,
            borderRadius: BorderRadius.circular(PhoenixRadius.sm),
          ),
          child: Row(
            children: [
              SizedBox(
                width: 18,
                child: loading
                    ? const SizedBox(
                        width: 13,
                        height: 13,
                        child: CircularProgressIndicator(
                          strokeWidth: 1.8,
                          color: PhoenixColors.accent,
                        ),
                      )
                    : selected
                        ? const Icon(Icons.check_rounded, size: 15, color: PhoenixColors.accent)
                        : null,
              ),
              const SizedBox(width: 6),
              Expanded(
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    Text(
                      title,
                      maxLines: 2,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(
                        color: selected ? Colors.white : PhoenixColors.textPrimary,
                        fontSize: PhoenixType.body,
                        fontWeight: selected ? FontWeight.w600 : FontWeight.w400,
                      ),
                    ),
                    if (subtitle != null && subtitle!.isNotEmpty)
                      Text(
                        subtitle!,
                        maxLines: 1,
                        overflow: TextOverflow.ellipsis,
                        style: const TextStyle(color: PhoenixColors.textDim, fontSize: PhoenixType.caption),
                      ),
                  ],
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Banner shown when mpv can't open its video output.
class _VideoOutputNotice extends StatelessWidget {
  const _VideoOutputNotice({required this.message, required this.onDismiss});

  final String message;
  final VoidCallback onDismiss;

  @override
  Widget build(BuildContext context) {
    return ConstrainedBox(
      constraints: const BoxConstraints(maxWidth: 560),
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: const Color(0xEE14151B),
          borderRadius: BorderRadius.circular(PhoenixRadius.lg),
          border: Border.all(color: PhoenixColors.accent.withValues(alpha: 0.6)),
        ),
        child: Padding(
          padding: const EdgeInsets.fromLTRB(16, 12, 6, 12),
          child: Row(
            children: [
              const Icon(Icons.videocam_off_rounded, color: PhoenixColors.accent, size: 22),
              const SizedBox(width: 12),
              Expanded(
                child: Text(
                  message,
                  style: const TextStyle(color: Colors.white, fontSize: PhoenixType.body, height: 1.4),
                ),
              ),
              IconButton(
                tooltip: context.l10n.dismiss,
                onPressed: onDismiss,
                icon: const Icon(Icons.close_rounded, color: PhoenixColors.textMuted, size: 20),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Small top banner (VPN kill switch).
class _PlayerNotice extends StatelessWidget {
  const _PlayerNotice({required this.icon, required this.message});

  final IconData icon;
  final String message;

  @override
  Widget build(BuildContext context) {
    return ConstrainedBox(
      constraints: const BoxConstraints(maxWidth: 560),
      child: DecoratedBox(
        decoration: BoxDecoration(
          color: const Color(0xEE14151B),
          borderRadius: BorderRadius.circular(PhoenixRadius.lg),
          border: Border.all(color: PhoenixColors.accent.withValues(alpha: 0.6)),
        ),
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 10),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(icon, color: PhoenixColors.accent, size: 18),
              const SizedBox(width: 10),
              Flexible(
                child: Text(
                  message,
                  style: const TextStyle(color: Colors.white, fontSize: PhoenixType.body, height: 1.35),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Puts a card into a lower corner of the player's stage (public for the cards' layout test).
@visibleForTesting
class PlayerCorner extends StatelessWidget {
  const PlayerCorner({super.key, this.right = false, required this.bottom, required this.child});

  /// The right corner instead of the left one.
  final bool right;

  /// Room below the card.
  final double bottom;
  final Widget child;

  @override
  Widget build(BuildContext context) {
    final view = MediaQuery.viewPaddingOf(context);
    return Positioned(
      left: 24 + view.left,
      right: 24 + view.right,
      bottom: bottom + view.bottom,
      // A screen narrower than the card makes the card narrower.
      child: Align(alignment: right ? Alignment.bottomRight : Alignment.bottomLeft, child: child),
    );
  }
}

/// "This torrent is stuck" card with the next-best source (public for its layout test).
@visibleForTesting
class StallCard extends StatelessWidget {
  const StallCard({
    super.key,
    required this.reason,
    required this.opening,
    required this.failed,
    this.noSpace = false,
    required this.noDataSecs,
    required this.fallback,
    this.backup = BackupState.idle,
    this.switching = false,
    required this.onSwitch,
    required this.onDismiss,
  });

  final StallReason reason;
  final bool opening;
  final bool failed;

  /// The stream doesn't fit on the device: [fallback] is a source that does.
  final bool noSpace;
  final int noDataSecs;
  final SourceItem? fallback;

  /// How far [fallback] is warmed up in the background.
  final BackupState backup;

  /// Switch was pressed: it happens once [fallback] is ready.
  final bool switching;
  final ValueChanged<SourceItem> onSwitch;
  final VoidCallback onDismiss;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final String headline;
    if (noSpace) {
      headline = l.stallNoSpace.toUpperCase();
    } else if (failed) {
      headline = l.stallCouldNotOpen.toUpperCase();
    } else if (opening) {
      headline = l.stallLookingForPeers(noDataSecs).toUpperCase();
    } else if (reason == StallReason.noPeers) {
      headline = l.stallNoPeers(noDataSecs).toUpperCase();
    } else {
      headline = l.stallNoData(noDataSecs).toUpperCase();
    }
    final alt = fallback;
    final altLabel = alt == null
        ? (noSpace ? l.noSmallerSourceFits : l.stallNoOtherSource)
        : [
            alt.quality,
            l.seedCount(alt.seeds),
            if (alt.sizeBytes != null && alt.sizeBytes! > 0) formatBytes(alt.sizeBytes!.toDouble()),
            if (alt.provider != null && alt.provider!.isNotEmpty) alt.provider!,
          ].join(' · ');
    return Container(
      width: 340,
      padding: const EdgeInsets.all(16),
      decoration: BoxDecoration(
        color: const Color(0xE60C0A0E),
        borderRadius: BorderRadius.circular(PhoenixRadius.xl),
        border: Border.all(color: const Color(0x24FFFFFF)),
        boxShadow: const [
          BoxShadow(color: Color(0x99000000), blurRadius: 28, offset: Offset(0, 10)),
        ],
      ),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            headline,
            style: const TextStyle(
              color: PhoenixColors.accent,
              fontSize: PhoenixType.micro,
              fontWeight: FontWeight.w700,
              letterSpacing: 1.1,
              fontFeatures: [FontFeature.tabularFigures()],
            ),
          ),
          const SizedBox(height: 5),
          Text(
            alt == null
                ? altLabel
                : switch (backup) {
                    BackupState.ready => l.backupReady(altLabel),
                    BackupState.opening || BackupState.warming => l.backupPreparing(altLabel),
                    BackupState.idle => l.tryAnotherSource(altLabel),
                  },
            maxLines: 6,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(color: Colors.white, fontSize: PhoenixType.body, height: 1.35),
          ),
          const SizedBox(height: 12),
          // Two buttons that don't fit side by side go below each other.
          Wrap(
            spacing: 8,
            runSpacing: 6,
            children: [
              if (alt != null)
                FilledButton.icon(
                  onPressed: switching ? null : () => onSwitch(alt),
                  icon: switching
                      ? const SizedBox.square(
                          dimension: 14,
                          child: CircularProgressIndicator(strokeWidth: 2, color: Colors.white),
                        )
                      : const Icon(Icons.swap_horiz_rounded, size: 17),
                  label: Text(switching ? l.switchingWhenReady : l.switchSource),
                  style: phoenixAccentButtonStyle(height: 34),
                ),
              TextButton(
                onPressed: onDismiss,
                style: phoenixTextButtonStyle(height: 34),
                child: Text(failed ? l.dismiss : l.keepWaiting),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

/// The next episode at the end of one (public for its layout test).
@visibleForTesting
class UpNextCard extends StatelessWidget {
  const UpNextCard({
    super.key,
    required this.title,
    required this.downloadedPct,
    required this.onPlayNow,
    required this.onDismiss,
  });

  final String title;

  /// Share of the next episode already on disk, `null` when it isn't downloading.
  final double? downloadedPct;
  final VoidCallback onPlayNow;
  final VoidCallback onDismiss;

  @override
  Widget build(BuildContext context) {
    final pct = downloadedPct;
    final status = pct == null
        ? null
        : pct >= 1.0
            ? context.l10n.upNextDownloaded
            : context.l10n.upNextDownloading((pct * 100).round());
    return Container(
      width: 320,
      padding: const EdgeInsets.all(16),
      decoration: BoxDecoration(
        color: const Color(0xE60C0A0E),
        borderRadius: BorderRadius.circular(PhoenixRadius.xl),
        border: Border.all(color: const Color(0x24FFFFFF)),
        boxShadow: const [
          BoxShadow(color: Color(0x99000000), blurRadius: 28, offset: Offset(0, 10)),
        ],
      ),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          Text(
            context.l10n.upNext.toUpperCase(),
            style: TextStyle(
              color: PhoenixColors.accent,
              fontSize: PhoenixType.micro,
              fontWeight: FontWeight.w700,
              letterSpacing: 1.1,
            ),
          ),
          const SizedBox(height: 5),
          Text(
            title,
            maxLines: 2,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(
              color: Colors.white,
              fontSize: PhoenixType.bodyLarge,
              fontWeight: FontWeight.w600,
            ),
          ),
          if (status != null) ...[
            const SizedBox(height: 4),
            Text(
              status,
              style: const TextStyle(
                color: PhoenixColors.textMuted,
                fontSize: PhoenixType.small,
                fontFeatures: [FontFeature.tabularFigures()],
              ),
            ),
          ],
          const SizedBox(height: 12),
          Wrap(
            spacing: 8,
            runSpacing: 6,
            children: [
              FilledButton.icon(
                onPressed: onPlayNow,
                icon: const Icon(Icons.play_arrow_rounded, size: 17),
                label: Text(context.l10n.playNext),
                style: phoenixAccentButtonStyle(height: 34),
              ),
              TextButton(
                onPressed: onDismiss,
                style: phoenixTextButtonStyle(height: 34),
                child: Text(context.l10n.dismiss),
              ),
            ],
          ),
        ],
      ),
    );
  }
}

class _StartingOverlay extends StatelessWidget {
  const _StartingOverlay({required this.title, required this.error});

  final String title;
  final String? error;

  @override
  Widget build(BuildContext context) {
    return ColoredBox(
      color: Colors.black,
      child: Center(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            if (error == null) const CircularProgressIndicator(color: PhoenixColors.accent),
            if (error != null) const Icon(Icons.error_outline, color: Colors.redAccent, size: 48),
            const SizedBox(height: 16),
            Text(
              error ?? context.l10n.connectingToPeers,
              style: const TextStyle(color: Colors.white70),
              textAlign: TextAlign.center,
            ),
          ],
        ),
      ),
    );
  }
}

/// The player's Back control: arrow + title in one frosted pill; the whole
/// pill is the button.
class _BackPill extends StatefulWidget {
  const _BackPill({required this.title, required this.tooltip, required this.onTap});

  final String title;
  final String tooltip;
  final VoidCallback onTap;

  @override
  State<_BackPill> createState() => _BackPillState();
}

class _BackPillState extends State<_BackPill> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    return Tooltip(
      message: widget.tooltip,
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        onEnter: (_) => setState(() => _hovered = true),
        onExit: (_) => setState(() => _hovered = false),
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: widget.onTap,
          child: PhoenixFrost(
            radius: PhoenixRadius.pill,
            sigma: 24,
            shadow: false,
            backdropDim: 0.7,
            child: AnimatedContainer(
              duration: const Duration(milliseconds: 110),
              height: 44,
              padding: const EdgeInsets.only(left: 14, right: 20),
              color: _hovered ? const Color(0x1AFFFFFF) : const Color(0x00FFFFFF),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  const Icon(Icons.arrow_back_rounded, size: 20, color: Colors.white),
                  const SizedBox(width: 10),
                  Flexible(
                    child: Text(
                      widget.title,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(
                        color: Colors.white,
                        fontSize: PhoenixType.bodyLarge,
                        fontWeight: FontWeight.w600,
                        letterSpacing: -0.2,
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

class _ProgressBadge extends StatelessWidget {
  const _ProgressBadge({required this.progress, this.margin = true});

  final StreamProgress progress;

  /// Right margin (off in the shared page bar, which spaces its items).
  final bool margin;

  @override
  Widget build(BuildContext context) {
    final pct = progress.size > 0 ? progress.downloaded / progress.size * 100 : 0;
    final label = progress.state == 'initializing'
        ? context.l10n.checkingPercent(pct.round())
        : '${pct.toStringAsFixed(0)}%  ·  ↓ ${formatBytes(progress.downloadBps)}/s  ·  '
            '${context.l10n.peerCount(progress.peersLive)}';
    return Padding(
      padding: EdgeInsets.only(right: margin ? 10 : 0),
      child: PhoenixGlass(
        tone: GlassTone.island,
        radius: PhoenixRadius.pill,
        blur: true,
        shadow: false,
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 8),
          child: Text(
            label,
            style: const TextStyle(
              color: PhoenixColors.textPrimary,
              fontSize: PhoenixType.caption,
              fontWeight: FontWeight.w600,
              fontFeatures: [FontFeature.tabularFigures()],
            ),
          ),
        ),
      ),
    );
  }
}

/// Height of the phone player's top bar (Back pill, title, status), below the
/// status bar.
const double _kPhoneTopBarHeight = 66;

/// The remote shown over the player while casting (public for its layout test).
@visibleForTesting
class CastRemoteOverlay extends StatelessWidget {
  /// The remote for [session]; [topClearance] keeps it below the player's top bar.
  const CastRemoteOverlay({
    required this.topClearance,
    required this.session,
    required this.progressListenable,
    required this.onTogglePlayPause,
    required this.onSeekRelative,
    required this.onDisconnect,
    required this.onOpenSubtitles,
  });

  /// Room left at the top for the player's top bar, drawn over this overlay.
  final double topClearance;
  final CastSessionItem session;
  final ValueListenable<StreamProgress?> progressListenable;
  /// Opens the subtitles panel; a pick there is sent to the TV.
  final VoidCallback onOpenSubtitles;
  final VoidCallback onTogglePlayPause;
  final ValueChanged<double> onSeekRelative;
  final VoidCallback onDisconnect;

  @override
  Widget build(BuildContext context) {
    final view = MediaQuery.viewPaddingOf(context);
    return ColoredBox(
      color: const Color(0xF5070709),
      child: LayoutBuilder(
        builder: (context, box) {
          final top = topClearance + 8;
          final bottom = view.bottom + 16;
          final room = box.maxHeight - top - bottom;
          return SingleChildScrollView(
            padding: EdgeInsets.fromLTRB(view.left + 16, top, view.right + 16, bottom),
            child: ConstrainedBox(
              constraints: BoxConstraints(minHeight: room.clamp(0.0, double.infinity)),
              // A phone on its side: no room for the big icon and wide spacing.
              child: Center(child: _card(context, compact: room < 460)),
            ),
          );
        },
      ),
    );
  }

  Widget _card(BuildContext context, {required bool compact}) {
    final isExternal = session.device.kind == 'external';
    return Container(
      constraints: const BoxConstraints(maxWidth: 460),
      padding: EdgeInsets.all(compact ? 20 : 28),
      decoration: BoxDecoration(
        color: PhoenixColors.glassPopover,
        borderRadius: BorderRadius.circular(PhoenixRadius.xxl),
        border: Border.all(color: PhoenixColors.glassRimStrong),
      ),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          if (!compact) ...[
            Container(
              width: 52,
              height: 52,
              decoration: BoxDecoration(
                color: PhoenixColors.accentTint,
                borderRadius: BorderRadius.circular(PhoenixRadius.xl),
              ),
              child: Icon(
                isExternal ? Icons.open_in_new_rounded : Icons.cast_connected_rounded,
                size: 26,
                color: PhoenixColors.accent,
              ),
            ),
            const SizedBox(height: 16),
          ],
          Text(
            isExternal
                ? context.l10n.playingIn(session.device.name)
                : context.l10n.castingTo(session.device.name),
            textAlign: TextAlign.center,
            style: const TextStyle(
              color: Colors.white,
              fontSize: PhoenixType.title,
              fontWeight: FontWeight.w600,
            ),
          ),
          const SizedBox(height: 6),
          Text(
            session.title,
            textAlign: TextAlign.center,
            maxLines: 2,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body),
          ),
          if (!isExternal && session.converting) ...[
            const SizedBox(height: 8),
            Text(
              context.l10n.castConvertingNote,
              textAlign: TextAlign.center,
              style: const TextStyle(
                color: Colors.white,
                fontSize: PhoenixType.small,
                fontWeight: FontWeight.w600,
              ),
            ),
          ],
          if (!compact) ...[
            const SizedBox(height: 8),
            Text(
              isExternal
                  ? context.l10n.externalPlayerHint(session.device.name)
                  : context.l10n.castServingHint,
              textAlign: TextAlign.center,
              style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small, height: 1.4),
            ),
          ],
          Padding(padding: EdgeInsets.only(top: compact ? 10 : 12), child: _pills(context, isExternal, compact: compact)),
          SizedBox(height: compact ? 14 : 22),
          if (!isExternal)
            Wrap(
              alignment: WrapAlignment.center,
              crossAxisAlignment: WrapCrossAlignment.center,
              spacing: 14,
              runSpacing: 10,
              children: [
                PhoenixIconButton(
                  icon: Icons.replay_30_rounded,
                  iconSize: 24,
                  tooltip: context.l10n.back30s,
                  onTap: () => onSeekRelative(-30),
                ),
                PhoenixGoldButton(
                  label: session.playing ? context.l10n.pause : context.l10n.resume,
                  icon: session.playing ? Icons.pause_rounded : Icons.play_arrow_rounded,
                  onPressed: onTogglePlayPause,
                ),
                PhoenixIconButton(
                  icon: Icons.forward_30_rounded,
                  iconSize: 24,
                  tooltip: context.l10n.forward30s,
                  onTap: () => onSeekRelative(30),
                ),
                PhoenixIconButton(
                  icon: Icons.subtitles_outlined,
                  iconSize: 22,
                  tooltip: context.l10n.audioAndSubtitles,
                  onTap: onOpenSubtitles,
                ),
              ],
            ),
          SizedBox(height: compact ? 10 : 16),
          OutlinedButton.icon(
            onPressed: onDisconnect,
            icon: const Icon(Icons.close_rounded, size: 16),
            label: Text(isExternal ? context.l10n.switchToBuiltIn : context.l10n.stopCasting),
            style: phoenixOutlinedButtonStyle(),
          ),
        ],
      ),
    );
  }

  /// The position and the download: below each other, side by side on short screens.
  Widget _pills(BuildContext context, bool isExternal, {required bool compact}) {
    final pills = [
      ?_syncedPill(context, isExternal),
      ValueListenableBuilder<StreamProgress?>(
        valueListenable: progressListenable,
        builder: (_, progress, _) =>
            progress == null ? const SizedBox.shrink() : _ProgressBadge(progress: progress, margin: false),
      ),
    ];
    return compact
        ? Wrap(
            alignment: WrapAlignment.center,
            crossAxisAlignment: WrapCrossAlignment.center,
            spacing: 8,
            runSpacing: 8,
            children: pills,
          )
        : Column(mainAxisSize: MainAxisSize.min, spacing: 12, children: pills);
  }

  /// Where the TV has got to, once it reports the film's length (or an external
  /// player its position); `null` before.
  Widget? _syncedPill(BuildContext context, bool isExternal) {
    // A TV shows it once it reports its length, i.e. answers position polls.
    if (!((session.durationSecs != null && session.durationSecs! > 0) ||
        (isExternal && session.positionSecs != null && session.positionSecs! >= kMinResumeSecs))) {
      return null;
    }
    return Container(
          padding: const EdgeInsets.symmetric(horizontal: 10, vertical: 5),
          decoration: BoxDecoration(
            color: const Color(0x1834C759),
            borderRadius: BorderRadius.circular(PhoenixRadius.sm),
            border: Border.all(color: const Color(0x4434C759)),
          ),
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              const Icon(
                Icons.sync_rounded,
                size: 13,
                color: PhoenixColors.healthyGreen,
              ),
              const SizedBox(width: 6),
              Flexible(
                child: Text(
                  session.durationSecs != null && session.durationSecs! > 0
                      ? '${formatTimestamp(session.positionSecs ?? 0)} / '
                          '${formatTimestamp(session.durationSecs!)}  ·  ${context.l10n.continueWatchingSynced}'
                      : '${formatTimestamp(session.positionSecs!)}  ·  ${context.l10n.continueWatchingSynced}',
                  style: const TextStyle(
                    color: PhoenixColors.textPrimary,
                    fontSize: PhoenixType.caption,
                    fontWeight: FontWeight.w500,
                    fontFeatures: [FontFeature.tabularFigures()],
                  ),
                ),
              ),
            ],
          ),
        );
  }
}

