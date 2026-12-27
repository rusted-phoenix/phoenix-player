// The page of a series whose episodes can't be loaded (no connection): it says so in plain words,
// offers to try again, and doesn't claim to look for streams.

import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_rust_bridge/flutter_rust_bridge_for_generated.dart' show AnyhowException;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';

import 'support/title_app.dart';

/// What Rust sends for a failed call: message, cause chain, backtrace.
final _rustError = AnyhowException(
  'could not reach the metadata source\n\nCaused by:\n    timed out\n\nStack backtrace:\n   0: <unknown>',
);

void main() {
  setUpAll(loadRealFont);

  for (final mode in UiMode.values) {
    testWidgets('${mode.name}: says so, and Retry loads it', (tester) async {
      var broken = true;
      final router = await pumpTitleApp(tester, mode, detailError: () => broken ? _rustError : null);
      unawaited(router.push('/show', extra: titleShows.first));
      await settleTitles(tester);
      expect(find.textContaining('Exception'), findsNothing);
      expect(find.textContaining('backtrace'), findsNothing);
      expect(find.textContaining('Finding streams'), findsNothing);
      expect(find.text('Retry'), findsOneWidget);

      broken = false;
      if (mode == UiMode.tv) {
        // The remote is on Retry already.
        await tester.sendKeyEvent(LogicalKeyboardKey.select);
      } else {
        await tester.tap(find.text('Retry'));
      }
      await settleTitles(tester);
      expect(find.text('Retry'), findsNothing);
      expect(find.textContaining('Pilot'), findsWidgets);
      if (mode == UiMode.tv) {
        expect(FocusManager.instance.primaryFocus, isNot(isA<FocusScopeNode>()), reason: 'the remote is on a button again');
      }
      await finishTitles(tester);
    });
  }
}
