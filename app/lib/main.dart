import 'dart:async';
import 'dart:io' show Platform;
import 'dart:ui' show PlatformDispatcher;

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';
import 'package:media_kit/media_kit.dart';
import 'package:path_provider/path_provider.dart';

import 'app/app.dart';
import 'app/perf_probe.dart';
import 'app/render_watchdog.dart';
import 'app/smooth_wheel.dart';
import 'features/browse/application/release.dart';
import 'features/diagnostics/application/error_report.dart';
import 'features/downloads/application/drop_providers.dart';
import 'l10n/l10n.dart';
import 'src/rust/api/app.dart' as rust_app;
import 'src/rust/frb_generated.dart';
import 'ui/desktop/window_chrome.dart';
import 'ui/mobile/mobile_platform.dart' show applyMobileSystemChrome, detectDevice, isMobileHost;
import 'ui/theme/phoenix_focus.dart';
import 'ui/theme/phoenix_theme.dart';

void main(List<String> args) {
  // Keep framework initialization and runApp in the same zone. Plugins can
  // print exceptions or media URLs even before the first frame.
  runZonedGuarded(
    () => _start(args),
    (error, _) => logError('dart', error),
    zoneSpecification: const ZoneSpecification(print: _discardPrint),
  );
}

void _discardPrint(Zone self, ZoneDelegate parent, Zone zone, String line) {}

Future<void> _start(List<String> args) async {
  debugPrint = (String? message, {int? wrapWidth}) {};
  WidgetsFlutterBinding.ensureInitialized();
  // The default handlers dump exception text, which can contain credentials.
  FlutterError.onError = (details) => logError('flutter', details.exception);
  PlatformDispatcher.instance.onError = (error, _) {
    logError('dart', error);
    return true;
  };
  // Give Flutter's decoded image cache room for rich desktop poster rails without thrashing.
  if (isDesktopHost) {
    PaintingBinding.instance.imageCache.maximumSizeBytes = 150 << 20;
  }
  PerfProbe.maybeStart();
  // Windows: offer a restart if a driver fault kills the GPU context.
  RenderWatchdog.maybeStart(args);
  // Windows/Linux: glide mouse-wheel notches instead of jumping.
  SmoothWheel.install();
  MediaKit.ensureInitialized();
  await detectDevice();
  // TV: always show where the remote's focus is. On Android Flutter otherwise
  // treats the device as touch-driven and Material controls (switches,
  // buttons) hide their focus look.
  if (isTvUi) FocusManager.instance.highlightStrategy = FocusHighlightStrategy.alwaysTraditional;
  // Phones: draw edge-to-edge under transparent bars with light icons.
  await applyMobileSystemChrome();
  launchPlayRequest = parseLaunchPlayRequest(args);
  launchMovieImdbId = parseLaunchMovieId(args);
  launchShowImdbId = parseLaunchMovieId(args, flag: '--open-show');
  launchTorrentPath = parseLaunchTorrentPath(args);

  // Never show Flutter's default grey/white box in release builds on widget errors.
  ErrorWidget.builder = (details) => Material(
        color: PhoenixColors.bg,
        child: Center(
          child: Padding(
            padding: const EdgeInsets.all(24),
            child: Text(
              'UI Error: ${friendlyError(details.exception)}',
              style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: 13),
              textAlign: TextAlign.center,
            ),
          ),
        ),
      );

  // Paint Frame 1 immediately on #070709 before starting the Rust engine or
  // restyling the native Win32 frame, preventing startup white screens.
  runApp(const _PhoenixBootstrap());
}

void _tellUtcOffset(Duration offset) => rust_app.setUtcOffset(minutes: offset.inMinutes);

class _PhoenixBootstrap extends StatefulWidget {
  const _PhoenixBootstrap();

  @override
  State<_PhoenixBootstrap> createState() => _PhoenixBootstrapState();
}

