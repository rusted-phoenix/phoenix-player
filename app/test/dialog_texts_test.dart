// The windows that open over a page, in every language, on small phones and with large text:
// nothing may be cut off or pushed out of its place.

import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/cast/presentation/cast_picker_dialog.dart';
import 'package:phoenix/features/recommendations/presentation/recommendations_section.dart';
import 'package:phoenix/features/sources/presentation/sources_section.dart';
import 'package:phoenix/features/update/application/update_installer.dart';
import 'package:phoenix/features/update/application/update_providers.dart';
import 'package:phoenix/features/update/presentation/update_window.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/api/update.dart';
import 'package:phoenix/ui/theme/phoenix_theme.dart';

import 'support/text_check.dart';
import 'support/title_app.dart' show loadRealFont;

class _Platform implements UpdatePlatform {
  UpdateDownloadStatus next = _status(UpdateDownloadPhase.downloading);

  @override
  Future<UpdateDownloadStatus> status() async => next;

  @override
  Stream<int> get installStatuses => const Stream.empty();

  @override
  Future<void> noSuchMethod(Invocation invocation) async {}
}

UpdateDownloadStatus _status(UpdateDownloadPhase phase, {UpdateFailure? failure}) => UpdateDownloadStatus(
  phase: phase,
  version: '0.2.0',
  downloaded: BigInt.from(50 << 20),
  total: BigInt.from(100 << 20),
  failure: failure,
);

class _Settings extends SettingsNotifier {
  @override
  AppSettings build() => const AppSettings();
}

/// Addresses, and the sample in the import field.
bool _isExample(String text) => text.startsWith('https://') || text.startsWith('{');

void main() {
  setUpAll(loadRealFont);

  for (final locale in AppLocalizations.supportedLocales) {
    testWidgets('$locale: every text of a window on a phone can be read whole', (tester) async {
      debugDefaultTargetPlatformOverride = TargetPlatform.android;
      addTearDown(tester.view.reset);
      addTearDown(tester.platformDispatcher.clearAllTestValues);
      tester.view
        ..devicePixelRatio = 1
        ..physicalSize = const Size(360, 1400);
      tester.platformDispatcher.localesTestValue = [locale];
      final l = lookupAppLocalizations(locale);
      final platform = _Platform();
      final problems = <String>[];
      late BuildContext page;
      late WidgetRef ref;
      await tester.pumpWidget(
        ProviderScope(
          retry: (_, _) => null,
          overrides: [
            settingsProvider.overrideWith(_Settings.new),
            updatePlatformProvider.overrideWithValue(platform),
            appVersionProvider.overrideWith((ref) async => '0.1.0'),
            updateCheckerProvider.overrideWithValue(
              (_) async => const UpdateCheckItem(
                updateAvailable: true,
                latestVersion: '0.2.0',
                releaseUrl: 'https://github.com/example/app/releases/tag/v0.2.0',
                installMethod: UpdateInstallMethod.androidPackage,
                releaseNotes: '### Fixed\n\n- An old bug.',
              ),
            ),
          ],
          child: MaterialApp(
            localizationsDelegates: phoenixLocalizationsDelegates,
            supportedLocales: AppLocalizations.supportedLocales,
            theme: phoenixTheme(),
            home: Scaffold(
              body: Consumer(
                builder: (context, r, _) {
                  page = context;
                  ref = r..watch(updateCheckProvider);
                  return const SingleChildScrollView(child: SourcesSettingsSection());
                },
              ),
            ),
          ),
        ),
      );
      await tester.pump(const Duration(seconds: 1));

      Future<void> check(String name) async {
        problems.addAll(await textProblemsOnPhones(tester, name, height: 1400, byDesign: _isExample));
      }

      Future<void> close() async {
        tester.view.physicalSize = const Size(360, 1400);
        tester.platformDispatcher.textScaleFactorTestValue = 1;
        Navigator.of(page, rootNavigator: true).pop();
        await tester.pump(const Duration(seconds: 1));
        await tester.pump(const Duration(seconds: 1));
      }

      for (final (name, devices) in [
        ('cast, devices', const [CastDeviceItem(id: '1', name: 'TV', kind: 'chromecast', address: '192.0.2.1', model: 'TV')]),
        ('cast, none', const <CastDeviceItem>[]),
        ('cast, error', null),
      ]) {
        unawaited(
          showCastPickerDialog(page, discover: () async => devices ?? (throw Exception('dns error'))),
        );
        await tester.pump(const Duration(seconds: 1));
        await check(name);
        await close();
      }

      unawaited(confirmDiscardRecommendationDraft(page));
      await check('discard changes');
      // A phone on its side: the text scrolls, the buttons stay.
      tester.view.physicalSize = const Size(640, 360);
      await tester.pump(const Duration(seconds: 1));
      expect(tester.takeException(), isNull);
      for (final button in [l.recKeepEditing, l.recDiscardAction]) {
        expect(tester.getRect(find.text(button)).bottom, lessThan(360), reason: button);
      }
      await close();

      await tester.tap(find.text(l.importJsonUrl));
      await check('import sources');
      await close();

      unawaited(showUpdateWindow(page));
      await check('update');
      ref.read(updateInstallProvider.notifier).start().ignore();
      for (final status in [
        _status(UpdateDownloadPhase.downloading),
        _status(UpdateDownloadPhase.verifying),
        for (final failure in UpdateFailure.values) _status(UpdateDownloadPhase.failed, failure: failure),
      ]) {
        platform.next = status;
        ref.read(updateInstallProvider.notifier).start().ignore();
        await tester.pump(kUpdatePollInterval);
        await tester.pump(kUpdatePollInterval);
        await check('update, ${status.phase.name} ${status.failure?.name ?? ''}');
      }
      await close();
      await tester.pumpWidget(const SizedBox());
      await tester.pump(const Duration(seconds: 5));
      debugDefaultTargetPlatformOverride = null;
      expect(problems.join('\n'), isEmpty);
    });
  }
}
