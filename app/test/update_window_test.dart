import 'dart:async';
import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/diagnostics/application/error_report.dart';
import 'package:phoenix/features/update/application/update_installer.dart';
import 'package:phoenix/features/update/application/update_providers.dart';
import 'package:phoenix/features/update/presentation/update_notice_host.dart';
import 'package:phoenix/features/update/presentation/update_status_row.dart';
import 'package:phoenix/features/update/presentation/update_window.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/update.dart'
    show UpdateCheckItem, UpdateDownloadPhase, UpdateDownloadStatus, UpdateFailure, UpdateInstallMethod;
import 'package:phoenix/ui/mobile/mobile_widgets.dart' show MobileListSheet;
import 'package:phoenix/ui/theme/phoenix_glass.dart' show PhoenixGlassDialog;
import 'package:phoenix/ui/theme/phoenix_theme.dart';
import 'package:phoenix_sparkle/phoenix_sparkle.dart' as sparkle;
import 'package:phoenix_sparkle/phoenix_sparkle.dart' show SparklePhase, SparkleStatus;

const _notes = '### Added\n\n- A brand new thing.\n\n### Fixed\n\n- An old bug.';
const _page = 'https://github.com/example/app/releases/tag/v0.2.0';

UpdateCheckItem _newer(UpdateInstallMethod method, {String? notes = _notes}) => UpdateCheckItem(
  updateAvailable: true,
  latestVersion: '0.2.0',
  releaseUrl: _page,
  installMethod: method,
  releaseNotes: notes,
);

UpdateCheckItem _upToDate({String latest = '0.1.0'}) => UpdateCheckItem(
  updateAvailable: false,
  latestVersion: latest,
  installMethod: UpdateInstallMethod.releasePage,
  releaseNotes: _notes,
);

UpdateDownloadStatus _status(
  UpdateDownloadPhase phase, {
  int done = 0,
  int total = 100,
  String? path,
  UpdateFailure? failure,
}) => UpdateDownloadStatus(
  phase: phase,
  version: '0.2.0',
  downloaded: BigInt.from(done),
  total: BigInt.from(total),
  path: path,
  failure: failure,
);

final _downloading = _status(UpdateDownloadPhase.downloading, done: 50);
final _ready = _status(UpdateDownloadPhase.ready, done: 100, path: 'update.file');

/// Records what the updater asks the platform to do.
class _FakePlatform implements UpdatePlatform {
  UpdateDownloadStatus next = _status(UpdateDownloadPhase.verifying);
  SparkleStatus nextSparkle = const SparkleStatus(SparklePhase.checking);
  final started = <String>[];
  final installed = <(UpdateInstallMethod, String)>[];
  final opened = <String>[];
  final prompt = StreamController<int>.broadcast();
  var sparkleStarted = 0;
  var sparkleInstalled = 0;

  @override
  Future<void> startDownload(String currentVersion) async => started.add(currentVersion);

  @override
  Future<UpdateDownloadStatus> status() async => next;

  @override
  Future<void> install(UpdateInstallMethod method, String path) async => installed.add((method, path));

  @override
  Future<void> startSparkle() async => sparkleStarted++;

  @override
  Future<SparkleStatus> sparkleStatus() async => nextSparkle;

  @override
  Future<void> installSparkle() async => sparkleInstalled++;

  @override
  Future<void> openReleasePage(String url) async => opened.add(url);

  @override
  Stream<int> get installStatuses => prompt.stream;

  @override
  Future<void> cleanUp() async {}
}

class _FixedSettings extends SettingsNotifier {
  _FixedSettings(this.initial);

  final AppSettings initial;

  @override
  AppSettings build() => initial;
}

const _desktop = Size(1280, 800);
const _phone = Size(390, 844);

class _App {
  _App(this.tester, this.platform, this.router);

  final WidgetTester tester;
  final _FakePlatform platform;
  final GoRouter router;
  final calls = <String>[];
  final row = ValueNotifier(true);
  var playingElsewhere = false;
  var tabs = 0;

  /// Lets the download state be read again and the page settle.
  Future<void> poll() async {
    await tester.pump(kUpdatePollInterval);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
  }

  Future<void> download(UpdateDownloadStatus status) {
    platform.next = status;
    return poll();
  }

