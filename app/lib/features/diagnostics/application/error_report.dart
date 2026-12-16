import 'dart:async' show TimeoutException;

import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart' show SchedulerPhase;
import 'package:flutter/widgets.dart' show WidgetsBinding;
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart' show AnyhowException;

import '../../../l10n/l10n.dart';
import '../../../src/rust/api/diagnostics.dart' as diagnostics;
import '../../details/presentation/source_picker.dart' show formatBytes;
import '../../player/application/storage_space.dart';

/// How errors reach the user and the on-device error log:
///
/// - [friendlyError]: the short text for any error (no Rust backtrace or cause
///   chain).
/// - [logError]: writes an error to the error log (Settings → About → Error log),
///   once per error object, using only fixed diagnostic codes.
/// - [reportError]: both, and by default shows it in the app-wide error notice
///   ([ErrorNoticeHost]). Errors tied to one field or panel show inline with
///   `PhoenixErrorText` instead (`notify: false`).

/// Short, user-facing text for an error: Rust's `AnyhowException(...)` wrapper,
/// cause chain and backtrace stripped, known cases translated.
String friendlyError(Object err) {
  if ('$err'.contains('episode_file_required')) return currentL10n.chooseEpisodeFile;
  final short = parseNotEnoughSpace(err);
  if (short != null) {
    return currentL10n.notEnoughSpace(formatBytes(short.needed.toDouble()), formatBytes(short.available.toDouble()));
  }
  var msg = err is AnyhowException ? err.message : '$err';
  final wrapped = msg.startsWith('AnyhowException(');
  if (wrapped) msg = msg.substring('AnyhowException('.length);
  var cut = false;
  for (final marker in const ['Stack backtrace', 'Caused by:']) {
    final idx = msg.indexOf(marker);
    if (idx >= 0) {
      msg = msg.substring(0, idx);
      cut = true;
    }
  }
  msg = msg.trim();
  // The wrapper's closing parenthesis is still there when nothing was cut after
  // it; any other ")" belongs to the message ("... (os error 5)").
  if (wrapped && !cut && msg.endsWith(')')) msg = msg.substring(0, msg.length - 1);
  msg = msg
      .replaceFirst(RegExp(r'^sources network error:\s*', caseSensitive: false), '')
      .replaceFirst(RegExp(r'^sources parse error:\s*', caseSensitive: false), '')
      .replaceFirst(RegExp(r'^invalid source query:\s*', caseSensitive: false), '')
      .replaceFirst(RegExp(r'^(Exception|PlatformException):\s*'), '')
      .trim();
  return msg.isEmpty ? currentL10n.operationFailed : msg;
}

/// Only fixed codes may cross the diagnostic bridge. Never include captures,
/// exception text, runtime type names, stacks or translated UI messages.
String _failureKind(Object error) {
  if (error is TimeoutException) return 'timeout';
  if (error is FormatException || error is ArgumentError) return 'invalid_input';
  if (error is Error) return 'unexpected';
  final raw = error is AnyhowException ? error.message : error is String ? error : '';
  final text = (raw.length > 512 ? raw.substring(0, 512) : raw).toLowerCase();
  if (text.contains('not enough space') || text.contains('disk full')) return 'storage_full';
  if (text.contains('timed out') || text.contains('timeout')) return 'timeout';
  if (text.contains('access denied') || text.contains('permission denied') || text.contains('access is denied')) {
    return 'permission';
  }
  if (text.contains('404 not found')) return 'not_found';
  if (text.contains('invalid ') || text.contains('parse error')) return 'invalid_input';
  if (text.contains('network error') || text.contains('connection refused')) return 'network';
  if (text.contains('unavailable')) return 'unavailable';
  if (text.contains('decoding')) return 'decode';
  if (text.contains('cancelled')) return 'cancelled';
  return 'failed';
}

/// Goes up with every entry written, so the Settings panel can recount.
final ValueNotifier<int> errorLogRevision = ValueNotifier<int>(0);

/// Errors already written, so an error shown on every rebuild is logged once.
final Expando<bool> _logged = Expando<bool>('logged error');

/// The last error that couldn't be marked in [_logged] (a string, a record).
int? _lastUnmarked;

/// Logs a category once per error. Rust independently enforces the vocabulary
/// for both fields. Unknown areas are always generic.
void logError(String source, Object error) {
  try {
    if (_logged[error] == true) return;
    _logged[error] = true;
  } on ArgumentError {
    // Strings, numbers and records can't be marked: skip one that repeats the
    // last such error (the same text shown again on a rebuild).
    final key = Object.hash(source, error);
    if (key == _lastUnmarked) return;
    _lastUnmarked = key;
  }
  try {
    final area = switch (source) {
      'flutter' || 'dart' => 'ui',
      'accounts' || 'browse' || 'cast' || 'catalog' || 'downloads' || 'home' ||
      'library' || 'load' || 'player' || 'settings' || 'show' || 'sources' ||
      'startup' || 'subtitles' || 'update' => source,
      _ => 'app',
    };
    diagnostics.logError(area: area, kind: _failureKind(error));
    _bumpRevision();
  } catch (_) {
    // The log is a help, never a reason to fail.
  }
}

/// Tells listeners (the Settings panel) the log changed, after the current
/// frame when this runs during a build: errors shown inline are logged from
/// `build`, and a listener's setState must not run in the middle of it.
void _bumpRevision() {
  final binding = WidgetsBinding.instance;
  if (binding.schedulerPhase == SchedulerPhase.persistentCallbacks) {
    binding.addPostFrameCallback((_) => errorLogRevision.value++);
  } else {
    errorLogRevision.value++;
  }
}

/// One error shown in the app-wide notice.
@immutable
class ErrorNotice {
  /// Creates a notice; [id] tells two notices with the same text apart.
  const ErrorNotice(this.message, this.id);

  /// The text shown.
  final String message;

  /// Increases with every notice.
  final int id;
}

/// The error notice on screen, or `null`. [ErrorNoticeHost] shows it.
final ValueNotifier<ErrorNotice?> errorNotices = ValueNotifier<ErrorNotice?>(null);
int _noticeSeq = 0;

/// Shows [message] in the app-wide error notice (replacing one on screen).
void showErrorNotice(String message) {
  errorNotices.value = ErrorNotice(message, ++_noticeSeq);
}

/// Logs [error] (see [logError]) and returns the text to show: its short text,
/// passed through [describe] (e.g. `l.clearCacheFailed`). With [notify] (the
/// default) the text also appears in the app-wide error notice.
String reportError(
  String source,
  Object error, {
  String Function(String reason)? describe,
  bool notify = true,
}) {
  final reason = friendlyError(error);
  final shown = describe == null ? reason : describe(reason);
  logError(source, error);
  if (notify) showErrorNotice(shown);
  return shown;
}
