/// The player's own volume, on top of the system volume: 100 % plays the file
/// as mixed, up to 200 % mpv amplifies it in software (quiet films, weak laptop
/// speakers). Every player starts at 100 %.
library;

/// The loudest the player goes, in percent (mpv's `volume-max`).
const double kMaxPlayerVolume = 200;

/// The file as mixed: where every player starts, and where a step that
/// would cross it stops first.
const double kNormalPlayerVolume = 100;

/// How close to 100 % a dragged volume snaps to it.
const double _snapRange = 3;

/// [volume] kept between 0 and [kMaxPlayerVolume].
double clampPlayerVolume(double volume) => volume.clamp(0.0, kMaxPlayerVolume).toDouble();

/// Whether [volume] amplifies the sound (above 100 %).
bool isBoostedVolume(double volume) => volume > kNormalPlayerVolume + 0.5;

/// The volume one key press or wheel notch of [delta] percent moves to. A
/// step that would cross 100 % stops there, so going past it into the boost
/// (or back down out of it) always takes one more, deliberate step.
double stepPlayerVolume(double current, double delta) {
  final next = clampPlayerVolume(current + delta);
  final crossesUp = current < kNormalPlayerVolume - 0.5 && next > kNormalPlayerVolume;
  final crossesDown = current > kNormalPlayerVolume + 0.5 && next < kNormalPlayerVolume;
  return crossesUp || crossesDown ? kNormalPlayerVolume : next;
}

/// A volume picked by dragging (a slider, a swipe): near 100 % it snaps to
/// 100 %, so the normal level is easy to find again.
double snapPlayerVolume(double volume) {
  final v = clampPlayerVolume(volume);
  return (v - kNormalPlayerVolume).abs() < _snapRange ? kNormalPlayerVolume : v;
}

/// The volume a swipe of [dy] logical pixels (negative = up) over a video
/// [height] pixels tall moves [start] to: the full height is the full range.
double swipePlayerVolume(double start, double dy, double height) {
  if (height <= 0) return clampPlayerVolume(start);
  return snapPlayerVolume(start - dy / height * kMaxPlayerVolume);
}

/// The volume after a hardware volume key the system didn't use (Android:
/// volume up with the system volume already at its maximum, or volume down
/// while boosted). Up boosts in 10 % steps; down only takes the boost away,
/// never below 100 % (from there the system volume goes down as usual).
double hardwareKeyBoostVolume(double current, {required bool up}) {
  if (up) return stepPlayerVolume(current, 10);
  final next = current - 10;
  return next < kNormalPlayerVolume ? kNormalPlayerVolume : next;
}
