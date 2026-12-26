import 'dart:async';
import 'dart:ui' show AppExitResponse;

import 'package:flutter/widgets.dart' show AppLifecycleListener;

/// Saves the playback position when the app goes: while a desktop app closes, and when
/// a phone puts it in the background, where the system may end it without a word.
class SaveOnLeave {
  SaveOnLeave(Future<void> Function() save) {
    _lifecycle = AppLifecycleListener(
      onHide: () => unawaited(save()),
      onExitRequested: () async {
        try {
          await save().timeout(limit);
        } catch (_) {
          // The app closes all the same.
        }
        return AppExitResponse.exit;
      },
    );
  }

  /// How long closing the app waits for a save at most.
  static const limit = Duration(seconds: 1);

  late final AppLifecycleListener _lifecycle;

  void dispose() => _lifecycle.dispose();
}
