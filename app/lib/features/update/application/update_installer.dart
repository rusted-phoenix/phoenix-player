import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:path_provider/path_provider.dart';
import 'package:phoenix_sparkle/phoenix_sparkle.dart';

import '../../../src/rust/api/update.dart' as update_api;
import '../../../ui/mobile/mobile_platform.dart' show openExternalLink;
import 'update_providers.dart';
import '../../diagnostics/application/error_report.dart';

/// Why an in-app update stopped (shown translated in Settings and the notice).
enum UpdateInstallError { network, verification, storage, notAvailable, installFailed }

/// In-app update progress (ADR 0032).
@immutable
class UpdateInstallState {
  const UpdateInstallState({
    this.phase = update_api.UpdateDownloadPhase.idle,
    this.version,
    this.downloaded = 0,
    this.total = 0,
    this.path,
    this.error,
    this.installing = false,
  });

  final update_api.UpdateDownloadPhase phase;

  /// Version being downloaded or ready (`1.2.3`).
  final String? version;
  final int downloaded;
  final int total;

  /// The verified file, once [phase] is `ready`.
  final String? path;
  final UpdateInstallError? error;
  final bool installing;

  bool get busy =>
      installing ||
      phase == update_api.UpdateDownloadPhase.verifying ||
      phase == update_api.UpdateDownloadPhase.downloading;

  bool get ready => !installing && phase == update_api.UpdateDownloadPhase.ready && path != null;

  /// 0–100 while downloading.
  int get percent => total <= 0 ? 0 : (downloaded * 100 ~/ total).clamp(0, 100);
}

/// The platform side of an update: downloading (Rust), then running the Windows
/// installer, Android's package installer, or Sparkle on macOS.
abstract class UpdatePlatform {
  /// Starts the verified download into the app's temp folder (Rust).
  Future<void> startDownload(String currentVersion);

  /// The download's progress.
  Future<update_api.UpdateDownloadStatus> status();

  /// Hands the verified file to the installer. Windows: never returns (the app quits).
  Future<void> install(update_api.UpdateInstallMethod method, String path);

  /// macOS: Sparkle's update window.
  Future<void> openSparkle();

  /// Opens the release page.
  Future<void> openReleasePage(String url);

  /// Android installer failures after the prompt (`PackageInstaller.STATUS_*`, 0 = ok).
  Stream<int> get installStatuses;

  /// Removes files left from an earlier update.
  Future<void> cleanUp();
}

/// Arguments for the Inno Setup installer (`app/windows/installer/phoenix.iss`): silent,
/// closes the running app, starts the new version when done.
const List<String> kWindowsInstallerArgs = [
  '/VERYSILENT',
  '/SUPPRESSMSGBOXES',
  '/NORESTART',
  '/CLOSEAPPLICATIONS',
  '/RELAUNCH=1',
];

const MethodChannel _androidChannel = MethodChannel('app.phoenix.player/update');

class _RealUpdatePlatform implements UpdatePlatform {
  final StreamController<int> _statuses = StreamController<int>.broadcast();

  _RealUpdatePlatform() {
    if (!kIsWeb && Platform.isAndroid) {
      _androidChannel.setMethodCallHandler((call) async {
        if (call.method == 'installStatus') {
          final args = (call.arguments as Map?) ?? const {};
          _statuses.add((args['status'] as int?) ?? 1);
        }
      });
    }
  }

  static Future<String> _dir() async =>
      '${(await getTemporaryDirectory()).path}${Platform.pathSeparator}phoenix-update';

  @override
  Future<void> startDownload(String currentVersion) async =>
      update_api.startUpdateDownload(currentVersion: currentVersion, dir: await _dir());

  @override
  Future<update_api.UpdateDownloadStatus> status() => update_api.updateDownloadStatus();

  @override
  Future<void> install(update_api.UpdateInstallMethod method, String path) async {
    switch (method) {
      case update_api.UpdateInstallMethod.windowsInstaller:
        await Process.start(path, kWindowsInstallerArgs, mode: ProcessStartMode.detached);
        // The installer closes and restarts the app; leave now so nothing is in use.
        // Store writes are atomic and torrents resume on the next start.
        exit(0);
      case update_api.UpdateInstallMethod.androidPackage:
        await _androidChannel.invokeMethod<void>('install', {'path': path});
      case update_api.UpdateInstallMethod.sparkle:
      case update_api.UpdateInstallMethod.releasePage:
        throw StateError('$method has no downloaded file');
    }
  }

  @override
  Future<void> openSparkle() => sparkleCheckForUpdates();

  @override
  Future<void> openReleasePage(String url) => openExternalLink(url);

  @override
  Stream<int> get installStatuses => _statuses.stream;

  @override
  Future<void> cleanUp() async {
    try {
      final dir = Directory(await _dir());
      if (await dir.exists()) await dir.delete(recursive: true);
    } catch (_) {
      debugPrint('Update clean-up failed');
    }
  }
}