  Future<void> sparkle(SparkleStatus status) {
    platform.nextSparkle = status;
    return poll();
  }

  Future<void> tap(Finder what) async {
    await tester.tap(what);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pump(const Duration(milliseconds: 400));
  }

  Future<void> closeWindow() => tap(find.byTooltip('Close (Esc)'));
}

/// The app with [check]'s answer, on Home unless [settings]. The startup check has run.
Future<_App> _pump(
  WidgetTester tester, {
  required FutureOr<UpdateCheckItem> Function() check,
  Size size = _desktop,
  bool enabled = true,
  String at = '/',
  bool overTabs = false,
}) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final messenger = GlobalKey<ScaffoldMessengerState>();
  late final _App app;
  final router = GoRouter(
    initialLocation: at,
    routes: [
      GoRoute(
        path: '/',
        builder: (_, _) => Scaffold(
          body: Column(
            mainAxisAlignment: MainAxisAlignment.spaceBetween,
            children: [
              const Text('home'),
              TextButton(onPressed: () => app.tabs++, child: const Text('Movies')),
            ],
          ),
        ),
      ),
      GoRoute(
        path: '/settings',
        builder: (_, _) => Scaffold(
          body: ValueListenableBuilder(
            valueListenable: app.row,
            builder: (_, shown, _) => shown ? const UpdateStatusRow() : const SizedBox(),
          ),
        ),
      ),
      GoRoute(path: '/player', builder: (_, _) => const Scaffold(body: Text('video'))),
    ],
  );
  addTearDown(router.dispose);
  app = _App(tester, _FakePlatform(), router);
  await tester.pumpWidget(
    ProviderScope(
      retry: (_, _) => null,
      overrides: [
        settingsProvider.overrideWith(() => _FixedSettings(AppSettings(checkForUpdates: enabled))),
        updatePlatformProvider.overrideWithValue(app.platform),
        playingElsewhereProvider.overrideWithValue(() => app.playingElsewhere),
        appVersionProvider.overrideWith((ref) async => '0.1.0'),
        updateCheckerProvider.overrideWithValue((version) async {
          app.calls.add(version);
          return check();
        }),
      ],
      child: MaterialApp.router(
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        theme: phoenixTheme(),
        routerConfig: router,
        scaffoldMessengerKey: messenger,
        builder: (_, child) => UpdateNoticeHost(
          messengerKey: messenger,
          router: router,
          overTabs: overTabs,
          child: child!,
        ),
      ),
    ),
  );
  await tester.pump();
  expect(app.calls, isEmpty, reason: 'waits before checking');
  await tester.pump(kStartupUpdateCheckDelay);
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 500));
  return app;
}

final _window = find.byType(UpdateWindow);
Finder _inWindow(String text) => find.descendant(of: _window, matching: find.text(text));
Finder _inNotice(String text) => find.descendant(of: find.byType(SnackBar), matching: find.text(text));

