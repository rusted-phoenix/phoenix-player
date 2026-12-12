import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart' show AnyhowException;

/// Short text for a cast error: the device's own words, without the Rust backtrace,
/// cause chain or the wrapper prefixes the cast layers add.
String friendlyCastError(Object e) {
  var msg = e is AnyhowException ? e.message : '$e';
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