class _PhoenixBootstrapState extends State<_PhoenixBootstrap> {
  bool _ready = false;
  String? _error;

  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      unawaited(configureDesktopWindow());
    });
    unawaited(_boot());
  }

  Future<void> _boot() async {
    if (mounted) {
      setState(() {
        _ready = false;
        _error = null;
      });
    }
    try {
      await RustLib.init();
      // `PHOENIX_DATA_DIR` (testing, desktop): a second instance with its own
      // settings, library and torrents, next to the user's own app.
      final testDir = isMobileHost ? null : Platform.environment['PHOENIX_DATA_DIR'];
      final cache = testDir != null && testDir.isNotEmpty
          ? testDir
          : (await getApplicationCacheDirectory()).path;
      // Phones may purge the cache dir (Android "Clear cache", iOS low
      // storage): keep settings, library and resume points in app support.
      final data = isMobileHost ? (await getApplicationSupportDirectory()).path : null;
      _tellUtcOffset(DateTime.now().timeZoneOffset);
      await rust_app.initApp(cacheDir: cache, dataDir: data);
      restoreDesktopWindowBounds();
      if (mounted) {
        setState(() => _ready = true);
      }
    } catch (e) {
      // Logged if the error log was opened before the failure.
      final shown = reportError('startup', e, notify: false);
      if (mounted) {
        setState(() => _error = shown);
      }
    }
  }

  @override
  Widget build(BuildContext context) {
    if (_ready) {
      return ProviderScope(
        overrides: [tellUtcOffsetProvider.overrideWithValue(_tellUtcOffset)],
        child: const PhoenixApp(),
      );
    }
    return MaterialApp(
      title: 'Phoenix Player',
      debugShowCheckedModeBanner: false,
      theme: phoenixTheme(),
      // The saved interface language is not loaded yet: follow the OS here.
      supportedLocales: AppLocalizations.supportedLocales,
      localizationsDelegates: phoenixLocalizationsDelegates,
      home: Builder(builder: (context) => Scaffold(
        backgroundColor: PhoenixColors.bg,
        body: Column(
          children: [
            const SizedBox(
              height: PhoenixMetrics.shellBarExtent,
              child: DesktopWindowDragArea(
                child: Padding(
                  padding: EdgeInsets.fromLTRB(
                    PhoenixMetrics.pageGutter,
                    PhoenixMetrics.shellBarTop,
                    PhoenixMetrics.pageGutter,
                    0,
                  ),
                  child: Row(
                    children: [
                      MacTrafficLightIsland(),
                      Spacer(),
                      DesktopWindowIsland(),
                    ],
                  ),
                ),
              ),
            ),
            Expanded(
              child: Center(
                child: ConstrainedBox(
                  constraints: const BoxConstraints(maxWidth: 460),
                  child: Padding(
                    padding: const EdgeInsets.all(24),
                    child: Column(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        const PhoenixMark(size: 64),
                        const SizedBox(height: 16),
                        const Row(
                          mainAxisSize: MainAxisSize.min,
                          children: [
                            Text(
                              'Phoenix',
                              style: TextStyle(
                                color: PhoenixColors.textPrimary,
                                fontSize: 18,
                                fontWeight: FontWeight.w600,
                                letterSpacing: -0.3,
                              ),
                            ),
                            SizedBox(width: 6),
                            Text(
                              'Player',
                              style: TextStyle(
                                color: PhoenixColors.accent,
                                fontSize: 18,
                                fontWeight: FontWeight.w600,
                                letterSpacing: -0.3,
                              ),
                            ),
                          ],
                        ),
                        const SizedBox(height: 18),
                        if (_error == null) ...[
                          const SizedBox(
                            width: 20,
                            height: 20,
                            child: CircularProgressIndicator(
                              strokeWidth: 2,
                              color: PhoenixColors.accent,
                            ),
                          ),
                          const SizedBox(height: 14),
                          Text(
                            context.l10n.startupStarting,
                            style: TextStyle(color: PhoenixColors.textSecondary, fontSize: 13.5),
                          ),
                        ] else ...[
                          Text(
                            context.l10n.startupFailed,
                            style: TextStyle(
                              color: PhoenixColors.textPrimary,
                              fontSize: 17,
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                          const SizedBox(height: 8),
                          SelectableText(
                            _error!,
                            textAlign: TextAlign.center,
                            style: const TextStyle(
                              color: PhoenixColors.textSecondary,
                              fontSize: 12.5,
                              height: 1.5,
                            ),
                          ),
                          const SizedBox(height: 18),
                          PhoenixGoldButton(
                            label: context.l10n.retry,
                            icon: Icons.refresh_rounded,
                            onPressed: _boot,
                          ),
                        ],
                      ],
                    ),
                  ),
                ),
              ),
            ),
          ],
        ),
      )),
    );
  }
}
