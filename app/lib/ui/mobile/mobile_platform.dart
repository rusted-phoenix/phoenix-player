import 'dart:io' show Platform;

import 'dart:ui' show PlatformDispatcher;

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/services.dart';
import 'package:url_launcher/url_launcher.dart';

import '../../src/rust/api/app.dart' as rust_app;
import '../desktop/window_chrome.dart' show isDesktopHost;
import '../theme/phoenix_frost_backdrop.dart' show phoenixSmoothScreen;

/// True on Android and iOS (phones and tablets).
bool get isMobileHost => !kIsWeb && (Platform.isAndroid || Platform.isIOS);

/// True when running in the Android emulator (set by [detectDevice]).
bool isAndroidEmulator = false;

/// True on an Android TV / Google TV device (set by [detectDevice]): the app
/// shows the landscape big-screen UI driven by the remote's D-pad.
bool isAndroidTv = false;

const _deviceChannel = MethodChannel('app.phoenix.player/device');

/// Reads device facts from the native side (`MainActivity.kt`) once at
/// startup. Never throws; defaults stay in place on failure.
Future<void> detectDevice() async {
  if (kIsWeb || !Platform.isAndroid) return;
  try {
    isAndroidEmulator = await _deviceChannel.invokeMethod<bool>('isEmulator') ?? false;
    isAndroidTv = await _deviceChannel.invokeMethod<bool>('isTv') ?? false;
    phoenixSmoothScreen = await _deviceChannel.invokeMethod<bool>('smoothsScreen') ?? true;
  } catch (_) {}
}

/// Android video output that bypasses OpenGL: the device's MediaCodec decoder
/// draws straight onto the video surface. See [androidDirectVideo].
bool useAndroidDirectVideo({required bool compatibilityMode}) =>
    !kIsWeb &&
    Platform.isAndroid &&
    androidDirectVideo(emulator: isAndroidEmulator, compatibilityMode: compatibilityMode);

/// Zoom of the picture in the direct output. Flutter's video texture on
/// Android 10+ ignores the decoder's crop, so its padding rows bleed in as a
/// green line at the picture's bottom or right edge; 1% (0.5% per side, ~10 px
/// on a 1080p screen) hides most of it. Only edges that touch the screen are
/// cut, so a 4:3 picture with side bars could still show it.
const double kDirectVideoEdgeTrim = 1.01;

/// The zoom the direct output needs: none on a TV, whose video texture applies
/// the decoder's crop (`MainActivity` picks it; the 1% zoom still left a green
/// line at the bottom there, real TV 2026-12-17), [kDirectVideoEdgeTrim] on phones.
double directVideoEdgeTrim({required bool tv}) => tv ? 1 : kDirectVideoEdgeTrim;

/// Whether an Android device plays through the direct MediaCodec output
/// (`vo=mediacodec_embed`) instead of mpv's OpenGL renderer (`vo=gpu`): in the
/// emulator (its software GLES can't give mpv an EGL context) and with
/// Compatibility video mode on, which is the default on TVs
/// ([compatibilityVideoModeByDefault]).
bool androidDirectVideo({required bool emulator, required bool compatibilityMode}) =>
    emulator || compatibilityMode;

/// Compatibility video mode when the user never chose: on for Android TV, off
/// elsewhere. mpv's renderer copies each hardware-decoded frame, and TV chips
/// hand 10-bit 4K frames over in a layout it misreads: a green picture that
/// never moves (real TV, 2026-12-12). The direct output plays them.
bool compatibilityVideoModeByDefault({required bool tv}) => tv;

/// Whether the on-screen keyboard is up: Android 11+ only, null when the
/// system can't tell (older Android, other platforms, errors). On a TV the
/// keyboard floats over the app and reports no height, so view insets can't.
Future<bool?> isSoftKeyboardShown() async {
  if (kIsWeb || !Platform.isAndroid) return null;
  try {
    return await _deviceChannel.invokeMethod<bool>('isKeyboardShown');
  } catch (_) {
    return null;
  }
}

/// Opens an `http(s)` link in the system browser.
///
/// Desktop goes through the Rust opener (no shell, validated URL). Phones
/// can't spawn `xdg-open`/`rundll32`, so they use the platform URL handler.
/// Never throws; other schemes are ignored.
Future<void> openExternalLink(String url) async {
  final uri = Uri.tryParse(url.trim());
  if (uri == null || (uri.scheme != 'https' && uri.scheme != 'http') || uri.host.isEmpty) {
    return;
  }
  try {
    if (isDesktopHost) {
      rust_app.openExternalUrl(url: uri.toString());
    } else {
      await launchUrl(uri, mode: LaunchMode.externalApplication);
    }
  } catch (_) {
    // No browser / bridge not initialised (widget tests): nothing to do.
  }
}

/// True on a phone-sized screen (shortest side < 600 dp), false on tablets
/// and TVs (a 1080p TV is only 540 dp tall but is never held in portrait).
bool get _isPhoneSized {
  if (isAndroidTv) return false;
  final views = PlatformDispatcher.instance.views;
  if (views.isEmpty) return true;
  final view = views.first;
  final size = view.physicalSize / view.devicePixelRatio;
  return size.shortestSide < 600;
}

/// Edge-to-edge app chrome with light status/navigation bar icons over the
/// dark UI; phones are held in portrait (the player switches to landscape
/// itself), tablets rotate freely, TVs stay as they are. No-op off mobile.
/// Call after [detectDevice].
Future<void> applyMobileSystemChrome() async {
  if (!isMobileHost) return;
  await SystemChrome.setPreferredOrientations(
    _isPhoneSized ? const [DeviceOrientation.portraitUp] : const [],
  );
  await SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge);
  SystemChrome.setSystemUIOverlayStyle(
    const SystemUiOverlayStyle(
      statusBarColor: Color(0x00000000),
      statusBarIconBrightness: Brightness.light,
      statusBarBrightness: Brightness.dark,
      systemNavigationBarColor: Color(0x00000000),
      systemNavigationBarIconBrightness: Brightness.light,
      systemNavigationBarContrastEnforced: false,
    ),
  );
}

/// Player mode on phones: landscape, system bars hidden (swipe to peek).
Future<void> enterMobilePlayerMode() async {
  if (!isMobileHost) return;
  try {
    await SystemChrome.setPreferredOrientations(const [
      DeviceOrientation.landscapeLeft,
      DeviceOrientation.landscapeRight,
    ]);
    await SystemChrome.setEnabledSystemUIMode(SystemUiMode.immersiveSticky);
  } catch (_) {}
}

/// Restores the app's normal orientation and edge-to-edge chrome.
Future<void> exitMobilePlayerMode() async {
  if (!isMobileHost) return;
  try {
    await applyMobileSystemChrome();
  } catch (_) {}
}
