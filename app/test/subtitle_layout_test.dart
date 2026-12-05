import 'package:flutter/painting.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/player/application/subtitle_layout.dart';

void main() {
  group('subtitleLift', () {
    test('clears the controls (seek bar included) while they show', () {
      final lift = subtitleLift(controlsVisible: true, chromeHeight: 132, playerHeight: 1000);
      expect(lift, greaterThan(132));
    });

    test('sits a little above the bottom edge otherwise', () {
      expect(subtitleLift(controlsVisible: false, chromeHeight: 132, playerHeight: 1000), 50);
      // Small and huge windows stay within sensible bounds.
      expect(subtitleLift(controlsVisible: false, chromeHeight: 132, playerHeight: 300), 24);
      expect(subtitleLift(controlsVisible: false, chromeHeight: 132, playerHeight: 2160), 64);
    });

    test('adds the bottom safe area (phones)', () {
      final plain = subtitleLift(controlsVisible: false, chromeHeight: 132, playerHeight: 400);
      final inset = subtitleLift(
        controlsVisible: false,
        chromeHeight: 132,
        playerHeight: 400,
        bottomInset: 20,
      );
      expect(inset - plain, 20);
    });
  });

  group('mpvSubMarginY', () {
    const window = Size(1482, 840);

    test('counts from the bottom of the picture, in 720-tall pixels', () {
      // Picture fills the player: the lift maps 1:1, scaled to 720.
      expect(mpvSubMarginY(lift: 144, player: const Size(1280, 720), video: const Size(1920, 1080)), 144);
      expect(mpvSubMarginY(lift: 144, player: const Size(2560, 1440), video: const Size(1920, 1080)), 72);
    });

    test('letterbox bars count towards clearing the controls', () {
      // 2.35:1 film in a 1482x840 window: picture 631 px tall, 104.5 px bars.
      final m = mpvSubMarginY(lift: 144, player: window, video: const Size(1920, 818));
      final abovePicture = m * 631.4 / 720; // back to window pixels
      expect(abovePicture, closeTo(144 - 104.5, 1));
    });

    test('stays inside the picture when the bars are taller than the lift', () {
      final m = mpvSubMarginY(lift: 42, player: window, video: const Size(1920, 818));
      expect(m, greaterThan(0));
      expect(m * 631.4 / 720, closeTo(631.4 * 0.05, 1));
    });

    test('cropped to fill: adds the part of the picture below the window', () {
      // 2.35:1 film cropped into 16:9: picture 1080 tall in a 608 tall window.
      final m = mpvSubMarginY(
        lift: 40,
        player: const Size(1080, 608),
        video: const Size(1920, 818),
        cover: true,
      );
      final picture = 818 * (1080 / 1920 > 608 / 818 ? 1080 / 1920 : 608 / 818);
      final below = (picture - 608) / 2;
      expect(m * picture / 720, closeTo(40 + below, 1));
    });

    test('falls back to mpv default without a size', () {
      expect(mpvSubMarginY(lift: 100, player: Size.zero, video: Size.zero), mpvDefaultSubMarginY);
    });

    test('never goes past the middle of the picture', () {
      expect(mpvSubMarginY(lift: 5000, player: const Size(1280, 720), video: const Size(1280, 720)), 600);
    });
  });

  group('subtitleTextStyle', () {
    test('uses the chosen color and size', () {
      final s = subtitleTextStyle(hexColor: '#FFFF00', scale: 1.5, background: 'outline');
      expect(s.color, const Color(0xFFFFFF00));
      expect(s.fontSize, 48);
      expect(s.backgroundColor, isNull);
      expect(s.shadows, isNotEmpty);
    });

    test('box draws a dark background without an outline', () {
      final s = subtitleTextStyle(hexColor: '#FFFFFF', scale: 1, background: 'box');
      expect(s.backgroundColor, isNotNull);
      expect(s.shadows, isNull);
    });

    test('a broken color falls back to white', () {
      final s = subtitleTextStyle(hexColor: 'nope', scale: 1, background: 'none');
      expect(s.color, const Color(0xFFFFFFFF));
    });
  });
}
