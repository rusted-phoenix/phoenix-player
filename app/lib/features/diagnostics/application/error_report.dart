import 'dart:async' show TimeoutException;
import 'dart:io' show SocketException;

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

// Reject unknown operations before the bridge. Rust checks both codes again.
const _operations = {
  'app',
  'accounts',
  'browse',
  'cast',
  'catalog',
  'downloads',
  'home',
  'library',
  'load',
  'player',
  'settings',
  'show',
  'sources',
  'startup',
  'startup.cache',
  'startup.migrate',
  'storage.credentials',
  'settings.catalog',
  'cast.convert',
  'subtitles',
  'update',
  'ui',
  'storage',
  'stream',
  'sources.manifest',
  'sources.validate',
  'sources.lookup',
  'sources.import',
  'sources.export',
  'downloads.pick',
  'downloads.inspect',
  'downloads.queue',
  'downloads.folder',
  'downloads.pause',
  'downloads.resume',
  'downloads.remove',
  'player.stream',
  'player.video',
  'player.open',
  'stream.init',
  'stream.open',
  'stream.seek',
  'subtitles.search',
  'subtitles.load',
  'accounts.save',
  'accounts.clear',
  'accounts.sign_in',
  'accounts.sign_out',
  'accounts.sync',
  'accounts.pair',
  'cast.discovery',
  'cast.start',
  'cast.control',
  'cast.seek',
  'settings.folder',
  'settings.clear_cache',
  'settings.reset',
  'settings.log_copy',
  'settings.log_folder',
  'settings.log_clear',
  'update.download',
  'update.install',
};

/// Failures already identified by an API or a player event.
enum DiagnosticFailure {
  videoOutput('video_output_failed'),
  videoChain('video_chain_failed'),
  verification('verification_failed'),
  network('network'),
  storage('storage_io'),
  unavailable('unavailable');

  const DiagnosticFailure(this.code);
  final String code;
}

// Match only a status in a recognized error envelope. Ignore response bodies,
// backtraces, arbitrary numbers and URLs, even if they contain other statuses.
final _httpStatus = RegExp(
  r'^(?:(?:sources network error|subtitle network error|catalog request failed|trakt network error): )?'
  r'(?:http status (?:client|server) error \(|trakt returned http |opensubtitles\.com http |http )'
  r'([45]\d\d)\b',
);

// Inspect a nested OS error only after an application-owned context line.
// A remote response can contain arbitrary text, including a fake cause chain.
final _folderCause = RegExp(
  r'^(?:could not open the cache folder|failed to open (?:explorer|finder|file manager))'
  r'\r?\n\r?\ncaused by:\r?\n +',
);

