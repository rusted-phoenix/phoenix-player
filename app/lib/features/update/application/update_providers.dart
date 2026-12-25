import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:package_info_plus/package_info_plus.dart';

import '../../../src/rust/api/cast.dart' as cast_api;
import '../../../src/rust/api/update.dart' as update_api;

/// The running app's version (`0.1.0`), read from the platform package metadata
/// (Windows: the exe's product version, set by `flutter build --build-name`).
final appVersionProvider = FutureProvider<String>((ref) async {
  final info = await PackageInfo.fromPlatform();
  return info.version;
});

/// Asks GitHub Releases whether a version newer than the given one is published.
typedef UpdateChecker = Future<update_api.UpdateCheckItem> Function(String currentVersion);

/// The update check implementation (Rust `phoenix-update`; replaced in tests).
final updateCheckerProvider = Provider<UpdateChecker>(
  (ref) => (currentVersion) => update_api.checkForUpdate(currentVersion: currentVersion),
);

/// Latest update check result: `null` until a check has run.
class UpdateCheckNotifier extends AsyncNotifier<update_api.UpdateCheckItem?> {
  bool _running = false;

  @override
  Future<update_api.UpdateCheckItem?> build() async => null;

  /// Runs one check (startup or Settings → Check now). Returns the result, or `null`
  /// when it failed or another check is already running.
  Future<update_api.UpdateCheckItem?> check() async {
    if (_running) return null;
    _running = true;
    state = const AsyncLoading();
    try {
      final next = await AsyncValue.guard(() async {
        final version = await ref.read(appVersionProvider.future);
        return ref.read(updateCheckerProvider)(version);
      });
      if (!ref.mounted) return null;
      state = next;
      return next.value;
    } finally {
      _running = false;
    }
  }
}

/// Update check state shared by the startup notice and Settings.
final updateCheckProvider =
    AsyncNotifierProvider<UpdateCheckNotifier, update_api.UpdateCheckItem?>(
  UpdateCheckNotifier.new,
);

/// Whether a video plays away from the player page: on a cast device or in another
/// player. An update never restarts the app then.
final playingElsewhereProvider = Provider<bool Function()>(
  (ref) => () {
    try {
      return cast_api.activeCastSession() != null;
    } catch (_) {
      return false;
    }
  },
);

/// Whether the update window is open. It shows what the notice would say.
class UpdateWindowOpen extends Notifier<bool> {
  @override
  bool build() => false;

  /// Set by `showUpdateWindow` only.
  void set({required bool open}) => state = open;
}

/// Whether the update window is open.
final updateWindowOpenProvider = NotifierProvider<UpdateWindowOpen, bool>(UpdateWindowOpen.new);