/// The real platform side (replaced in tests).
final updatePlatformProvider = Provider<UpdatePlatform>((ref) => _RealUpdatePlatform());

/// How often the download progress is read while it runs.
const Duration kUpdatePollInterval = Duration(milliseconds: 300);

/// Runs an in-app update: "Update now" → download + verify → "Restart to update" /
/// "Install". Releases that can't be installed in the app open their page instead.
class UpdateInstallNotifier extends Notifier<UpdateInstallState> {
  Timer? _poll;
  StreamSubscription<int>? _statusSub;

  @override
  UpdateInstallState build() {
    final platform = ref.watch(updatePlatformProvider);
    _statusSub = platform.installStatuses.listen((status) {
      // 0 = STATUS_SUCCESS (the app is replaced); -1 = pending (handled natively);
      // 3 = STATUS_FAILURE_ABORTED: the user said no, which is no error.
      if (!state.installing || status == 0 || status == -1) return;
      state = UpdateInstallState(
        phase: update_api.UpdateDownloadPhase.ready,
        version: state.version,
        path: state.path,
        downloaded: state.downloaded,
        total: state.total,
        error: status == 3 ? null : UpdateInstallError.installFailed,
      );
    });
    ref.onDispose(() {
      _poll?.cancel();
      _statusSub?.cancel();
    });
    return const UpdateInstallState();
  }

  /// "Update now" for the latest check's result.
  Future<void> start() async {
    final check = ref.read(updateCheckProvider).value;
    if (check == null || !check.updateAvailable || state.busy) return;
    final platform = ref.read(updatePlatformProvider);
    switch (check.installMethod) {
      case update_api.UpdateInstallMethod.releasePage:
        final url = check.releaseUrl;
        if (url != null) await platform.openReleasePage(url);
      case update_api.UpdateInstallMethod.sparkle:
        await platform.openSparkle();
      case update_api.UpdateInstallMethod.windowsInstaller:
      case update_api.UpdateInstallMethod.androidPackage:
        if (state.ready && state.version == check.latestVersion) {
          await install();
          return;
        }
        state = UpdateInstallState(
          phase: update_api.UpdateDownloadPhase.verifying,
          version: check.latestVersion,
        );
        try {
          await platform.startDownload(await ref.read(appVersionProvider.future));
        } catch (e) {
          debugPrint('Update download did not start');
          logError('update.download', e);
          state = const UpdateInstallState(
            phase: update_api.UpdateDownloadPhase.failed,
            error: UpdateInstallError.network,
          );
          return;
        }
        _poll?.cancel();
        _poll = Timer.periodic(kUpdatePollInterval, (_) => unawaited(_refresh()));
    }
  }

  Future<void> _refresh() async {
    final previous = state;
    final s = await ref.read(updatePlatformProvider).status();
    if (!ref.mounted || !identical(state, previous) || !state.busy || state.installing) return;
    final next = UpdateInstallState(
      phase: s.phase,
      version: s.version ?? state.version,
      downloaded: s.downloaded.toInt(),
      total: s.total.toInt(),
      path: s.path,
      error: switch (s.failure) {
        null => null,
        update_api.UpdateFailure.network => UpdateInstallError.network,
        update_api.UpdateFailure.verification => UpdateInstallError.verification,
        update_api.UpdateFailure.storage => UpdateInstallError.storage,
        update_api.UpdateFailure.notAvailable => UpdateInstallError.notAvailable,
      },
    );
    if (s.failure case final failure?) {
      logError('update.download', switch (failure) {
        update_api.UpdateFailure.network => DiagnosticFailure.network,
        update_api.UpdateFailure.verification => DiagnosticFailure.verification,
        update_api.UpdateFailure.storage => DiagnosticFailure.storage,
        update_api.UpdateFailure.notAvailable => DiagnosticFailure.unavailable,
      });
    }
    if (!next.busy) _poll?.cancel();
    state = next;
  }

  /// "Restart to update" (Windows) / "Install" (Android) once the file is verified.
  Future<void> install() async {
    final path = state.path;
    final method = ref.read(updateCheckProvider).value?.installMethod;
    if (!state.ready || path == null || method == null) return;
    state = UpdateInstallState(
      phase: state.phase,
      version: state.version,
      path: path,
      downloaded: state.downloaded,
      total: state.total,
      installing: true,
    );
    try {
      await ref.read(updatePlatformProvider).install(method, path);
    } catch (e) {
      debugPrint('Update install failed');
      logError('update.install', e);
      if (!ref.mounted) return;
      state = UpdateInstallState(
        phase: update_api.UpdateDownloadPhase.ready,
        version: state.version,
        path: path,
        downloaded: state.downloaded,
        total: state.total,
        error: UpdateInstallError.installFailed,
      );
    }
  }
}

/// In-app update state shared by Settings and the startup notice.
final updateInstallProvider =
    NotifierProvider<UpdateInstallNotifier, UpdateInstallState>(UpdateInstallNotifier.new);
