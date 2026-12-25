import 'dart:async';

import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_riverpod/misc.dart' show Override;
import 'package:flutter_test/flutter_test.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/app/app.dart';
import 'package:phoenix/features/browse/application/browse_providers.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/diagnostics/application/error_report.dart';
import 'package:phoenix/features/update/application/update_installer.dart';
import 'package:phoenix/features/update/application/update_providers.dart';
import 'package:phoenix/features/update/presentation/update_notice_host.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/src/rust/api/update.dart'
    show UpdateCheckItem, UpdateDownloadPhase, UpdateDownloadStatus, UpdateFailure, UpdateInstallMethod;
import 'package:phoenix/ui/theme/phoenix_focus.dart';
import 'package:phoenix/ui/tv/tv_update_button.dart';
import 'package:phoenix_sparkle/phoenix_sparkle.dart' show SparklePhase, SparkleStatus;

MovieItem _movie(int i, String title) => MovieItem(
  imdbId: 'tt900000$i',
  title: title,
  year: 2010 + i,
  synopsis: 'Synopsis of $title.',
  runtimeMinutes: 10 + i,
  genres: const ['Animation'],
  rating: 7,
  directors: const [],
  cast: const [],
  sources: const [],
);

final _sintel = _movie(1, 'Sintel');
final _tears = _movie(2, 'Tears of Steel');
final _bunny = _movie(3, 'Big Buck Bunny');

class _NoProgress extends ContinueWatchingNotifier {
  @override
  List<WatchProgressItem> build() => const [];
}

class _EmptyBrowse extends BrowseNotifier {
  _EmptyBrowse(super.query);

  @override
  Future<BrowsePage> build() async => const BrowsePage(items: [], nextPage: null);
}

class _MemorySettings extends SettingsNotifier {
  @override
  AppSettings build() => const AppSettings();
}

UpdateDownloadStatus _status(UpdateDownloadPhase phase, {int done = 0, String? path, UpdateFailure? failure}) =>
    UpdateDownloadStatus(
      phase: phase,
      version: '2.0.0',
      downloaded: BigInt.from(done),
      total: BigInt.from(100),
      path: path,
      failure: failure,
    );

final _downloading = _status(UpdateDownloadPhase.downloading, done: 45);
final _done = _status(UpdateDownloadPhase.ready, done: 100, path: 'update.apk');

class _FakePlatform implements UpdatePlatform {
  UpdateDownloadStatus next = _status(UpdateDownloadPhase.idle);
  int started = 0;
  final installed = <String>[];
  final prompt = StreamController<int>.broadcast();

  @override
  Future<void> startDownload(String currentVersion) async => started++;

  @override
  Future<UpdateDownloadStatus> status() async => next;

  @override
  Future<void> install(UpdateInstallMethod method, String path) async => installed.add(path);

  @override
  Future<void> startSparkle() async {}

  @override
  Future<SparkleStatus> sparkleStatus() async => const SparkleStatus(SparklePhase.idle);

  @override
  Future<void> installSparkle() async {}

  @override
  Future<void> openReleasePage(String url) async {}

  @override
  Stream<int> get installStatuses => prompt.stream;

  @override
  Future<void> cleanUp() async {}
}

/// The TV app with [platform], five seconds after launch: the update check has run.
Future<GoRouter> _pumpTv(
  WidgetTester tester,
  _FakePlatform platform, {
  bool newer = true,
  bool sourceDown = false,
}) async {
  tester.view.physicalSize = const Size(1920, 1080);
  tester.view.devicePixelRatio = 2;
  addTearDown(tester.view.reset);
  final messenger = GlobalKey<ScaffoldMessengerState>();
  final router = createPhoenixRouter(UiMode.tv);
  final overrides = <Override>[
    homeFeedProvider.overrideWith((ref) async {
      if (sourceDown) throw Exception('down');
      return HomeFeed(spotlight: [_sintel, _tears], topTenMovies: [_bunny, _sintel], trendingShows: const []);
    }),
    newReleasesProvider.overrideWith((ref) async => const []),
    topRatedMoviesProvider.overrideWith((ref) async => const []),
    hasTasteHistoryProvider.overrideWithValue(false),
    continueWatchingProvider.overrideWith(_NoProgress.new),
    browseProvider.overrideWith2(_EmptyBrowse.new),
    genresProvider.overrideWith((ref, kind) async => const []),
    settingsProvider.overrideWith(_MemorySettings.new),
    appVersionProvider.overrideWith((ref) async => '1.7.0'),
    updatePlatformProvider.overrideWithValue(platform),
    updateCheckerProvider.overrideWithValue(
      (_) async => UpdateCheckItem(
        updateAvailable: newer,
        latestVersion: newer ? '2.0.0' : '1.7.0',
        releaseUrl: 'https://example.test/release',
        installMethod: UpdateInstallMethod.androidPackage,
      ),
    ),
  ];
  await tester.pumpWidget(
    ProviderScope(
      retry: (_, _) => null,
      overrides: overrides,
      child: MaterialApp.router(
        routerConfig: router,
        scaffoldMessengerKey: messenger,
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        theme: phoenixTheme(),
        actions: tvAppActions,
        builder: (_, child) => UpdateNoticeHost(messengerKey: messenger, router: router, child: child!),
      ),
    ),
  );
  await tester.pumpAndSettle();
  await tester.pump(kStartupUpdateCheckDelay);
  await tester.pumpAndSettle();
  return router;
}

