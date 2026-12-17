import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart' show AnyhowException;

import '../../../l10n/l10n.dart';
import '../../diagnostics/application/error_report.dart';

/// A device that stopped answering: the cast layer's own deadline, or a socket
/// timeout (Windows 10060, Linux/Android 110 and 11, macOS/iOS 60 and 35).
final _noAnswer = RegExp(r'no answer from the cast device|timed out|\(os error (10060|110|11|60|35)\)', caseSensitive: false);

/// Short text for a cast error: a translated sentence for a device that stopped
/// answering, else the device's own words, without the Rust backtrace,
/// cause chain or the wrapper prefixes the cast layers add. A failure category
/// goes to the on-device error log.
String friendlyCastError(Object e, {String operation = 'cast'}) {
  final text = _castErrorText(e);
  logError(operation, e);
  return text;
}

String _castErrorText(Object e) {
  var msg = e is AnyhowException ? e.message : '$e';
  if (_noAnswer.hasMatch(msg)) return currentL10n.castErrorNoAnswer;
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
  // The wrapper's closing parenthesis is still there when nothing was cut after it.
  if (wrapped && !cut && msg.endsWith(')')) msg = msg.substring(0, msg.length - 1);
  for (final prefix in const [
    'cast protocol error:',
    'cast network error:',
    'an internal error occurred,',
  ]) {
    if (msg.toLowerCase().startsWith(prefix)) msg = msg.substring(prefix.length).trim();
  }
  return msg;
}
