import 'dart:ffi';
import 'dart:io' show Platform;

import 'package:ffi/ffi.dart';
import 'package:flutter/foundation.dart' show visibleForTesting;
import 'package:flutter/gestures.dart';

/// The longest time from one press to the next in which both are a double-click, as
/// the user set it on this computer (Windows and macOS). Asked for each time: the user
/// may change it while the app runs.
Duration get doubleClickTime => debugDoubleClickTime ?? _systemDoubleClickTime();

/// Set in tests to a double-click time that doesn't depend on the computer.
@visibleForTesting
Duration? debugDoubleClickTime;

/// What Windows and macOS start with.
const _usual = Duration(milliseconds: 500);

Duration _systemDoubleClickTime() {
  // Both phone systems have one fixed time. Apple doesn't publish the iPhone's.
  if (Platform.isAndroid) return kDoubleTapTimeout;
  if (Platform.isIOS) return const Duration(milliseconds: 350);
  final ms = Platform.isWindows
      ? _windows?.doubleClickTime()
      : Platform.isMacOS
      ? _macDoubleClickTime()
      : null;
  return ms == null || ms <= 0 ? _usual : Duration(milliseconds: ms);
}

/// How long ago the press or release happened that the app is being told about now, where
/// Windows is asked. Flutter's own time of an event is there the moment it got to it, which
/// on a busy computer is late: a quick double-click would look like two clicks. Only right
/// while that event is handled; null where the time of the event is right already, and for
/// input that another program sent past the queue of Windows.
Duration? get inputDelay {
  final windows = _windows;
  if (windows == null || windows.inSentMessage() != 0) return null;
  // Both count milliseconds in 32 bits and start over after 49 days.
  final delay = Duration(milliseconds: (windows.tickCount() - windows.messageTime()) & 0xFFFFFFFF);
  return delay < longestInputDelay ? delay : null;
}

/// Anything above is no input the app is only now getting to.
const longestInputDelay = Duration(seconds: 10);

final _windows = Platform.isWindows ? _Windows.open() : null;

class _Windows {
  _Windows._(DynamicLibrary user32, DynamicLibrary kernel32)
    : doubleClickTime = user32.lookupFunction<Uint32 Function(), int Function()>('GetDoubleClickTime'),
      inSentMessage = user32.lookupFunction<Int32 Function(), int Function()>('InSendMessage'),
      messageTime = user32.lookupFunction<Int32 Function(), int Function()>('GetMessageTime'),
      tickCount = kernel32.lookupFunction<Uint32 Function(), int Function()>('GetTickCount');

  static _Windows? open() {
    try {
      return _Windows._(DynamicLibrary.open('user32.dll'), DynamicLibrary.open('kernel32.dll'));
    } on ArgumentError {
      return null;
    }
  }

  final int Function() doubleClickTime;
  final int Function() inSentMessage;
  final int Function() messageTime;
  final int Function() tickCount;
}

/// `NSEvent.doubleClickInterval` in milliseconds.
int? _macDoubleClickTime() {
  try {
    return _mac?.call();
  } on ArgumentError {
    return null;
  }
}

final int Function()? _mac = () {
  try {
    final objc = DynamicLibrary.process();
    final classNamed = objc
        .lookupFunction<Pointer<Void> Function(Pointer<Utf8>), Pointer<Void> Function(Pointer<Utf8>)>('objc_getClass');
    final selector = objc.lookupFunction<Pointer<Void> Function(Pointer<Utf8>), Pointer<Void> Function(Pointer<Utf8>)>(
      'sel_registerName',
    );
    final send = objc
        .lookupFunction<Double Function(Pointer<Void>, Pointer<Void>), double Function(Pointer<Void>, Pointer<Void>)>(
          'objc_msgSend',
        );
    return using((arena) {
      final event = classNamed('NSEvent'.toNativeUtf8(allocator: arena));
      final interval = selector('doubleClickInterval'.toNativeUtf8(allocator: arena));
      if (event == nullptr) return null;
      return () => (send(event, interval) * 1000).round();
    });
  } on ArgumentError {
    return null;
  }
}();
