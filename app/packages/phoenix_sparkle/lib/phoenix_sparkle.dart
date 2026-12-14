/// Sparkle 2 (macOS) for Phoenix Player's in-app updates.
///
/// The app's own update check finds new releases; this only asks Sparkle to check its
/// feed (`SUFeedURL` in the app's Info.plist) and show its own update window, which
/// downloads, verifies (EdDSA, `SUPublicEDKey`), installs and relaunches.
library;

import 'package:flutter/services.dart';

const MethodChannel _channel = MethodChannel('app.phoenix.player/sparkle');

/// Opens Sparkle's update window and checks the feed. macOS only.
Future<void> sparkleCheckForUpdates() => _channel.invokeMethod<void>('checkForUpdates');
