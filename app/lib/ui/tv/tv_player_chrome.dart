import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/player/application/dialogue_boost.dart';
import '../../features/player/application/player_timing.dart';
import '../../features/player/application/subtitle_sync.dart';
import '../../features/player/presentation/downloaded_parts.dart';
import '../../l10n/l10n.dart';
import '../theme/phoenix_focus.dart';
import '../theme/phoenix_theme.dart';
import 'tv_theme.dart';
import 'tv_widgets.dart';

/// The player's own key-handling focus node. On a TV it is never a stop for
/// the remote: the D-pad search looks at every focusable node on the screen,
/// and this one covers the whole screen, so Up from the Play button (or Left
/// in the subtitles panel) landed on it and the focus vanished.
FocusNode newPlayerFocusNode() => FocusNode(debugLabel: 'player', skipTraversal: isTvUi);

/// One stream that fires whenever any of [streams] does (listened to only
/// while someone listens to it).
Stream<Object?> mergeTicks(List<Stream<Object?>> streams) {
  final subs = <StreamSubscription<Object?>>[];
  late final StreamController<Object?> out;
  out = StreamController<Object?>.broadcast(
    onListen: () {
      for (final s in streams) {
        subs.add(s.listen(out.add));
      }
    },
    onCancel: () async {
      for (final s in subs) {
        await s.cancel();
      }
      subs.clear();
    },
  );
  return out.stream;
}

/// Where the video is, read from the player whenever the chrome repaints.
class TvPlaybackClock {
  const TvPlaybackClock({
    required this.position,
    required this.duration,
    this.buffer = Duration.zero,
    this.pieces,
    required this.playing,
  });

  final Duration position;
  final Duration duration;
  final Duration buffer;

  /// Downloaded parts of the file (see [DownloadedPartsRail]), drawn under [buffer].
  final Uint8List? pieces;
  final bool playing;
}

/// Height the TV chrome takes at the bottom of the screen while it shows;
/// cards (Up next, a stalled stream) sit above it.
const double kTvPlayerChromeHeight = 170;

/// The player's controls on a TV (ADR 0019, "TV player"): what a remote
/// needs, sized for a couch.
///
/// Top: title and download status, the time of day. Bottom: a seek bar with
/// the elapsed and remaining time and when the video ends, then a row of big
/// buttons (play / pause, back and forward 10 s, subtitles & audio, next
/// episode, another source) and the remote's key hints. The playback itself
/// stays in the shared player; this widget only shows and forwards.
class TvPlayerChrome extends StatefulWidget {
  const TvPlayerChrome({
    super.key,
    required this.visible,
    required this.title,
    required this.read,
    required this.ticks,
    required this.onPlayPause,
    required this.onScrub,
    required this.onSeekRelative,
    required this.onOpenTracks,
    required this.onInteract,
    this.pendingSeek,
    this.status,
    this.onNextEpisode,
    this.onOtherSource,
    this.playFocusNode,
    this.tracksFocusNode,
  });

  /// Shown (and reachable by the remote) only while true.
  final bool visible;
  final String title;

  /// The player's clock right now.
  final TvPlaybackClock Function() read;

  /// Fires when the clock moved (the player's position stream).
  final Stream<Object?> ticks;

  /// Where a seek the viewer is still choosing will land (shown on the bar).
  final Duration? pendingSeek;

  /// Download progress and speed, under the title.
  final Widget? status;

  final VoidCallback onPlayPause;

  /// Left (-1) or Right (+1) on the focused seek bar; [repeat] while held.
  final void Function(int direction, bool repeat) onScrub;

  /// The back / forward 10 s buttons.
  final ValueChanged<int> onSeekRelative;
  final VoidCallback onOpenTracks;

  /// Any use of the controls (keeps them on screen).
  final VoidCallback onInteract;

  /// Null = no next episode (the button is left out).
  final VoidCallback? onNextEpisode;

  /// Null = no other source to switch to (the button is left out).
  final VoidCallback? onOtherSource;

  /// Focus node of the play / pause button (the player focuses it first).
  final FocusNode? playFocusNode;

