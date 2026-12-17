/// Subtitle timing in the player: the offset steps, and automatic sync (ADR 0050), which
/// fits an external subtitle file to the speech in the downloaded part of the video.
library;

import 'package:flutter/foundation.dart';

import '../../../l10n/app_localizations.dart';
import '../../../src/rust/api/subtitles.dart' show SubtitleSyncResult, SubtitleSyncStatus;

/// A subtitle delay as the player keeps it: hundredths of a second. Desktop steps by
/// 0.5 s, TV by 0.25 s, and an automatic sync finds any value.
double snapSubDelay(double secs) => (secs * 100).round() / 100;

/// A delay for display: `+1.5`, `-0.25`, `+3.27` (no unit).
String formatSubDelay(double secs) {
  final snapped = snapSubDelay(secs);
  final tenths = snapped * 10;
  final text = (tenths - tenths.round()).abs() < 1e-6 ? snapped.toStringAsFixed(1) : snapped.toStringAsFixed(2);
  return snapped > 0 ? '+$text' : text;
}

/// A subtitle timing: shown at `cue × speed + delay` (mpv `sub-speed`, `sub-delay`).
typedef SubtitleTiming = ({double delay, double speed});

/// The file's own timing.
const SubtitleTiming subtitleTimingAsIs = (delay: 0, speed: 1);

/// What the "Sync automatically" button shows and does.
@immutable
class SubtitleAutoSync {
  const SubtitleAutoSync({this.onSync, this.onUndo, this.busy = false});

  /// No button: an embedded subtitle, casting, or no FFmpeg in this build.
  static const unavailable = SubtitleAutoSync();

  /// Starts a sync; `null` hides the button (or disables it while [busy]).
  final VoidCallback? onSync;

  /// Puts back the timing from before the last sync; `null` when there is none.
  final VoidCallback? onUndo;

  /// A sync is running.
  final bool busy;

  /// Whether the Sync tab shows the button at all.
  bool get shown => onSync != null || busy;
}

/// The on-screen message after a sync; none after one that was stopped.
String? subtitleSyncMessage(AppLocalizations l, SubtitleSyncResult result) => switch (result.status) {
  SubtitleSyncStatus.improved when (result.speed - 1).abs() > 1e-6 => l.osdSubtitlesSyncedRate(
    formatSubDelay(result.delaySecs),
  ),
  SubtitleSyncStatus.improved => l.osdSubtitlesSynced(formatSubDelay(result.delaySecs)),
  SubtitleSyncStatus.alreadyInSync => l.osdSubtitlesAlreadyInSync,
  SubtitleSyncStatus.noBetterFit => l.osdSubtitleSyncNoFit,
  SubtitleSyncStatus.notEnoughSpeech => l.osdSubtitleSyncNotEnoughSpeech,
  SubtitleSyncStatus.needsDownload => l.osdSubtitleSyncNeedsDownload,
  SubtitleSyncStatus.unavailable => l.osdSubtitleSyncFailed,
  SubtitleSyncStatus.cancelled => null,
};

/// The timing to show after [result], given the one in use now.
SubtitleTiming timingAfterSync(SubtitleTiming now, SubtitleSyncResult result) =>
    result.status == SubtitleSyncStatus.improved ? (delay: snapSubDelay(result.delaySecs), speed: result.speed) : now;

/// mpv's `sub-speed` text for [speed] (enough digits for 25 / 23.976).
String mpvSubSpeed(double speed) => speed.toStringAsFixed(6);
