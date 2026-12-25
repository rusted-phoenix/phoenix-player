import 'dart:async';
import 'dart:io';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:path_provider/path_provider.dart';
import 'package:phoenix_sparkle/phoenix_sparkle.dart' as sparkle;
import 'package:phoenix_sparkle/phoenix_sparkle.dart' show SparklePhase, SparkleStatus;

import '../../../src/rust/api/update.dart' as update_api;
import '../../../ui/mobile/mobile_platform.dart' show openExternalLink;
import 'update_providers.dart';
import '../../diagnostics/application/error_report.dart';

/// Why an in-app update stopped (shown translated in Settings and the notice).
enum UpdateInstallError {
  network,
  verification,
  storage,
  notAvailable,
  installFailed,

  /// macOS: the app runs from the disk image or a quarantined folder.
  wrongFolder,
}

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

  /// The verified file, once [phase] is `ready` (macOS: Sparkle keeps its own).
  final String? path;
  final UpdateInstallError? error;
  final bool installing;

  bool get busy =>
      installing ||
      phase == update_api.UpdateDownloadPhase.verifying ||
      phase == update_api.UpdateDownloadPhase.downloading;

  bool get ready => !installing && phase == update_api.UpdateDownloadPhase.ready;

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

  /// macOS: Sparkle looks for the update, downloads and prepares it.
  Future<void> startSparkle();

  /// Where Sparkle stands.
  Future<SparkleStatus> sparkleStatus();

  /// Restarts into the update Sparkle has prepared. Sparkle quits the app.
  Future<void> installSparkle();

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
  Future<void> startSparkle() => sparkle.sparkleStart();

  @override
  Future<SparkleStatus> sparkleStatus() => sparkle.sparkleStatus();

  @override
  Future<void> installSparkle() => sparkle.sparkleInstall();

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

/// Our reason for one of Sparkle's `SUError` codes.
UpdateInstallError _sparkleError(int code) => switch (code) {
      // SUAppcastError, SUDownloadError.
      1002 || 2001 => UpdateInstallError.network,
      // SUAppcastParseError, SUUnarchivingError, SUSignatureError, SUValidationError.
      1000 || 3000 || 3001 || 3002 => UpdateInstallError.verification,
      // SUTemporaryDirectoryError.
      2000 => UpdateInstallError.storage,
      // SUNoUpdateError.
      1001 => UpdateInstallError.notAvailable,
      // SURunningFromDiskImageError, SURunningTranslocated.
      1003 || 1005 => UpdateInstallError.wrongFolder,
      _ => UpdateInstallError.installFailed,
    };

/// Runs an in-app update: "Update now" → download + verify → "Restart to update" /
/// "Install". Releases that can't be installed in the app open their page instead.
class UpdateInstallNotifier extends Notifier<UpdateInstallState> {
  /// How the running or finished update is installed.
  update_api.UpdateInstallMethod? _method;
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
      case update_api.UpdateInstallMethod.windowsInstaller:
      case update_api.UpdateInstallMethod.androidPackage:
        if (state.ready && state.version == check.latestVersion) {
          await install();
          return;
        }
        final sparkle = check.installMethod == update_api.UpdateInstallMethod.sparkle;
        _method = check.installMethod;
        state = UpdateInstallState(
          phase: update_api.UpdateDownloadPhase.verifying,
          version: check.latestVersion,
        );
        try {
          if (sparkle) {
            await platform.startSparkle();
          } else {
            await platform.startDownload(await ref.read(appVersionProvider.future));
          }
        } catch (e) {
          debugPrint('Update download did not start');
          logError('update.download', e);
          state = UpdateInstallState(
            phase: update_api.UpdateDownloadPhase.failed,
            error: sparkle ? UpdateInstallError.installFailed : UpdateInstallError.network,
          );
          return;
        }
        _startPolling();
    }
  }

  void _startPolling() {
    _poll?.cancel();
    _poll = Timer.periodic(kUpdatePollInterval, (_) => unawaited(_refresh()));
  }

  Future<void> _refresh() async {
    final previous = state;
    final sparkle = _method == update_api.UpdateInstallMethod.sparkle;
    // Only Sparkle is still followed while it installs: Android answers by itself.
    if (!state.busy || (state.installing && !sparkle)) return;
    final platform = ref.read(updatePlatformProvider);
    final next =
        sparkle ? _fromSparkle(await platform.sparkleStatus()) : _fromDownload(await platform.status());
    if (!ref.mounted || !identical(state, previous)) return;
    if (next.error case final error?) {
      logError('update.download', switch (error) {
        UpdateInstallError.network => DiagnosticFailure.network,
        UpdateInstallError.verification => DiagnosticFailure.verification,
        UpdateInstallError.storage => DiagnosticFailure.storage,
        UpdateInstallError.notAvailable => DiagnosticFailure.unavailable,
        UpdateInstallError.installFailed || UpdateInstallError.wrongFolder => DiagnosticFailure.failed,
      });
    }
    if (!next.busy) _poll?.cancel();
    state = next;
  }

  UpdateInstallState _fromDownload(update_api.UpdateDownloadStatus s) => UpdateInstallState(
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

  UpdateInstallState _fromSparkle(SparkleStatus s) => UpdateInstallState(
        phase: switch (s.phase) {
          SparklePhase.idle => update_api.UpdateDownloadPhase.idle,
          SparklePhase.checking || SparklePhase.preparing => update_api.UpdateDownloadPhase.verifying,
          SparklePhase.downloading => update_api.UpdateDownloadPhase.downloading,
          SparklePhase.ready || SparklePhase.installing => update_api.UpdateDownloadPhase.ready,
          SparklePhase.failed => update_api.UpdateDownloadPhase.failed,
        },
        version: state.version,
        downloaded: s.received,
        total: s.total,
        error: s.phase == SparklePhase.failed ? _sparkleError(s.errorCode) : null,
        // Asked to install, it may still say "ready" once.
        installing: s.phase == SparklePhase.installing || (state.installing && s.phase == SparklePhase.ready),
      );

  /// "Restart to update" (Windows, macOS) / "Install" (Android) once the update is verified.
  Future<void> install() async {
    final path = state.path;
    final method = _method;
    if (!state.ready || method == null) return;
    state = UpdateInstallState(
      phase: state.phase,
      version: state.version,
      path: path,
      downloaded: state.downloaded,
      total: state.total,
      installing: true,
    );
    final platform = ref.read(updatePlatformProvider);
    try {
      if (method == update_api.UpdateInstallMethod.sparkle) {
        await platform.installSparkle();
        if (ref.mounted) _startPolling();
      } else {
        await platform.install(method, path!);
      }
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
