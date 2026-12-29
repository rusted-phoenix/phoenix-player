import 'dart:async';
import 'dart:ffi';
import 'dart:io';
import 'dart:isolate';
import 'dart:ui' as ui;

import 'package:ffi/ffi.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';

import '../l10n/l10n.dart';

/// Command-line flag the relaunched app gets; the Windows runner waits for
/// that process id to exit (and strips the flag) before starting Flutter.
const String waitForPidFlag = '--wait-for-pid';

/// Decides when the GPU context Flutter draws with is gone for good.
///
/// On Windows a driver fault can leave Flutter's ANGLE/D3D11 context lost
/// (`EGL Error: Context Lost`). The engine never recreates it: the app keeps
/// running and builds frames, but nothing reaches the screen until a restart.
/// Frame timings still arrive for those failed frames, so they can't tell.
/// Instead, while the app builds frames, [tick] asks [probe] to rasterize
/// a tiny picture on the GPU. That fails when the render context can't be
/// made current, and times out when the raster thread is stuck.
/// [failuresToTrip] failed probes in a row call [onDead] once.
class RenderWatchdog {
  /// Creates a watchdog; it does nothing until [tick] is called.
  RenderWatchdog({required this.probe, required this.onDead, this.failuresToTrip = 2});

  /// Returns false when the GPU could not rasterize the probe picture.
  final Future<bool> Function() probe;

  /// Called once, after [failuresToTrip] failed probes in a row.
  final Future<void> Function() onDead;

  /// Consecutive failed probes that count as a dead render context.
  final int failuresToTrip;

  int _framesSinceCheck = 0;
  int _failures = 0;
  bool _checking = false;
  bool _tripped = false;

  /// Whether [onDead] has been called.
  bool get tripped => _tripped;

  /// Counts the app's frames from now on, when they are built. The engine
  /// reports drawn ones up to a second later, and from the very thread that may
  /// be stuck: a page opened after a quiet moment would never be reported.
  void watchFrames() => SchedulerBinding.instance.addPersistentFrameCallback((_) => onFrames(1));

  /// Records [count] frames that the app built.
  void onFrames(int count) => _framesSinceCheck += count;

  /// Probes the GPU if frames were built since the last check (or the last
  /// probe failed). Idle apps are never probed.
  Future<void> tick() async {
    if (_tripped || _checking) return;
    if (_framesSinceCheck == 0 && _failures == 0) return;
    _framesSinceCheck = 0;
    _checking = true;
    try {
      if (await probe()) {
        _failures = 0;
        return;
      }
      _failures++;
      if (_failures < failuresToTrip) return;
      _tripped = true;
      await onDead();
    } finally {
      _checking = false;
    }
  }

  /// Starts the watchdog on Windows. [args] are the app's launch arguments,
  /// passed on to the restarted instance.
  ///
  /// `PHOENIX_SIMULATE_RENDER_LOSS=1` makes every probe fail, to test the
  /// restart prompt without a driver fault.
  static void maybeStart(List<String> args) {
    if (kIsWeb || !Platform.isWindows) return;
    final simulate = Platform.environment['PHOENIX_SIMULATE_RENDER_LOSS'] == '1';
    final watchdog = RenderWatchdog(
      probe: simulate ? () async => false : probeGpu,
      onDead: () => _offerRestart(args),
    );
    watchdog.watchFrames();
    Timer.periodic(_interval, (timer) {
      if (watchdog.tripped) {
        timer.cancel();
        return;
      }
      unawaited(watchdog.tick());
    });
  }

  static const Duration _interval = Duration(seconds: 5);
}

/// Rasterizes a 1x1 picture on the GPU. False when the engine can't (lost
/// render context) or doesn't answer within [timeout] (stuck raster thread).
Future<bool> probeGpu({Duration timeout = const Duration(seconds: 5)}) async {
  final recorder = ui.PictureRecorder();
  ui.Canvas(recorder).drawRect(const ui.Rect.fromLTWH(0, 0, 1, 1), ui.Paint());
  final picture = recorder.endRecording();
  try {
    final image = await picture.toImage(1, 1).timeout(timeout);
    image.dispose();
    return true;
  } catch (e) {
    debugPrint('RenderWatchdog: GPU probe failed');
    return false;
  } finally {
    picture.dispose();
  }
}

/// Asks with a native message box (Flutter can't draw anymore) whether to
/// restart; on yes starts a new instance and ends this one at once.
Future<void> _offerRestart(List<String> args) async {
  final l10n = currentL10n;
  if (!await askRestart(l10n.renderLostTitle, l10n.renderLostBody)) return;
  try {
    await Process.start(
      Platform.resolvedExecutable,
      [...args, '$waitForPidFlag=$pid'],
      mode: ProcessStartMode.detached,
    );
  } catch (e) {
    debugPrint('RenderWatchdog: relaunch failed');
    return;
  }
  // TerminateProcess, not exit(): threads stuck in the graphics driver can
  // hang a normal shutdown. Store writes are atomic, so nothing is torn.
  _terminateProcess(_getCurrentProcess(), 0);
}

/// Whether the answer to the native question is Yes.
///
/// It waits on a thread of its own, not on the one that runs the app and its
/// window: that thread ends when the window is closed, and Windows then ends the
/// question with a Yes nobody gave. The app that was closed started again.
@visibleForTesting
Future<bool> askRestart(
  String title,
  String body, {
  int Function(String title, String body) show = _messageBox,
}) => Isolate.run(() => show(title, body) == _idYes);

const int _idYes = 6;
// MB_YESNO | MB_ICONWARNING | MB_SETFOREGROUND | MB_TOPMOST
const int _mbFlags = 0x4 | 0x30 | 0x10000 | 0x40000;

int _messageBox(String title, String body) {
  final user32 = DynamicLibrary.open('user32.dll');
  final messageBoxW = user32.lookupFunction<
      Int32 Function(IntPtr, Pointer<Utf16>, Pointer<Utf16>, Uint32),
      int Function(int, Pointer<Utf16>, Pointer<Utf16>, int)>('MessageBoxW');
  final text = body.toNativeUtf16();
  final caption = title.toNativeUtf16();
  try {
    // No owner window: its thread may be the one stuck in the driver.
    return messageBoxW(0, text, caption, _mbFlags);
  } finally {
    calloc
      ..free(text)
      ..free(caption);
  }
}

final DynamicLibrary _kernel32 = DynamicLibrary.open('kernel32.dll');
final int Function() _getCurrentProcess =
    _kernel32.lookupFunction<IntPtr Function(), int Function()>('GetCurrentProcess');
final int Function(int, int) _terminateProcess =
    _kernel32.lookupFunction<Int32 Function(IntPtr, Uint32), int Function(int, int)>(
        'TerminateProcess');