/// Only fixed codes may cross the diagnostic bridge. Never include captures,
/// exception text, runtime type names, stacks or translated UI messages.
String _failureKind(Object error) {
  if (error is DiagnosticFailure) return error.code;
  if (error is TimeoutException) return 'timeout';
  if (error is SocketException) return 'network';
  if (error is FormatException || error is ArgumentError) return 'invalid_input';
  if (error is Error) return 'unexpected';
  final raw = error is AnyhowException
      ? error.message
      : error is String
      ? error
      : '';
  final text = (raw.length > 512 ? raw.substring(0, 512) : raw).toLowerCase();
  final status = _httpStatus.firstMatch(text)?.group(1);
  if (status != null) {
    return switch (status) {
      '400' => 'http_400',
      '401' => 'http_401',
      '403' => 'http_403',
      '404' => 'http_404',
      '429' => 'http_429',
      '503' => 'http_503',
      _ => status.startsWith('5') ? 'http_5xx' : 'http_4xx',
    };
  }
  if (text.startsWith('sources parse error:') ||
      text.startsWith('invalid sources json:') ||
      text.startsWith('trakt response parse error:')) {
    return 'invalid_json';
  }
  if (text.startsWith('invalid source query: addon response exceeds size limit')) return 'response_too_large';
  if (text.startsWith('invalid source query: bundle response is not valid utf-8')) return 'invalid_encoding';
  if (text.startsWith('invalid source query: invalid addon url') ||
      text.startsWith('invalid source query: addon url must') ||
      text.startsWith('invalid source query: invalid bundle url') ||
      text.startsWith('invalid source query: bundle url must') ||
      text.startsWith('invalid catalog url')) {
    return 'invalid_url';
  }
  if (text.startsWith("couldn't add torrent: error decoding torrent") ||
      text.startsWith("couldn't add torrent: empty .torrent payload")) {
    return 'torrent_metadata_invalid';
  }
  if (text.startsWith("couldn't add torrent: invalid magnet link") ||
      text.startsWith("couldn't add torrent: unsupported torrent input") ||
      text.startsWith('empty torrent or magnet input') ||
      text.startsWith('torrent path is not a regular file')) {
    return 'invalid_input';
  }
  if (text.startsWith("couldn't add torrent: invalid torrent url") ||
      text.startsWith("couldn't add torrent: torrent url") ||
      text.startsWith("couldn't add torrent: refusing ")) {
    return 'invalid_url';
  }
  if (text.startsWith('not a valid magnet/url or readable file:')) return 'input_unreadable';
  if (text.startsWith('torrent file exceeds ') || text.startsWith("couldn't add torrent: .torrent payload exceeds ")) {
    return 'input_too_large';
  }
  if (text.startsWith('failed to read ') || text.startsWith("can't access folder ")) return 'storage_io';
  if (text.startsWith('timed out waiting for torrent metadata')) return 'metadata_timeout';
  if (text.startsWith('torrent has no video file')) return 'no_video';
  if (text.startsWith('episode_file_required')) return 'selection_required';
  if (text.startsWith('unknown stream ')) return 'stream_missing';
  if (text.startsWith('trakt sign-in was denied')) return 'authentication_rejected';
  if (text.startsWith('trakt sign-in expired')) return 'session_expired';
  if (text.startsWith('not enough space') || text.startsWith('disk full')) return 'storage_full';
  if (text.startsWith('timed out') ||
      text.startsWith('timeout') ||
      text.startsWith('no answer from the cast device') ||
      text.startsWith('trakt sign-in timed out')) {
    return 'timeout';
  }
  final cause = text.replaceFirst(_folderCause, '');
  if (cause.startsWith('access denied') || cause.startsWith('permission denied') || cause.startsWith('access is denied')) {
    return 'permission';
  }
  if (cause.startsWith('404 not found') || cause.startsWith('not found')) return 'not_found';
  if (text.startsWith('invalid ') || text.startsWith('parse error') || text.startsWith('subtitle parse error:')) {
    return 'invalid_input';
  }
  if (text.startsWith('network error') ||
      text.startsWith('connection refused') ||
      text.startsWith('sources network error:') ||
      text.startsWith('subtitle network error:') ||
      text.startsWith('trakt network error:') ||
      text.startsWith('catalog request failed:')) {
    return 'network';
  }
  if (text.startsWith('unavailable')) return 'unavailable';
  if (text.startsWith('decoding')) return 'decode';
  if (text.startsWith('cancelled')) return 'cancelled';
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
  // An enum value is shared across occurrences. Count every reported event.
  if (error is DiagnosticFailure) {
    _record(source, error);
    return;
  }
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
  _record(source, error);
}

void _record(String source, Object error) {
  try {
    final area = switch (source) {
      'flutter' || 'dart' => 'ui',
      _ => _operations.lookup(source) ?? 'app',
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
String reportError(String source, Object error, {String Function(String reason)? describe, bool notify = true}) {
  final reason = friendlyError(error);
  final shown = describe == null ? reason : describe(reason);
  logError(source, error);
  if (notify) showErrorNotice(shown);
  return shown;
}
