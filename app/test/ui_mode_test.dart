import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/ui/mobile/mobile_platform.dart';

UiMode _modeFor(TargetPlatform platform, {required bool tv}) {
  debugDefaultTargetPlatformOverride = platform;
  isAndroidTv = tv;
  final container = ProviderContainer();
  try {
    return container.read(uiModeProvider);
  } finally {
    container.dispose();
    debugDefaultTargetPlatformOverride = null;
    isAndroidTv = false;
  }
}

void main() {
  test('Android TV gets the TV mode, Android phones the mobile one', () {
    expect(_modeFor(TargetPlatform.android, tv: true), UiMode.tv);
    expect(_modeFor(TargetPlatform.android, tv: false), UiMode.mobile);
    expect(_modeFor(TargetPlatform.iOS, tv: false), UiMode.mobile);
    expect(_modeFor(TargetPlatform.windows, tv: false), UiMode.desktop);
  });

  test('TV uses the big-screen (desktop) layouts', () {
    expect(UiMode.tv.isBigScreen, isTrue);
    expect(UiMode.desktop.isBigScreen, isTrue);
    expect(UiMode.mobile.isBigScreen, isFalse);
  });
}