Future<void> _finish(WidgetTester tester) async {
  await tester.pump(const Duration(seconds: 2));
  await tester.pumpWidget(const SizedBox());
  await tester.pump(const Duration(seconds: 1));
}

Future<void> _press(WidgetTester tester, LogicalKeyboardKey key) async {
  await tester.sendKeyEvent(key);
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 250));
}

/// Lets the download state be read again and the page settle.
Future<void> _poll(WidgetTester tester) async {
  await tester.pump(kUpdatePollInterval);
  await tester.pump();
  await tester.pump(const Duration(milliseconds: 200));
}

BuildContext? get _focus => FocusManager.instance.primaryFocus?.context;

bool get _onButton => _focus?.findAncestorWidgetOfExactType<TvUpdateButton>() != null;

/// The title of the focused card.
String? get _card {
  final context = _focus;
  if (context == null || _onButton) return null;
  String? label;
  context.visitAncestorElements((e) {
    final widget = e.widget;
    if (widget is Semantics && widget.properties.label != null) label = widget.properties.label;
    return label == null;
  });
  return label;
}

Finder _button(String label) => find.descendant(of: find.byType(TvUpdateButton), matching: find.text(label));

void main() {
  setUp(() => debugTvUiOverride = true);
  tearDown(() {
    debugTvUiOverride = null;
    errorNotices.value = null;
  });

  testWidgets('a newer version is a button on Home, not a bar, and leaves the focus alone', (tester) async {
    await _pumpTv(tester, _FakePlatform());
    expect(_button('Update to 2.0.0'), findsOneWidget);
    expect(find.byType(SnackBar), findsNothing);
    expect(_card, 'Sintel');
    await _finish(tester);
  });

  testWidgets('Up from the first row reaches it, Down and Back return to the same card', (tester) async {
    await _pumpTv(tester, _FakePlatform());
    await _press(tester, LogicalKeyboardKey.arrowRight);
    expect(_card, 'Tears of Steel');

    await _press(tester, LogicalKeyboardKey.arrowUp);
    expect(_onButton, isTrue);
    await _press(tester, LogicalKeyboardKey.arrowRight);
    await _press(tester, LogicalKeyboardKey.arrowUp);
    expect(_onButton, isTrue, reason: 'nothing beside or above it');
    await _press(tester, LogicalKeyboardKey.arrowDown);
    expect(_card, 'Tears of Steel');

    final left = <String>[];
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
      if (call.method == 'SystemNavigator.pop') left.add(call.method);
      return null;
    });
    addTearDown(
      () => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, null),
    );
    await _press(tester, LogicalKeyboardKey.arrowUp);
    expect(_onButton, isTrue);
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(_card, 'Tears of Steel');
    expect(left, isEmpty, reason: 'Back from the button stays in the app');
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(left, hasLength(1), reason: 'Back from a card still leaves it');
    await _finish(tester);
  });

  testWidgets('Left on the button opens the rail, Right comes back to it', (tester) async {
    await _pumpTv(tester, _FakePlatform());
    await _press(tester, LogicalKeyboardKey.arrowUp);
    await _press(tester, LogicalKeyboardKey.arrowLeft);
    expect(_card, 'Home');
    await _press(tester, LogicalKeyboardKey.arrowRight);
    expect(_onButton, isTrue);
    await _finish(tester);
  });

  testWidgets('holding Up stops at the first row', (tester) async {
    await _pumpTv(tester, _FakePlatform());
    await _press(tester, LogicalKeyboardKey.arrowDown);
    expect(_card, 'Big Buck Bunny');
    await tester.sendKeyDownEvent(LogicalKeyboardKey.arrowUp);
    await tester.pump(const Duration(milliseconds: 250));
    for (var i = 0; i < 4; i++) {
      await tester.sendKeyRepeatEvent(LogicalKeyboardKey.arrowUp);
      await tester.pump(const Duration(milliseconds: 100));
    }
    await tester.sendKeyUpEvent(LogicalKeyboardKey.arrowUp);
    await tester.pump(const Duration(milliseconds: 250));
    expect(_card, 'Sintel');
    await _press(tester, LogicalKeyboardKey.arrowUp);
    expect(_onButton, isTrue, reason: 'a new press goes on');
    await _finish(tester);
  });

  testWidgets('OK downloads with progress, then opens the install prompt by itself', (tester) async {
    final platform = _FakePlatform();
    await _pumpTv(tester, platform);
    await _press(tester, LogicalKeyboardKey.arrowUp);
    platform.next = _downloading;
    await _press(tester, LogicalKeyboardKey.enter);
    expect(platform.started, 1);
    await _poll(tester);
    expect(_button('Downloading 45%'), findsOneWidget);
    expect(_onButton, isTrue, reason: 'stays selected while it works');
    await _press(tester, LogicalKeyboardKey.enter);
    expect(platform.started, 1, reason: 'OK does nothing while it loads');

    platform.next = _done;
    await _poll(tester);
    expect(platform.installed, ['update.apk']);
    expect(_button('Installing update…'), findsOneWidget);
    expect(find.byType(SnackBar), findsNothing);

    // "No" in Android's prompt: the button waits and does not ask again by itself.
    platform.prompt.add(3);
    await tester.pumpAndSettle();
    await _poll(tester);
    expect(_button('Install'), findsOneWidget);
    expect(platform.installed, hasLength(1));
    await _press(tester, LogicalKeyboardKey.enter);
    expect(platform.installed, hasLength(2));
    await _finish(tester);
  });

  testWidgets('a download that ends while you browse waits as Install', (tester) async {
    final platform = _FakePlatform();
    await _pumpTv(tester, platform);
    await _press(tester, LogicalKeyboardKey.arrowUp);
    platform.next = _downloading;
    await _press(tester, LogicalKeyboardKey.enter);
    await _press(tester, LogicalKeyboardKey.arrowDown);
    expect(_card, 'Sintel');
    platform.next = _done;
    await _poll(tester);
    expect(platform.installed, isEmpty);
    expect(find.byType(SnackBar), findsNothing);
    expect(_button('Install'), findsOneWidget);
    expect(_card, 'Sintel');
    await _press(tester, LogicalKeyboardKey.arrowUp);
    expect(platform.installed, isEmpty, reason: 'moving there is not a yes');
    await _press(tester, LogicalKeyboardKey.enter);
    expect(platform.installed, ['update.apk']);
    await _finish(tester);
  });

  testWidgets('a download that ends on another tab does not prompt on the way back to Home', (tester) async {
    final platform = _FakePlatform();
    final router = await _pumpTv(tester, platform);
    await _press(tester, LogicalKeyboardKey.arrowUp);
    platform.next = _downloading;
    await _press(tester, LogicalKeyboardKey.enter);
    router.go('/movies');
    await tester.pumpAndSettle();
    platform.next = _done;
    await _poll(tester);
    expect(find.byType(SnackBar), findsNothing);
    router.go('/home');
    await tester.pumpAndSettle();
    expect(_button('Install'), findsOneWidget);
    expect(platform.installed, isEmpty);
    await _finish(tester);
  });

  testWidgets('with the app in the background the prompt waits', (tester) async {
    final platform = _FakePlatform();
    await _pumpTv(tester, platform);
    await _press(tester, LogicalKeyboardKey.arrowUp);
    platform.next = _downloading;
    await _press(tester, LogicalKeyboardKey.enter);
    await _poll(tester);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    platform.next = _done;
    await _poll(tester);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);
    await tester.pumpAndSettle();
    expect(platform.installed, isEmpty);
    expect(_button('Install'), findsOneWidget);
    await _finish(tester);
  });

  testWidgets('a failed download says why and offers Retry', (tester) async {
    final platform = _FakePlatform();
    await _pumpTv(tester, platform);
    await _press(tester, LogicalKeyboardKey.arrowUp);
    platform.next = _status(UpdateDownloadPhase.failed, failure: UpdateFailure.network);
    await _press(tester, LogicalKeyboardKey.enter);
    await _poll(tester);
    expect(_button('Retry'), findsOneWidget);
    expect(errorNotices.value?.message, contains('download the update'));
    platform.next = _downloading;
    await _press(tester, LogicalKeyboardKey.enter);
    await _poll(tester);
    expect(platform.started, 2);
    expect(_button('Downloading 45%'), findsOneWidget);
    await _finish(tester);
  });

  testWidgets('no button without a newer version, and Up stays on the first row', (tester) async {
    await _pumpTv(tester, _FakePlatform(), newer: false);
    expect(find.textContaining('Update to'), findsNothing);
    await _press(tester, LogicalKeyboardKey.arrowUp);
    expect(_card, 'Sintel');
    await _finish(tester);
  });

  testWidgets('it is there and reachable when the metadata source is down', (tester) async {
    final platform = _FakePlatform();
    await _pumpTv(tester, platform, sourceDown: true);
    expect(_button('Update to 2.0.0'), findsOneWidget);
    for (var i = 0; i < 4 && !_onButton; i++) {
      await _press(tester, LogicalKeyboardKey.arrowUp);
    }
    expect(_onButton, isTrue);
    await _press(tester, LogicalKeyboardKey.arrowDown);
    expect(_onButton, isFalse);
    await _finish(tester);
  });
}
