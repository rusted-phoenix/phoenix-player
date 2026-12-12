import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart' show AnyhowException;
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/cast/application/cast_error.dart';

void main() {
  test('a cast error shows the device message without the Rust backtrace', () {
    const message = 'cast protocol error: an internal error occurred, '
        'Invalid request (INVALID_MEDIA_SESSION_ID).\n\nStack backtrace:\n   0: <unknown>\n'
        '  11: BaseThreadInitThunk';
    expect(
      friendlyCastError(AnyhowException(message)),
      'Invalid request (INVALID_MEDIA_SESSION_ID).',
    );
    // Already a string (the wrapper's parentheses go too).
    expect(
      friendlyCastError('AnyhowException(cast network error: connection refused (os error 10061))'),
      'connection refused (os error 10061)',
    );
    expect(friendlyCastError('no active cast session'), 'no active cast session');
  });

  test('a device that stopped answering gets a translated message', () {
    const deadline = 'cast protocol error: an internal error occurred, no answer from the cast device in time';
    expect(friendlyCastError(AnyhowException(deadline)), "the device didn't answer in time");
    expect(
      friendlyCastError('cast protocol error: Resource temporarily unavailable (os error 11)'),
      "the device didn't answer in time",
    );
    expect(
      friendlyCastError('cast network error: A connection attempt failed (os error 10060)'),
      "the device didn't answer in time",
    );
    // Other errors keep the device's words.
    expect(friendlyCastError('connection refused (os error 10061)'), 'connection refused (os error 10061)');
  });
}