void main() {
  tearDown(() => errorNotices.value = null);

  group('notice', () {
    testWidgets('says there is a new version, and stays until it is answered or closed', (tester) async {
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.windowsInstaller));
      expect(app.calls, ['0.1.0']);
      expect(_inNotice('Phoenix Player 0.2.0 is available.'), findsOneWidget);
      expect(_inNotice("What's new"), findsOneWidget);
      expect(_inNotice('Update now'), findsOneWidget);
      expect(_inNotice('Download'), findsNothing);
      await tester.pump(const Duration(minutes: 1));
      await tester.pump(const Duration(seconds: 1));
      expect(find.byType(SnackBar), findsOneWidget);

      await app.tap(find.descendant(of: find.byType(SnackBar), matching: find.byType(IconButton)));
      expect(find.byType(SnackBar), findsNothing);
      expect(app.platform.started, isEmpty);
    });

    testWidgets('is not shown when up to date or switched off', (tester) async {
      var app = await _pump(tester, check: _upToDate);
      expect(app.calls, ['0.1.0']);
      expect(find.byType(SnackBar), findsNothing);

      await tester.pumpWidget(const SizedBox.shrink());
      app = await _pump(tester, check: () => _newer(UpdateInstallMethod.sparkle), enabled: false);
      expect(app.calls, isEmpty, reason: 'the setting turns the request off');
      expect(find.byType(SnackBar), findsNothing);
    });

    testWidgets('fits a small phone with long words', (tester) async {
      final english = currentL10n;
      currentL10n = lookupAppLocalizations(const Locale('fr'));
      addTearDown(() => currentL10n = english);
      await _pump(tester, check: () => _newer(UpdateInstallMethod.androidPackage), size: const Size(320, 640));
      expect(_inNotice('Nouveautés').hitTestable(), findsOneWidget);
      expect(_inNotice('Mettre à jour').hitTestable(), findsOneWidget);
    });

    testWidgets('floats above the tabs of a phone, which still work', (tester) async {
      tester.view.viewPadding = const FakeViewPadding(bottom: 24);
      final app = await _pump(
        tester,
        check: () => _newer(UpdateInstallMethod.androidPackage),
        size: _phone,
        overTabs: true,
      );
      expect(tester.getRect(find.byType(OverflowBar)).bottom, lessThan(_phone.height - 24 - 92));
      await app.tap(find.text('Movies'));
      expect(app.tabs, 1);
      expect(find.byType(SnackBar), findsOneWidget);
    });

    testWidgets("goes away on the player and is back afterwards", (tester) async {
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.windowsInstaller));
      unawaited(app.router.push('/player'));
      await tester.pumpAndSettle();
      expect(find.text('video'), findsOneWidget);
      expect(find.byType(SnackBar), findsNothing);
      app.router.pop();
      await tester.pumpAndSettle();
      expect(_inNotice('Update now'), findsOneWidget);
    });

    testWidgets('found during a video, it waits for the end', (tester) async {
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.windowsInstaller), at: '/player');
      expect(find.byType(SnackBar), findsNothing);
      app.router.go('/');
      await tester.pumpAndSettle();
      expect(_inNotice('Update now'), findsOneWidget);
    });
  });

  group('window', () {
    testWidgets("What's new shows the notes and starts nothing", (tester) async {
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.windowsInstaller));
      await app.tap(_inNotice("What's new"));
      expect(find.byType(SnackBar), findsNothing);
      expect(find.text('Phoenix Player 0.2.0'), findsOneWidget);
      expect(_inWindow('You have version 0.1.0.'), findsOneWidget);
      expect(find.textContaining('A brand new thing.', findRichText: true), findsOneWidget);
      expect(find.textContaining('An old bug.', findRichText: true), findsOneWidget);
      expect(_inWindow("Phoenix restarts by itself when it's done."), findsOneWidget);
      expect(app.platform.started, isEmpty);

      await app.tap(_inWindow('Update now'));
      expect(app.platform.started, ['0.1.0']);
      await app.closeWindow();
      expect(_window, findsNothing);
      await app.download(_status(UpdateDownloadPhase.failed, failure: UpdateFailure.network));
    });

    testWidgets('Windows: one press downloads, shows progress and restarts', (tester) async {
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.windowsInstaller));
      await app.tap(_inNotice('Update now'));
      expect(app.platform.started, ['0.1.0']);
      expect(_inWindow('Checking the update…'), findsOneWidget);
      expect(_inWindow('Update now'), findsNothing);

      await app.download(_downloading);
      expect(_inWindow('Downloading version 0.2.0… 50%'), findsOneWidget);
      expect(tester.widget<LinearProgressIndicator>(find.byType(LinearProgressIndicator)).value, 0.5);
      expect(app.platform.installed, isEmpty);

      await app.download(_ready);
      expect(app.platform.installed, [(UpdateInstallMethod.windowsInstaller, 'update.file')]);
      await app.poll();
      expect(app.platform.installed, hasLength(1));
      expect(find.byType(SnackBar), findsNothing);
    });

    testWidgets('macOS: one press too, with Sparkle behind the window', (tester) async {
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.sparkle));
      await app.tap(_inNotice('Update now'));
      expect(app.platform.sparkleStarted, 1);
      expect(app.platform.started, isEmpty);
      expect(_inWindow('Checking the update…'), findsOneWidget);

      await app.sparkle(const SparkleStatus(SparklePhase.downloading, received: 30, total: 60));
      expect(_inWindow('Downloading version 0.2.0… 50%'), findsOneWidget);
      expect(_inWindow("Phoenix restarts by itself when it's done."), findsOneWidget);
      await app.sparkle(const SparkleStatus(SparklePhase.preparing));
      expect(_inWindow('Checking the update…'), findsOneWidget);
      expect(app.platform.sparkleInstalled, 0);

      await app.sparkle(const SparkleStatus(SparklePhase.ready));
      expect(app.platform.sparkleInstalled, 1);
      expect(_inWindow('Installing update…'), findsOneWidget);
      await app.sparkle(const SparkleStatus(SparklePhase.installing));
      expect(_inWindow('Installing update…'), findsOneWidget);
      expect(app.platform.sparkleInstalled, 1);

      // The app is replaced here. If it isn't, that is said.
      await app.sparkle(const SparkleStatus(SparklePhase.failed, errorCode: 4005));
      expect(_inWindow("The update wasn't installed."), findsOneWidget);
      await app.tap(_inWindow('Retry'));
      expect(app.platform.sparkleStarted, 2);
      await app.sparkle(const SparkleStatus(SparklePhase.idle));
    });

    testWidgets("macOS: a refused password prompt is no error", (tester) async {
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.sparkle));
      await app.tap(_inNotice('Update now'));
      await app.sparkle(const SparkleStatus(SparklePhase.idle));
      expect(_inWindow('Update now'), findsOneWidget);
      expect(find.byType(LinearProgressIndicator), findsNothing);
      expect(errorNotices.value, isNull);
    });

    testWidgets('closed, the download goes on and the notice offers the restart', (tester) async {
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.windowsInstaller));
      await app.tap(_inNotice('Update now'));
      await app.download(_downloading);
      await app.closeWindow();
      expect(find.byType(SnackBar), findsNothing);

      await app.download(_ready);
      expect(app.platform.installed, isEmpty, reason: 'nobody is looking at the window');
      expect(_inNotice('Version 0.2.0 is ready to install.'), findsOneWidget);
      await app.tap(_inNotice('Restart to update'));
      expect(app.platform.installed, [(UpdateInstallMethod.windowsInstaller, 'update.file')]);
    });

    testWidgets('macOS: closed, the notice offers the restart too', (tester) async {
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.sparkle));
      await app.tap(_inNotice('Update now'));
      await app.closeWindow();
      await app.sparkle(const SparkleStatus(SparklePhase.ready));
      expect(app.platform.sparkleInstalled, 0);
      await app.tap(_inNotice('Restart to update'));
      expect(app.platform.sparkleInstalled, 1);
      await app.sparkle(const SparkleStatus(SparklePhase.idle));
    });

    testWidgets('opened again while it downloads, it restarts by itself again', (tester) async {
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.windowsInstaller), at: '/settings');
      await app.tap(_inNotice('Update now'));
      await app.closeWindow();
      await app.download(_downloading);
      await app.tap(find.text("What's new"));
      expect(_inWindow('Downloading version 0.2.0… 50%'), findsOneWidget);
      await app.download(_ready);
      expect(app.platform.installed, hasLength(1));
      expect(app.platform.started, hasLength(1));
    });

    testWidgets('it can open again after the row that opened it is gone', (tester) async {
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.windowsInstaller), at: '/settings');
      await app.tap(find.descendant(of: find.byType(UpdateStatusRow), matching: find.text("What's new")));
      app.row.value = false; // As when a resize lays the page out again.
      await tester.pump();
      await app.closeWindow();
      expect(_window, findsNothing);
      await app.tap(_inNotice("What's new"));
      expect(_window, findsOneWidget);
    });

    testWidgets('never restarts while a video plays on another device', (tester) async {
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.windowsInstaller));
      app.playingElsewhere = true;
      await app.tap(_inNotice('Update now'));
      await app.download(_downloading);
      expect(_inWindow("Phoenix restarts by itself when it's done."), findsNothing);
      await app.download(_ready);
      expect(app.platform.installed, isEmpty);
      expect(_inWindow('Version 0.2.0 is ready to install.'), findsOneWidget);
      await app.tap(_inWindow('Restart to update'));
      expect(app.platform.installed, hasLength(1));
    });

    testWidgets('never restarts during a video: ready is told after it', (tester) async {
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.windowsInstaller));
      await app.tap(_inNotice('Update now'));
      await app.closeWindow();
      unawaited(app.router.push('/player'));
      await tester.pump();
      await tester.pump(const Duration(seconds: 1));
      await app.download(_ready);
      expect(find.byType(SnackBar), findsNothing);
      expect(app.platform.installed, isEmpty);
      app.router.pop();
      await tester.pumpAndSettle();
      expect(_inNotice('Restart to update'), findsOneWidget);
    });

    testWidgets('a video opened over the window holds the restart back', (tester) async {
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.windowsInstaller));
      await app.tap(_inNotice('Update now'));
      unawaited(app.router.push('/player'));
      await tester.pump();
      await tester.pump(const Duration(seconds: 1));
      await app.download(_ready);
      expect(app.platform.installed, isEmpty);
    });

    testWidgets('a failure is explained in the window, with Retry', (tester) async {
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.windowsInstaller));
      await app.tap(_inNotice('Update now'));
      await app.download(_status(UpdateDownloadPhase.failed, failure: UpdateFailure.verification));
      const reason = "The update didn't pass the safety check, so it wasn't installed.";
      expect(_inWindow(reason), findsOneWidget);
      expect(errorNotices.value, isNull, reason: 'said once, where the user looks');
      expect(app.platform.installed, isEmpty);
      app.platform.next = _status(UpdateDownloadPhase.verifying);
      await app.tap(_inWindow('Retry'));
      expect(app.platform.started, hasLength(2));

      await app.closeWindow();
      await app.download(_status(UpdateDownloadPhase.failed, failure: UpdateFailure.verification));
      expect(errorNotices.value?.message, reason);
    });

    testWidgets('phone: a sheet with the notes, then the install prompt, asked once', (tester) async {
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.androidPackage), size: _phone);
      await app.tap(_inNotice('Update now'));
      expect(find.byType(MobileListSheet), findsOneWidget);
      expect(find.byType(PhoenixGlassDialog), findsNothing);
      expect(find.textContaining('A brand new thing.', findRichText: true), findsOneWidget);
      expect(_inWindow("Phoenix restarts by itself when it's done."), findsNothing);
      await app.download(_ready);
      expect(app.platform.installed, [(UpdateInstallMethod.androidPackage, 'update.file')]);

      app.platform.prompt.add(3);
      await app.poll();
      expect(app.platform.installed, hasLength(1), reason: 'the user said no');
      await app.tap(_inWindow('Install'));
      await app.tap(_inWindow('Installing update…'));
      expect(app.platform.installed, hasLength(2));
      app.platform.prompt.add(1);
      await app.poll();
      expect(_inWindow("The update wasn't installed."), findsOneWidget);
    });

    testWidgets('phone: no prompt while the app is in the background', (tester) async {
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.androidPackage), size: _phone);
      await app.tap(_inNotice('Update now'));
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
      addTearDown(() => tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed));
      await app.download(_ready);
      expect(app.platform.installed, isEmpty);
      tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
      await app.poll();
      expect(_inWindow('Install'), findsOneWidget);
    });

    testWidgets('phone: a swipe down closes the sheet, also with long notes', (tester) async {
      final long = [for (var i = 0; i < 80; i++) '- Entry $i of the notes.'].join('\n');
      final app = await _pump(
        tester,
        check: () => _newer(UpdateInstallMethod.androidPackage, notes: long),
        size: _phone,
      );
      await app.tap(_inNotice("What's new"));
      expect(_inWindow('Update now').hitTestable(), findsOneWidget);
      await tester.fling(find.textContaining('Entry 3 ', findRichText: true), const Offset(0, 500), 2000);
      await tester.pumpAndSettle();
      expect(_window, findsNothing);
    });

    testWidgets('where the app cannot install, Download opens the release page', (tester) async {
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.releasePage));
      expect(_inNotice('Update now'), findsNothing);
      await app.tap(_inNotice("What's new"));
      expect(_inWindow("Phoenix restarts by itself when it's done."), findsNothing);
      await app.tap(_inWindow('Download'));
      expect(app.platform.opened, [_page]);
    });

    testWidgets('Download in the notice opens the release page at once', (tester) async {
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.releasePage));
      await app.tap(_inNotice('Download'));
      expect(app.platform.opened, [_page]);
      expect(_window, findsNothing);
    });

    testWidgets('without notes there is still one press and the progress', (tester) async {
      for (final size in [_desktop, _phone]) {
        final app = await _pump(
          tester,
          check: () => _newer(UpdateInstallMethod.windowsInstaller, notes: null),
          size: size,
        );
        expect(_inNotice("What's new"), findsNothing);
        await app.tap(_inNotice('Update now'));
        await app.download(_downloading);
        expect(_inWindow('Downloading version 0.2.0… 50%').hitTestable(), findsOneWidget);
        await app.download(_ready);
        expect(app.platform.installed, hasLength(1));
        if (size == _phone) {
          await tester.fling(find.text('Phoenix Player 0.2.0'), const Offset(0, 300), 2000);
          await tester.pump(const Duration(seconds: 1));
          await tester.pump();
          expect(_window, findsNothing, reason: 'it can be swiped away');
        }
        await tester.pumpWidget(const SizedBox.shrink());
      }
    });

    testWidgets('long notes scroll above the button', (tester) async {
      final long = [for (var i = 0; i < 80; i++) '- Entry $i of the notes.'].join('\n');
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.windowsInstaller, notes: long));
      await app.tap(_inNotice("What's new"));
      expect(_inWindow('Update now').hitTestable(), findsOneWidget);
      final last = find.textContaining('Entry 79 ', findRichText: true);
      await tester.dragUntilVisible(last, _window, const Offset(0, -300));
      expect(last.hitTestable(), findsOneWidget);
      expect(_inWindow('Update now').hitTestable(), findsOneWidget);
    });
  });

  group('Settings row', () {
    Future<_App> pumpSettings(WidgetTester tester, FutureOr<UpdateCheckItem> Function() check, {Size? size}) =>
        _pump(tester, check: check, enabled: false, at: '/settings', size: size ?? _desktop);

    testWidgets('checks on demand and offers the download', (tester) async {
      final app = await pumpSettings(tester, () => _newer(UpdateInstallMethod.releasePage));
      expect(find.text('Version 0.1.0'), findsOneWidget);
      expect(find.text('Not checked yet'), findsOneWidget);
      expect(find.text("What's new"), findsNothing);
      expect(app.calls, isEmpty, reason: 'no request until asked');

      await app.tap(find.text('Check now'));
      expect(app.calls, ['0.1.0']);
      expect(find.text('Version 0.2.0 is available.'), findsOneWidget);
      expect(find.text('Check now'), findsNothing);
      await app.tap(find.text('Download'));
      expect(app.platform.opened, [_page]);
    });

    testWidgets('reports failures and can check again', (tester) async {
      final app = await pumpSettings(tester, () => throw Exception('HTTP 403'));
      await app.tap(find.text('Check now'));
      expect(find.text("Couldn't check for updates."), findsOneWidget);
      expect(find.text('Check now'), findsOneWidget);
    });

    testWidgets("up to date, What's new shows the notes of the running version", (tester) async {
      final app = await pumpSettings(tester, _upToDate);
      await app.tap(find.text('Check now'));
      expect(find.text('You have the latest version.'), findsOneWidget);
      await app.tap(find.text("What's new"));
      expect(find.text('Phoenix Player 0.1.0'), findsOneWidget);
      expect(find.textContaining('A brand new thing.', findRichText: true), findsOneWidget);
      expect(_inWindow('Update now'), findsNothing);
      expect(_inWindow('You have version 0.1.0.'), findsNothing);
    });

    testWidgets('notes of another version are not passed off as this one', (tester) async {
      // A build newer than the last release.
      final app = await pumpSettings(tester, () => _upToDate(latest: '0.0.9'));
      await app.tap(find.text('Check now'));
      expect(find.text("What's new"), findsNothing);
    });

    testWidgets('Update now opens the window, and the row goes on after it is closed', (tester) async {
      for (final size in [_desktop, _phone]) {
        final app = await pumpSettings(tester, () => _newer(UpdateInstallMethod.windowsInstaller), size: size);
        await app.tap(find.text('Check now'));
        await app.tap(find.text('Update now'));
        expect(app.platform.started, ['0.1.0']);
        expect(_window, findsOneWidget);
        await app.download(_downloading);
        app.router.pop();
        await tester.pump();
        await tester.pump(const Duration(seconds: 1));
        expect(_window, findsNothing);
        expect(find.text('Downloading version 0.2.0… 50%'), findsOneWidget);
        await app.download(_ready);
        await app.tap(find.descendant(of: find.byType(UpdateStatusRow), matching: find.text('Restart to update')));
        expect(app.platform.installed, hasLength(1));
        await tester.pumpWidget(const SizedBox.shrink());
      }
    });
  });

  group('Sparkle', () {
    testWidgets('its error codes become our reasons', (tester) async {
      final reasons = {
        2001: UpdateInstallError.network,
        1002: UpdateInstallError.network,
        3000: UpdateInstallError.verification,
        3001: UpdateInstallError.verification,
        3002: UpdateInstallError.verification,
        1000: UpdateInstallError.verification,
        2000: UpdateInstallError.storage,
        1001: UpdateInstallError.notAvailable,
        1003: UpdateInstallError.wrongFolder,
        1005: UpdateInstallError.wrongFolder,
        4005: UpdateInstallError.installFailed,
        0: UpdateInstallError.installFailed,
      };
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.sparkle));
      final container = ProviderScope.containerOf(tester.element(find.text('home')));
      for (final MapEntry(key: code, value: reason) in reasons.entries) {
        await container.read(updateInstallProvider.notifier).start();
        await app.sparkle(SparkleStatus(SparklePhase.failed, errorCode: code));
        expect(container.read(updateInstallProvider).error, reason, reason: '$code');
        expect(container.read(updateInstallProvider).busy, isFalse);
      }
    });

    testWidgets('run from the disk image, the window says what to do', (tester) async {
      final app = await _pump(tester, check: () => _newer(UpdateInstallMethod.sparkle));
      await app.tap(_inNotice('Update now'));
      await app.sparkle(const SparkleStatus(SparklePhase.failed, errorCode: 1003));
      expect(find.textContaining('Move it to the Applications folder'), findsOneWidget);
    });

    test('the plugin names the phases and fields as the app reads them', () {
      const sources = 'packages/phoenix_sparkle/macos/phoenix_sparkle/Sources/phoenix_sparkle';
      final driver = File('$sources/UpdateDriver.swift').readAsStringSync();
      final phases = RegExp(r'enum Phase: String \{\s*case ([\w, ]+)').firstMatch(driver)![1]!.split(', ');
      expect(phases, SparklePhase.values.map((p) => p.name));
      final plugin = File('$sources/PhoenixSparklePlugin.swift').readAsStringSync();
      expect(RegExp(r'case "(\w+)":').allMatches(plugin).map((m) => m[1]), ['start', 'status', 'install']);
      for (final field in ['phase', 'received', 'total', 'errorCode']) {
        expect(driver, contains('"$field": '));
      }
    });

    test('the channel is read as it is sent', () async {
      TestWidgetsFlutterBinding.ensureInitialized();
      const channel = MethodChannel('app.phoenix.player/sparkle');
      final messenger = TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;
      final calls = <String>[];
      Object? answer;
      messenger.setMockMethodCallHandler(channel, (call) async {
        calls.add(call.method);
        return call.method == 'status' ? answer : null;
      });
      addTearDown(() => messenger.setMockMethodCallHandler(channel, null));
      await sparkle.sparkleStart();
      await sparkle.sparkleInstall();
      answer = {'phase': 'downloading', 'received': 5, 'total': 10, 'errorCode': 0};
      var status = await sparkle.sparkleStatus();
      expect((status.phase, status.received, status.total), (SparklePhase.downloading, 5, 10));
      answer = {'phase': 'failed', 'received': 0, 'total': 0, 'errorCode': 1003};
      status = await sparkle.sparkleStatus();
      expect((status.phase, status.errorCode), (SparklePhase.failed, 1003));
      answer = null;
      expect((await sparkle.sparkleStatus()).phase, SparklePhase.idle);
      expect(calls, ['start', 'install', 'status', 'status', 'status']);
    });
  });
}
