import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/mobile/mobile_platform.dart';

void main() {
  group('Compatibility video mode', () {
    test('is on by default on a TV only', () {
      // mpv's renderer turned 10-bit 4K into a still green picture on a real TV.
      expect(compatibilityVideoModeByDefault(tv: true), isTrue);
      expect(compatibilityVideoModeByDefault(tv: false), isFalse);
    });

    test('a setting the user never chose takes the device default when loaded', () {
      final never = AppSettings.fromStored(const AppSettings().toStored().copyWithCompat(null));
      expect(never.softwareVideoRendering, isFalse, reason: 'tests run as a desktop / phone');
      final chosenOff = AppSettings.fromStored(const AppSettings().toStored().copyWithCompat(false));
      expect(chosenOff.softwareVideoRendering, isFalse);
      final chosenOn = AppSettings.fromStored(const AppSettings().toStored().copyWithCompat(true));
      expect(chosenOn.softwareVideoRendering, isTrue);
    });

    test('on a TV, never chosen loads as on and a choice of off stays off', () {
      isAndroidTv = true;
      addTearDown(() => isAndroidTv = false);
      final never = AppSettings.fromStored(const AppSettings().toStored().copyWithCompat(null));
      expect(never.softwareVideoRendering, isTrue);
      final chosenOff = AppSettings.fromStored(const AppSettings().toStored().copyWithCompat(false));
      expect(chosenOff.softwareVideoRendering, isFalse);
    });
  });

  group('androidDirectVideo', () {
    test('direct decoder output with Compatibility video mode on, or in the emulator', () {
      expect(androidDirectVideo(emulator: false, compatibilityMode: true), isTrue);
      expect(androidDirectVideo(emulator: false, compatibilityMode: false), isFalse);
      expect(androidDirectVideo(emulator: true, compatibilityMode: false), isTrue);
    });

    test('the edge trim is a small zoom', () {
      expect(kDirectVideoEdgeTrim, greaterThan(1));
      expect(kDirectVideoEdgeTrim, lessThanOrEqualTo(1.02));
    });

    test('TVs show the whole picture: their video texture crops the padding itself', () {
      // The 1% zoom still left a green line at the bottom on a real TV.
      expect(directVideoEdgeTrim(tv: true), 1);
      expect(directVideoEdgeTrim(tv: false), kDirectVideoEdgeTrim);
    });
  });
}

extension on StoredSettingsItem {
  StoredSettingsItem copyWithCompat(bool? v) => StoredSettingsItem(
        defaultQualityHeight: defaultQualityHeight,
        startFullscreen: startFullscreen,
        downloadNextEpisode: downloadNextEpisode,
        keepCacheAfterPlayback: keepCacheAfterPlayback,
        language: language,
        downloadLimitKbps: downloadLimitKbps,
        uploadLimitKbps: uploadLimitKbps,
        seedingEnabled: seedingEnabled,
        shareDownloads: shareDownloads,
        customCacheDir: customCacheDir,
        softwareVideoRendering: v,
        defaultSubtitleLanguage: defaultSubtitleLanguage,
        subtitleScalePct: subtitleScalePct,
        subtitleColor: subtitleColor,
        subtitleBackground: subtitleBackground,
        audioPassthrough: audioPassthrough,
        dialogueBoost: dialogueBoost,
        windowX: windowX,
        windowY: windowY,
        windowWidth: windowWidth,
        windowHeight: windowHeight,
        windowMaximized: windowMaximized,
        streamAddons: streamAddons,
        subtitleAddons: subtitleAddons,
        customCatalogAddon: customCatalogAddon,
        killSwitchInterface: killSwitchInterface,
        uiLanguage: uiLanguage,
        checkForUpdates: checkForUpdates,
      );
}
