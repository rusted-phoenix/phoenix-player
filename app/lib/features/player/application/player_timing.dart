/// Positive offsets play audio later. Keep steps integral when dragging.
const audioDelayLimitMs = 2000;
const audioDelayStepMs = 50;

int snapAudioDelay(num milliseconds) =>
    (milliseconds.clamp(-audioDelayLimitMs, audioDelayLimitMs) / audioDelayStepMs).round() * audioDelayStepMs;

String signedDelay(int milliseconds) => milliseconds > 0 ? '+$milliseconds' : '$milliseconds';

/// Live streams and files still opening have no meaningful finish time.
DateTime? playbackEndsAt(DateTime now, Duration position, Duration duration, double speed) {
  if (duration <= Duration.zero || speed <= 0 || !speed.isFinite) return null;
  final remaining = duration - (position.isNegative ? Duration.zero : position);
  return now.add(remaining.isNegative ? Duration.zero : remaining * (1 / speed));
}
