/// Sparkle 2 (macOS) for Phoenix Player's in-app updates.
///
/// The app's own update check finds new releases and its own window asks the user. Sparkle
/// then reads its feed (`SUFeedURL` in the app's Info.plist), downloads and verifies the
/// update (EdDSA, `SUPublicEDKey`), installs it and starts the app again. It shows no
/// window of its own.
library;

import 'package:flutter/services.dart';

const MethodChannel _channel = MethodChannel('app.phoenix.player/sparkle');

/// Where an update by Sparkle stands. The names are the ones the plugin sends.
enum SparklePhase {
  /// Nothing runs. Also after the user refused macOS's password prompt.
  idle,

  /// Reading the feed.
  checking,

  /// Downloading: [SparkleStatus.received] of [SparkleStatus.total] bytes.
  downloading,

  /// Unpacking and verifying.
  preparing,

  /// Waits for [sparkleInstall].
  ready,

  /// The app is about to quit and start again as the new version.
  installing,

  /// Stopped: see [SparkleStatus.errorCode].
  failed,
}

/// One answer of [sparkleStatus].
class SparkleStatus {
  const SparkleStatus(this.phase, {this.received = 0, this.total = 0, this.errorCode = 0});

  final SparklePhase phase;
  final int received;

  /// Zero while unknown.
  final int total;

  /// Sparkle's `SUError` code when [phase] is [SparklePhase.failed], zero for other errors.
  final int errorCode;
}

/// Starts looking for the update, then downloads and prepares it. macOS only.
Future<void> sparkleStart() => _channel.invokeMethod<void>('start');

/// Where the update stands (poll it while it runs).
Future<SparkleStatus> sparkleStatus() async {
  final answer = await _channel.invokeMapMethod<String, Object?>('status') ?? const {};
  return SparkleStatus(
    SparklePhase.values.asNameMap()[answer['phase']] ?? SparklePhase.idle,
    received: answer['received'] as int? ?? 0,
    total: answer['total'] as int? ?? 0,
    errorCode: answer['errorCode'] as int? ?? 0,
  );
}

/// Restarts into the update once it is [SparklePhase.ready].
Future<void> sparkleInstall() => _channel.invokeMethod<void>('install');
