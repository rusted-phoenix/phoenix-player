import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/player/application/player_volume.dart';

void main() {
  test('the volume goes up to 200 %, never past it or below 0', () {
    expect(kMaxPlayerVolume, 200);
    expect(clampPlayerVolume(250), 200);
    expect(clampPlayerVolume(-5), 0);
    expect(stepPlayerVolume(195, 10), 200);
    expect(stepPlayerVolume(200, 10), 200);
    expect(stepPlayerVolume(5, -10), 0);
  });

  test('a step that crosses 100 % stops there first', () {
    expect(stepPlayerVolume(95, 10), 100);
    expect(stepPlayerVolume(100, 10), 110);
    expect(stepPlayerVolume(105, -10), 100);
    expect(stepPlayerVolume(100, -10), 90);
    expect(stepPlayerVolume(90, 10), 100);
    expect(stepPlayerVolume(150, 5), 155);
  });

  test('a dragged volume snaps to 100 % near it', () {
    expect(snapPlayerVolume(98), 100);
    expect(snapPlayerVolume(102.5), 100);
    expect(snapPlayerVolume(110), 110);
    expect(snapPlayerVolume(300), 200);
  });

  test('a swipe over the full height covers the full range', () {
    expect(swipePlayerVolume(100, -500, 500), 200);
    expect(swipePlayerVolume(100, 500, 500), 0);
    expect(swipePlayerVolume(100, -125, 500), 150);
    expect(swipePlayerVolume(100, -5, 500), 100, reason: 'a small swipe stays snapped at 100 %');
    expect(swipePlayerVolume(120, 0, 0), 120);
  });

  test('hardware keys past the system maximum boost, and down only takes the boost away', () {
    expect(hardwareKeyBoostVolume(100, up: true), 110);
    expect(hardwareKeyBoostVolume(195, up: true), 200);
    expect(hardwareKeyBoostVolume(80, up: true), 90, reason: 'a lowered player volume comes back first');
    expect(hardwareKeyBoostVolume(150, up: false), 140);
    expect(hardwareKeyBoostVolume(105, up: false), 100);
    expect(isBoostedVolume(100), isFalse);
    expect(isBoostedVolume(110), isTrue);
  });
}
