import 'package:flutter/foundation.dart';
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
///   once per error object, with its full detail. Personal details are shortened
///   on the Rust side before anything is written.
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
  msg = msg
      .replaceFirst(RegExp(r'^AnyhowException\('), '')
      .replaceFirst(RegExp(r'\)$'), '');
  for (final marker in const ['Stack backtrace', 'Caused by:']) {
    final idx = msg.indexOf(marker);
    if (idx >= 0) msg = msg.substring(0, idx);
  }
  msg = msg
      .replaceFirst(RegExp(r'^sources network error:\s*', caseSensitive: false), '')
      .replaceFirst(RegExp(r'^sources parse error:\s*', caseSensitive: false), '')
      .replaceFirst(RegExp(r'^invalid source query:\s*', caseSensitive: false), '')
      .replaceFirst(RegExp(r'^(Exception|PlatformException):\s*'), '')
      .trim();
  if (msg.contains('404 Not Found')) {
    return currentL10n.errorNoManifest;
  }
  return msg.isEmpty ? currentL10n.operationFailed : msg;
}

/// The full error for the log: Rust's cause chain without its (symbol-less)
/// backtrace, or the Dart error with the first lines of its stack.
String errorDetail(Object err, [StackTrace? stack]) {
  var text = err is AnyhowException ? err.message : '$err';
  final trace = text.indexOf('Stack backtrace');
  if (trace >= 0) text = text.substring(0, trace);
  text = text.trim();
  if (stack != null && err is! AnyhowException) {
    final lines = '$stack'.split('\n').where((l) => l.trim().isNotEmpty).take(12);
    text = '$text\n${lines.join('\n')}';
  }
  return text;
}

/// Goes up with every entry written, so the Settings panel can recount.
final ValueNotifier<int> errorLogRevision = ValueNotifier<int>(0);

/// Errors already written, so an error shown on every rebuild is logged once.
final Expando<bool> _logged = Expando<bool>('logged error');

/// Writes [error] to the on-device error log under [source] (`downloads`,
/// `settings`, ...), with [shown] as its one-line message (default: its short
/// text). An error object is written once however often this is called. Never
/// throws: when the log can't be written (tests, before startup) nothing happens.
void logError(String source, Object error, {StackTrace? stack, String? shown}) {
  try {
    if (_logged[error] == true) return;
    _logged[error] = true;
  } on ArgumentError {
    // Strings, numbers and records can't be marked: log them every time.
  }
  try {
    diagnostics.logError(
      source: source,
      message: shown ?? friendlyError(error),
      detail: errorDetail(error, stack),
    );
    errorLogRevision.value++;
  } catch (_) {
    // The log is a help, never a reason to fail.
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
  StackTrace? stack,
  String Function(String reason)? describe,
  bool notify = true,
}) {
  final reason = friendlyError(error);
  final shown = describe == null ? reason : describe(reason);
  logError(source, error, stack: stack, shown: shown);
  if (notify) showErrorNotice(shown);
  return shown;
}