  /// Focus node of the Audio & subtitles button (focus goes back there when
  /// the panel closes).
  final FocusNode? tracksFocusNode;

  @override
  State<TvPlayerChrome> createState() => _TvPlayerChromeState();
}

class _TvPlayerChromeState extends State<TvPlayerChrome> {
  final _barNode = FocusNode(debugLabel: 'tv-seek-bar');
  FocusNode? _ownPlayNode;
  Timer? _clockTimer;

  FocusNode get _playNode => widget.playFocusNode ?? (_ownPlayNode ??= FocusNode(debugLabel: 'tv-play'));

  @override
  void initState() {
    super.initState();
    // The time of day moves even while the video is paused.
    _clockTimer = Timer.periodic(const Duration(seconds: 20), (_) {
      if (mounted && widget.visible) setState(() {});
    });
  }

  @override
  void dispose() {
    _clockTimer?.cancel();
    _barNode.dispose();
    _ownPlayNode?.dispose();
    super.dispose();
  }

  String _timeOfDay(BuildContext context, DateTime t) => MaterialLocalizations.of(context).formatTimeOfDay(
    TimeOfDay.fromDateTime(t),
    alwaysUse24HourFormat: MediaQuery.alwaysUse24HourFormatOf(context),
  );

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return ExcludeFocus(
      excluding: !widget.visible,
      child: IgnorePointer(
        ignoring: !widget.visible,
        child: AnimatedOpacity(
          opacity: widget.visible ? 1 : 0,
          duration: const Duration(milliseconds: 220),
          child: Focus(
            canRequestFocus: false,
            skipTraversal: true,
            // Only when the focus comes in: it leaves when the controls hide,
            // and "keep them up" then would bring them straight back.
            onFocusChange: (focused) {
              if (focused) widget.onInteract();
            },
            child: Stack(
              fit: StackFit.expand,
              children: [
                // Shades so white text reads on any frame.
                const Positioned(
                  top: 0,
                  left: 0,
                  right: 0,
                  height: 140,
                  child: DecoratedBox(
                    decoration: BoxDecoration(
                      gradient: LinearGradient(
                        begin: Alignment.topCenter,
                        end: Alignment.bottomCenter,
                        colors: [Color(0xB3000000), Colors.transparent],
                      ),
                    ),
                  ),
                ),
                const Positioned(
                  bottom: 0,
                  left: 0,
                  right: 0,
                  height: 230,
                  child: DecoratedBox(
                    decoration: BoxDecoration(
                      gradient: LinearGradient(
                        begin: Alignment.bottomCenter,
                        end: Alignment.topCenter,
                        colors: [Color(0xE6000000), Color(0x99000000), Colors.transparent],
                      ),
                    ),
                  ),
                ),
                Positioned(
                  top: TvMetrics.safeTop,
                  left: TvMetrics.detailsInset,
                  right: TvMetrics.safeRight,
                  child: Row(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      Expanded(
                        child: Column(
                          crossAxisAlignment: CrossAxisAlignment.start,
                          children: [
                            Text(
                              widget.title,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: const TextStyle(
                                color: PhoenixColors.textPrimary,
                                fontSize: PhoenixType.heading,
                                fontWeight: FontWeight.w700,
                                shadows: [Shadow(color: Color(0x99000000), blurRadius: 12)],
                              ),
                            ),
                            if (widget.status != null) ...[const SizedBox(height: 8), widget.status!],
                          ],
                        ),
                      ),
                      const SizedBox(width: 24),
                      Column(
                        crossAxisAlignment: CrossAxisAlignment.end,
                        children: [
                          Text(
                            _timeOfDay(context, DateTime.now()),
                            style: const TextStyle(
                              color: TvColors.textSoft,
                              fontSize: PhoenixType.lead,
                              fontWeight: FontWeight.w600,
                              fontFeatures: [FontFeature.tabularFigures()],
                            ),
                          ),
                          const SizedBox(height: 10),
                          TvKeyHints(
                            hints: [
                              TvKeyHint(l.tvKeyLeftRight, l.tvHintSeek),
                              TvKeyHint(l.back, l.tvHintHide),
                            ],
                          ),
                        ],
                      ),
                    ],
                  ),
                ),
                Positioned(
                  left: TvMetrics.detailsInset,
                  right: TvMetrics.safeRight,
                  bottom: TvMetrics.safeBottom,
                  child: StreamBuilder<Object?>(
                    // Hidden, it stays off the player's events: they fire
                    // many times a second, and a weak TV box would rebuild
                    // the controls for nothing the whole film.
                    stream: widget.visible ? widget.ticks : null,
                    builder: (context, _) {
                      final clock = widget.read();
                      return Column(
                        mainAxisSize: MainAxisSize.min,
                        crossAxisAlignment: CrossAxisAlignment.stretch,
                        children: [
                          _TimeRow(
                            clock: clock,
                            pendingSeek: widget.pendingSeek,
                            endsAt: (remaining) => l.tvPlayerEndsAt(
                              _timeOfDay(context, DateTime.now().add(remaining)),
                            ),
                          ),
                          const SizedBox(height: 10),
                          TvSeekBar(
                            focusNode: _barNode,
                            clock: clock,
                            pendingSeek: widget.pendingSeek,
                            onScrub: widget.onScrub,
                            onSelect: widget.onPlayPause,
                            onDown: () => _playNode.requestFocus(),
                          ),
                          const SizedBox(height: 18),
                          Row(
                            children: [
                              TvButton(
                                focusNode: _playNode,
                                icon: clock.playing ? Icons.pause_rounded : Icons.play_arrow_rounded,
                                label: clock.playing ? l.pause : l.play,
                                onPressed: widget.onPlayPause,
                              ),
                              const SizedBox(width: 12),
                              TvButton(
                                icon: Icons.replay_10_rounded,
                                tooltip: l.tvPlayerBack10,
                                onPressed: () => widget.onSeekRelative(-10),
                              ),
                              const SizedBox(width: 12),
                              TvButton(
                                icon: Icons.forward_10_rounded,
                                tooltip: l.tvPlayerForward10,
                                onPressed: () => widget.onSeekRelative(10),
                              ),
                              const SizedBox(width: 12),
                              TvButton(
                                focusNode: widget.tracksFocusNode,
                                icon: Icons.subtitles_rounded,
                                label: l.audioAndSubtitles,
                                labelOnFocus: true,
                                onPressed: widget.onOpenTracks,
                              ),
                              if (widget.onNextEpisode != null) ...[
                                const SizedBox(width: 12),
                                TvButton(
                                  icon: Icons.skip_next_rounded,
                                  label: l.nextEpisode,
                                labelOnFocus: true,
                                  onPressed: widget.onNextEpisode,
                                ),
                              ],
                              if (widget.onOtherSource != null) ...[
                                const SizedBox(width: 12),
                                TvButton(
                                  icon: Icons.swap_horiz_rounded,
                                  label: l.switchSource,
                                labelOnFocus: true,
                                  onPressed: widget.onOtherSource,
                                ),
                              ],
                            ],
                          ),
                        ],
                      );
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

/// `h:mm:ss` (or `m:ss` under an hour).
String tvClockLabel(Duration d) {
  final s = d.inSeconds.abs();
  final h = s ~/ 3600;
  final m = (s % 3600) ~/ 60;
  final sec = (s % 60).toString().padLeft(2, '0');
  return h > 0 ? '$h:${m.toString().padLeft(2, '0')}:$sec' : '$m:$sec';
}

class _TimeRow extends StatelessWidget {
  const _TimeRow({required this.clock, required this.pendingSeek, required this.endsAt});

  final TvPlaybackClock clock;
  final Duration? pendingSeek;
  final String Function(Duration remaining) endsAt;

  @override
  Widget build(BuildContext context) {
    final at = pendingSeek ?? clock.position;
    final remaining = clock.duration > at ? clock.duration - at : Duration.zero;
    const style = TextStyle(
      color: PhoenixColors.textPrimary,
      fontSize: PhoenixType.lead,
      fontWeight: FontWeight.w600,
      fontFeatures: [FontFeature.tabularFigures()],
    );
    return Row(
      children: [
        Text(tvClockLabel(at), style: pendingSeek != null ? style.copyWith(color: PhoenixColors.accent) : style),
        if (pendingSeek != null) ...[
          const SizedBox(width: 10),
          Text(
            '${pendingSeek! >= clock.position ? '+' : '−'}${tvClockLabel(pendingSeek! - clock.position)}',
            style: style.copyWith(color: TvColors.textSoft, fontSize: PhoenixType.body),
          ),
        ],
        const Spacer(),
        if (clock.duration > Duration.zero) ...[
          Text(
            endsAt(remaining),
            style: style.copyWith(color: TvColors.textSoft, fontSize: PhoenixType.body, fontWeight: FontWeight.w500),
          ),
          const SizedBox(width: 14),
          Text('−${tvClockLabel(remaining)}', style: style),
        ],
      ],
    );
  }
}

/// The TV seek bar: Left / Right move a target along it while it has the
/// focus (held: faster), OK plays / pauses or confirms the target, Down goes
/// to the buttons.
class TvSeekBar extends StatefulWidget {
  const TvSeekBar({
    super.key,
    required this.focusNode,
    required this.clock,
    required this.onScrub,
    required this.onSelect,
    required this.onDown,
    this.pendingSeek,
  });

  final FocusNode focusNode;
  final TvPlaybackClock clock;
  final Duration? pendingSeek;
  final void Function(int direction, bool repeat) onScrub;
  final VoidCallback onSelect;
  final VoidCallback onDown;

  @override
  State<TvSeekBar> createState() => _TvSeekBarState();
}

class _TvSeekBarState extends State<TvSeekBar> {
  bool _focused = false;

  KeyEventResult _onKey(FocusNode node, KeyEvent event) {
    if (event is KeyUpEvent) return KeyEventResult.ignored;
    final key = event.logicalKey;
    final repeat = event is KeyRepeatEvent;
    if (key == LogicalKeyboardKey.arrowLeft || key == LogicalKeyboardKey.arrowRight) {
      widget.onScrub(key == LogicalKeyboardKey.arrowRight ? 1 : -1, repeat);
      return KeyEventResult.handled;
    }
    if (isTvOkKey(key)) {
      if (!repeat) widget.onSelect();
      return KeyEventResult.handled;
    }
    if (key == LogicalKeyboardKey.arrowDown) {
      widget.onDown();
      return KeyEventResult.handled;
    }
    // Up: the bar is the top control.
    if (key == LogicalKeyboardKey.arrowUp) return KeyEventResult.handled;
    return KeyEventResult.ignored;
  }

  @override
  Widget build(BuildContext context) {
    final c = widget.clock;
    final total = c.duration.inMilliseconds;
    double frac(Duration d) => total <= 0 ? 0 : (d.inMilliseconds / total).clamp(0.0, 1.0);
    final played = frac(c.position);
    final buffered = frac(c.buffer);
    final target = widget.pendingSeek == null ? null : frac(widget.pendingSeek!);
    final h = _focused ? 8.0 : 5.0;
    return Semantics(
      slider: true,
      value: tvClockLabel(widget.pendingSeek ?? c.position),
      child: Focus(
        focusNode: widget.focusNode,
        onKeyEvent: _onKey,
        onFocusChange: (f) => setState(() => _focused = f),
        child: SizedBox(
          height: 22,
          child: LayoutBuilder(
            builder: (context, box) {
              final w = box.maxWidth;
              final thumbAt = (target ?? played) * w;
              return Stack(
                clipBehavior: Clip.none,
                alignment: Alignment.centerLeft,
                children: [
                  AnimatedContainer(
                    duration: const Duration(milliseconds: 120),
                    height: h,
                    decoration: BoxDecoration(
                      color: PhoenixColors.seekTrackShade,
                      borderRadius: BorderRadius.circular(PhoenixRadius.pill),
                    ),
                  ),
                  AnimatedContainer(
                    duration: const Duration(milliseconds: 120),
                    height: h,
                    decoration: BoxDecoration(
                      color: const Color(0x33FFFFFF),
                      borderRadius: BorderRadius.circular(PhoenixRadius.pill),
                    ),
                  ),
                  // On disk (green), under what the player has read ahead (white).
                  if (c.pieces case final pieces?)
                    AnimatedContainer(
                      duration: const Duration(milliseconds: 120),
                      height: h,
                      width: w,
                      child: DownloadedPartsRail(slices: pieces, color: PhoenixColors.seekDownloaded),
                    ),
                  AnimatedContainer(
                    duration: const Duration(milliseconds: 120),
                    height: h,
                    width: buffered * w,
                    decoration: BoxDecoration(
                      color: PhoenixColors.seekBuffered,
                      borderRadius: BorderRadius.circular(PhoenixRadius.pill),
                    ),
                  ),
                  AnimatedContainer(
                    duration: const Duration(milliseconds: 120),
                    height: h,
                    width: played * w,
                    decoration: BoxDecoration(
                      color: PhoenixColors.accent,
                      borderRadius: BorderRadius.circular(PhoenixRadius.pill),
                    ),
                  ),
                  if (_focused || target != null)
                    Positioned(
                      left: thumbAt - 9,
                      child: Container(
                        width: 18,
                        height: 18,
                        decoration: BoxDecoration(
                          color: Colors.white,
                          shape: BoxShape.circle,
                          border: Border.all(color: target != null ? PhoenixColors.accent : Colors.white, width: 3),
                          boxShadow: const [BoxShadow(color: Color(0x99000000), blurRadius: 10)],
                        ),
                      ),
                    ),
                ],
              );
            },
          ),
        ),
      ),
    );
  }
}

/// One choice in the TV subtitles & audio panel.
class TvTrackOption {
  const TvTrackOption({
    required this.title,
    required this.selected,
    required this.onSelect,
    this.subtitle,
    this.loading = false,
  });

  final String title;
  final String? subtitle;
  final bool selected;
  final bool loading;
  final VoidCallback onSelect;
}

/// Subtitle sizes the TV panel steps through.
const tvSubtitleScales = [0.5, 0.75, 0.9, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0];

/// The subtitle size one step up (+1) or down (-1) from [current].
double tvStepSubtitleScale(double current, int direction) {
  if (direction > 0) {
    return tvSubtitleScales.firstWhere((s) => s > current + 0.001, orElse: () => tvSubtitleScales.last);
  }
  return tvSubtitleScales.lastWhere((s) => s < current - 0.001, orElse: () => tvSubtitleScales.first);
}

/// The subtitle delay one step (0.25 s) later (+1) or earlier (-1).
double tvStepSubtitleDelay(double current, int direction) =>
    ((current + direction * 0.25) * 100).round() / 100;

/// The TV subtitles & audio panel: a full-height column on the right, rows
/// sized for a remote: Audio, the subtitle look, then the subtitle lists. It
/// opens on the subtitle that is on; the focus stays inside until Back.
class TvTracksPanel extends StatelessWidget {
  const TvTracksPanel({
    super.key,
    this.dialogueBoost,
    this.onChangeDialogueBoost,
    this.audioDelayMs = 0,
    this.onChangeAudioDelay,
    required this.subtitles,
    required this.audio,
    required this.subScale,
    required this.subDelaySecs,
    required this.onChangeSubScale,
    required this.onChangeSubDelay,
    this.autoSync = SubtitleAutoSync.unavailable,
    this.showOnline = false,
    this.online = const [],
    this.onlineLoading = false,
    this.onlineNote,
    this.onRefreshOnline,
  });

  /// Off, then the subtitles inside the file.
  final List<TvTrackOption> subtitles;
  final List<TvTrackOption> audio;
  final DialogueBoost? dialogueBoost;
  final ValueChanged<DialogueBoost>? onChangeDialogueBoost;
  final int audioDelayMs;
  final ValueChanged<num>? onChangeAudioDelay;

  /// Whether the online subtitles section shows (the title has an IMDb id).
  final bool showOnline;
  final List<TvTrackOption> online;
  final bool onlineLoading;

  /// Shown instead of [online] (an error, nothing found).
  final String? onlineNote;
  final VoidCallback? onRefreshOnline;
  final double subScale;
  final double subDelaySecs;
  final ValueChanged<double> onChangeSubScale;
  final ValueChanged<double> onChangeSubDelay;

  /// "Sync automatically" and Undo under the delay (a subtitle file is showing).
  final SubtitleAutoSync autoSync;

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final anySelected = [...subtitles, ...online].any((o) => o.selected);
    Widget option(TvTrackOption o, {bool autofocus = false}) => Padding(
      padding: const EdgeInsets.only(bottom: 6),
      child: TvPanelRow(
        title: o.title,
        subtitle: o.subtitle == null ? null : Text(o.subtitle!, maxLines: 1, overflow: TextOverflow.ellipsis),
        autofocus: autofocus,
        onPressed: o.onSelect,
        trailing: (focused) => o.loading
            ? const SizedBox(
                width: 18,
                height: 18,
                child: CircularProgressIndicator(strokeWidth: 2, color: PhoenixColors.accent),
              )
            : Icon(
                o.selected ? Icons.check_rounded : null,
                size: 20,
                color: focused ? PhoenixColors.ctaPrimaryOn : PhoenixColors.accent,
              ),
      ),
    );
    return FocusScope(
      child: Material(
        // No shadow: over video it reads as a hard black band.
        color: PhoenixColors.bgSurface,
        child: Padding(
          padding: const EdgeInsets.fromLTRB(24, TvMetrics.safeTop, TvMetrics.safeRight, TvMetrics.safeBottom),
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              Text(
                l.audioAndSubtitles,
                style: const TextStyle(
                  color: PhoenixColors.textPrimary,
                  fontSize: PhoenixType.heading,
                  fontWeight: FontWeight.w700,
                ),
              ),
              const SizedBox(height: 14),
              Expanded(
                child: TvListClip(
                  child: SingleChildScrollView(
                    // The focused row grows past the sides; TvListClip cuts only top and bottom.
                    clipBehavior: Clip.none,
                    // Short sections first, the subtitle lists (often long) last,
                    // so Audio and the subtitle look are never far away. Every row is
                    // built (no lazy list): the selected subtitle takes the focus with
                    // autofocus, and a row that was never built would leave the remote
                    // with nothing to focus.
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        _PanelLabel(l.audio),
                        if (onChangeAudioDelay case final change?)
                          TvStepRow(
                            title: l.audioDelay,
                            value: l.audioDelayValue(signedDelay(audioDelayMs)),
                            onStep: (d) => change(snapAudioDelay(audioDelayMs + d * audioDelayStepMs)),
                            onReset: () => change(0),
                          ),
                        // Every row keeps the same gap to the next: without it the
                        // Audio delay and Dialogue boost cards ran into one (real TV).
                        if (onChangeAudioDelay != null) const SizedBox(height: 6),
                        if (dialogueBoost case final level?) ...[
                          if (onChangeDialogueBoost case final change?)
                            TvStepRow(
                              title: l.dialogueBoost,
                              value: dialogueBoostLabel(l, level),
                              onStep: (delta) => change(level.step(delta)),
                              onReset: () => change(DialogueBoost.off),
                            )
                          else
                            _PanelNote(l.dialogueBoostPassthrough),
                          const SizedBox(height: 6),
                        ],
                        if (audio.isEmpty) _PanelNote(l.defaultAudioOnly),
                        for (final o in audio) option(o),
                        _PanelLabel(l.tvPlayerSubtitleLook),
                        TvStepRow(
                          title: l.subtitleSize,
                          value: '${(subScale * 100).round()}%',
                          onStep: (d) => onChangeSubScale(tvStepSubtitleScale(subScale, d)),
                          onReset: () => onChangeSubScale(1.0),
                        ),
                        const SizedBox(height: 6),
                        TvStepRow(
                          title: l.tvPlayerSubtitleDelay,
                          value: '${subDelaySecs > 0 ? '+' : ''}${subDelaySecs.toStringAsFixed(2)} s',
                          onStep: (d) => onChangeSubDelay(tvStepSubtitleDelay(subDelaySecs, d)),
                          onReset: () => onChangeSubDelay(0),
                        ),
                        if (autoSync.shown) ...[
                          const SizedBox(height: 6),
                          TvPanelRow(
                            icon: Icons.graphic_eq_rounded,
                            title: autoSync.busy ? l.subtitleAutoSyncBusy : l.subtitleAutoSync,
                            onPressed: autoSync.busy ? null : autoSync.onSync,
                          ),
                        ],
                        if (autoSync.onUndo case final undo?) ...[
                          const SizedBox(height: 6),
                          TvPanelRow(
                            icon: Icons.undo_rounded,
                            title: l.subtitleAutoSyncUndo,
                            onPressed: autoSync.busy ? null : undo,
                          ),
                        ],
                        _PanelLabel(l.settingsSubtitles),
                        for (final (i, o) in subtitles.indexed)
                          option(o, autofocus: o.selected || (!anySelected && i == 0)),
                        if (showOnline) ...[
                          _PanelLabel(l.opensubtitlesOnline),
                          if (onlineLoading)
                            const Padding(
                              padding: EdgeInsets.all(12),
                              child: Center(
                                child: SizedBox(
                                  width: 20,
                                  height: 20,
                                  child: CircularProgressIndicator(strokeWidth: 2, color: PhoenixColors.accent),
                                ),
                              ),
                            )
                          else ...[
                            for (final o in online) option(o),
                            if (onlineNote != null) _PanelNote(onlineNote!),
                            if (onRefreshOnline != null && online.isEmpty)
                              Padding(
                                padding: const EdgeInsets.only(bottom: 6),
                                child: TvPanelRow(
                                  icon: Icons.refresh_rounded,
                                  title: l.reloadOnlineSubtitles,
                                  onPressed: onRefreshOnline,
                                ),
                              ),
                          ],
                        ],
                      ],
                    ),
                  ),
                ),
              ),
              const SizedBox(height: 12),
              TvKeyHints(
                hints: [
                  TvKeyHint(l.tvKeyOk, l.tvSettingsChange),
                  TvKeyHint(l.back, l.close),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// A panel row whose value Left / Right change; OK puts it back to default.
class TvStepRow extends StatelessWidget {
  const TvStepRow({super.key, required this.title, required this.value, required this.onStep, required this.onReset});

  final String title;
  final String value;
  final ValueChanged<int> onStep;
  final VoidCallback onReset;

  @override
  Widget build(BuildContext context) {
    return Focus(
      canRequestFocus: false,
      skipTraversal: true,
      onKeyEvent: (node, event) {
        if (event is KeyUpEvent) return KeyEventResult.ignored;
        if (event.logicalKey == LogicalKeyboardKey.arrowLeft) {
          onStep(-1);
          return KeyEventResult.handled;
        }
        if (event.logicalKey == LogicalKeyboardKey.arrowRight) {
          onStep(1);
          return KeyEventResult.handled;
        }
        return KeyEventResult.ignored;
      },
      child: TvPanelRow(
        title: title,
        subtitle: Text(context.l10n.tvPlayerStepHint),
        onPressed: onReset,
        trailing: (focused) {
          final c = focused ? PhoenixColors.ctaPrimaryOn : PhoenixColors.textPrimary;
          return Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Icon(Icons.chevron_left_rounded, size: 22, color: c),
              SizedBox(
                width: 84,
                child: Text(
                  value,
                  maxLines: 1,
                  textAlign: TextAlign.center,
                  style: TextStyle(
                    color: c,
                    fontSize: PhoenixType.bodyLarge,
                    fontWeight: FontWeight.w700,
                    fontFeatures: const [FontFeature.tabularFigures()],
                  ),
                ),
              ),
              Icon(Icons.chevron_right_rounded, size: 22, color: c),
            ],
          );
        },
      ),
    );
  }
}

class _PanelLabel extends StatelessWidget {
  const _PanelLabel(this.label);

  final String label;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.fromLTRB(2, 14, 2, 8),
    child: Text(
      label.toUpperCase(),
      style: const TextStyle(
        color: PhoenixColors.textMuted,
        fontSize: PhoenixType.small,
        fontWeight: FontWeight.w700,
        letterSpacing: 1.2,
      ),
    ),
  );
}

class _PanelNote extends StatelessWidget {
  const _PanelNote(this.text);

  final String text;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.fromLTRB(2, 2, 2, 8),
    child: Text(text, style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.body)),
  );
}
