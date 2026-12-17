import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/accounts/application/accounts_providers.dart';
import '../../features/browse/application/library_providers.dart';
import '../../l10n/l10n.dart';
import '../../src/rust/api/phone_setup.dart' as phone;
import '../theme/phoenix_theme.dart';
import 'tv_theme.dart';
import 'tv_widgets.dart';

/// Opens the setup page for [text] and returns its address and QR code.
typedef PhoneSetupStart = Future<phone.PhoneSetupInfoItem> Function(phone.PhoneSetupTextItem text);

/// Shows [TvPhoneSetupScreen] over the TV Settings. When it closes, the
/// account statuses are read again so the Accounts rows show what the phone set.
Future<void> showTvPhoneSetup(BuildContext context, WidgetRef ref) async {
  await showGeneralDialog<void>(
    context: context,
    barrierDismissible: true,
    barrierLabel: context.l10n.close,
    barrierColor: PhoenixColors.bg,
    pageBuilder: (_, _, _) => const TvPhoneSetupScreen(),
    transitionBuilder: (context, animation, _, child) => FadeTransition(opacity: animation, child: child),
  );
  ref
    ..invalidate(traktStatusProvider)
    ..invalidate(openSubtitlesStatusProvider);
}

/// Everything the phone page says, in the TV's language.
phone.PhoneSetupTextItem phoneSetupPageText(AppLocalizations l) => phone.PhoneSetupTextItem(
  lang: l.localeName,
  title: l.phoneSetupTitle,
  intro: l.phonePageIntro,
  sourcesHeading: l.settingsSourcesAddons,
  addAddonHelp: l.phonePageAddAddonHelp,
  addAddonLabel: l.phonePageAddonAddress,
  add: l.add,
  importHelp: l.importSourcesHint,
  importLabel: l.phonePageImportLabel,
  import_: l.import,
  installed: l.phonePageInstalled,
  streamLabel: l.addonRoleStream,
  subtitlesLabel: l.addonRoleSubtitles,
  catalogLabel: l.addonRoleCatalog,
  catalogDefault: l.phonePageCatalogDefault,
  noStream: l.phonePageNoStream,
  remove: l.phonePageRemove,
  traktHeading: 'Trakt',
  traktClientIdHelp: l.phonePageTraktClientIdHelp,
  traktClientIdLabel: 'Trakt Client ID',
  traktSignInHelp: l.phonePageTraktSignInHelp,
  traktOpenSignIn: l.phonePageTraktOpen,
  traktCodeLabel: l.phonePageTraktYourCode,
  traktAfterHelp: l.phonePageTraktAfter,
  traktChangeClientId: l.phonePageTraktChangeClientId,
  osHeading: 'OpenSubtitles.com',
  osApiKeyHelp: l.phonePageOsHelp,
  osApiKeyLabel: l.phonePageApiKey,
  osUsernameLabel: l.username,
  osPasswordLabel: l.password,
  save: l.save,
  signIn: l.signIn,
  signedInAs: l.signedInAs('{name}'),
  saved: l.phonePageSaved,
  fillIn: l.phonePageFillIn,
  footer: l.phonePageFooter,
  errorTraktClientId: l.errorTraktClientId,
  errorOsLogin: l.errorOsLogin,
  errorOsApiKey: l.errorOsApiKey,
  errorNoManifest: l.errorNoManifest,
);

/// Account setup from a phone: a QR code for a one-time page on this TV's
/// Wi-Fi address, where the phone's keyboard fills in Trakt and
/// OpenSubtitles.com. The page closes with this screen (or after 30 minutes);
/// the account rows on the right update while the phone works.
class TvPhoneSetupScreen extends ConsumerStatefulWidget {
  const TvPhoneSetupScreen({
    super.key,
    this.start = _startPage,
    this.stop = phone.phoneSetupStop,
    this.running = phone.phoneSetupRunning,
    this.traktCode = phone.phoneSetupTraktCode,
    this.sourcesRevision = phone.phoneSetupSourcesRevision,
    this.pollEvery = const Duration(seconds: 3),
  });

  final PhoneSetupStart start;
  final Future<void> Function() stop;
  final bool Function() running;

  /// The Trakt code waiting for approval (Trakt's device sign-in), if any.
  final phone.PhoneSetupTraktCodeItem? Function() traktCode;

  /// Changes when the phone page changed the sources (then they are reloaded).
  final BigInt Function() sourcesRevision;

  /// How often the account rows and the page's lifetime are checked.
  final Duration pollEvery;

  static Future<phone.PhoneSetupInfoItem> _startPage(phone.PhoneSetupTextItem text) =>
      phone.phoneSetupStart(text: text);

  @override
  ConsumerState<TvPhoneSetupScreen> createState() => _TvPhoneSetupScreenState();
}

class _TvPhoneSetupScreenState extends ConsumerState<TvPhoneSetupScreen> {
  phone.PhoneSetupInfoItem? _info;
  String? _error;
  bool _expired = false;
  phone.PhoneSetupTraktCodeItem? _traktCode;
  BigInt? _sourcesRevision;
  Timer? _poll;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    if (_info == null && _error == null && _poll == null) unawaited(_open());
  }

  Future<void> _open() async {
    final text = phoneSetupPageText(context.l10n);
    _sourcesRevision ??= widget.sourcesRevision();
    setState(() {
      _info = null;
      _error = null;
      _expired = false;
    });
    try {
      final info = await widget.start(text);
      if (!mounted) return;
      setState(() => _info = info);
    } catch (e) {
      if (!mounted) return;
      setState(() => _error = friendlyAccountError(e, operation: 'accounts.pair'));
    }
    _poll?.cancel();
    _poll = Timer.periodic(widget.pollEvery, (_) => _check());
  }

  void _check() {
    if (!mounted) return;
    ref
      ..invalidate(traktStatusProvider)
      ..invalidate(openSubtitlesStatusProvider);
    final revision = widget.sourcesRevision();
    if (_sourcesRevision != null && revision != _sourcesRevision) {
      ref.read(settingsProvider.notifier).reload(includeCatalog: true);
    }
    _sourcesRevision = revision;
    final code = widget.traktCode();
    if (code?.userCode != _traktCode?.userCode) setState(() => _traktCode = code);
    if (_info != null && !_expired && !widget.running()) setState(() => _expired = true);
  }

  @override
  void initState() {
    super.initState();
    _settings = ref.read(settingsProvider.notifier);
  }

  /// Read up front: `ref` can't be used any more once the screen is disposed.
  late final SettingsNotifier _settings;

  @override
  void dispose() {
    _poll?.cancel();
    // A change the phone made since the last check (or while the page shuts
    // down) must still reach the app's settings, or the next settings change
    // on the TV would save the old addon lists over it.
    final settings = _settings;
    final revision = widget.sourcesRevision;
    final seen = _sourcesRevision;
    unawaited(
      widget.stop().catchError((Object _) {}).then((_) {
        if (seen != null && revision() != seen) settings.reload(includeCatalog: true);
      }),
    );
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final info = _info;
    return Material(
      color: PhoenixColors.bg,
      child: Padding(
        padding: const EdgeInsets.fromLTRB(
          TvMetrics.detailsInset,
          TvMetrics.safeTop,
          TvMetrics.safeRight,
          TvMetrics.safeBottom,
        ),
        child: Row(
          children: [
            SizedBox(
              width: 300,
              height: 300,
              child: Center(
                child: switch ((info, _error, _expired)) {
                  (_, final String error, _) => Text(
                    l.phoneSetupFailed(error),
                    textAlign: TextAlign.center,
                    style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.lead),
                  ),
                  (_, _, true) => Text(
                    l.phoneSetupExpired,
                    textAlign: TextAlign.center,
                    style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.lead),
                  ),
                  (final phone.PhoneSetupInfoItem info, _, _) => PhoneSetupQr(size: info.qrSize, dark: info.qrDark),
                  _ => const CircularProgressIndicator(),
                },
              ),
            ),
            const SizedBox(width: 48),
            Expanded(
              child: Column(
                mainAxisAlignment: MainAxisAlignment.center,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    l.phoneSetupTitle,
                    style: const TextStyle(
                      color: PhoenixColors.textPrimary,
                      fontSize: PhoenixType.display,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                  const SizedBox(height: 12),
                  Text(
                    info == null && _error == null ? l.phoneSetupStarting : l.phoneSetupScan,
                    style: const TextStyle(color: TvColors.textSoft, fontSize: PhoenixType.lead, height: 1.4),
                  ),
                  if (info != null && !_expired) ...[
                    const SizedBox(height: 14),
                    Text(
                      l.phoneSetupOrOpen,
                      style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body),
                    ),
                    const SizedBox(height: 4),
                    SelectableText(
                      info.url,
                      style: const TextStyle(
                        color: PhoenixColors.textPrimary,
                        fontSize: PhoenixType.body,
                        fontFeatures: [FontFeature.tabularFigures()],
                      ),
                    ),
                  ],
                  const SizedBox(height: 22),
                  _AccountStatusRows(traktCode: _expired ? null : _traktCode),
                  const SizedBox(height: 22),
                  SizedBox(
                    width: 360,
                    child: Column(
                      crossAxisAlignment: CrossAxisAlignment.stretch,
                      children: [
                        if (_expired || _error != null) ...[
                          TvPanelRow(
                            autofocus: true,
                            title: l.phoneSetupRestart,
                            icon: Icons.qr_code_2_rounded,
                            onPressed: () => unawaited(_open()),
                          ),
                          const SizedBox(height: 8),
                        ],
                        TvPanelRow(
                          autofocus: !(_expired || _error != null),
                          title: l.close,
                          icon: Icons.check_rounded,
                          onPressed: () => Navigator.of(context).maybePop(),
                        ),
                      ],
                    ),
                  ),
                ],
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// `https://trakt.tv/activate` → `trakt.tv/activate` (easier to read on a TV).
String shortUrl(String url) {
  final u = Uri.tryParse(url);
  if (u == null || u.host.isEmpty) return url;
  final path = u.path == '/' ? '' : u.path;
  return '${u.host}$path';
}

/// Trakt and OpenSubtitles.com as they are on the TV right now.
class _AccountStatusRows extends ConsumerWidget {
  const _AccountStatusRows({this.traktCode});

  /// Shown on the Trakt line while the phone page's code waits for approval.
  final phone.PhoneSetupTraktCodeItem? traktCode;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l = context.l10n;
    final trakt = ref.watch(traktStatusProvider).value;
    final os = ref.watch(openSubtitlesStatusProvider).value;
    final streamAddons = ref.watch(settingsProvider.select((s) => s.streamAddons.length));
    final traktText = switch (trakt) {
      null => '…',
      final t when t.connected => l.connectedAs(t.username ?? ''),
      _ when traktCode != null => l.phoneSetupTraktCode(traktCode!.userCode, shortUrl(traktCode!.verificationUrl)),
      final t when t.configured => l.phoneSetupClientIdSaved,
      _ => l.phoneSetupNotSetUp,
    };
    final osText = switch (os) {
      null => '…',
      final o when o.signedIn => l.signedInAs(o.username ?? ''),
      final o when o.configured => l.phoneSetupApiKeyReady,
      _ => l.phoneSetupNotSetUp,
    };
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        _StatusLine(
          name: l.settingsSourcesAddons,
          text: l.phoneSetupSourcesCount(streamAddons),
          done: streamAddons > 0,
        ),
        const SizedBox(height: 8),
        _StatusLine(name: 'Trakt', text: traktText, done: trakt?.connected ?? false),
        const SizedBox(height: 8),
        _StatusLine(name: 'OpenSubtitles.com', text: osText, done: os?.signedIn ?? false),
      ],
    );
  }
}

class _StatusLine extends StatelessWidget {
  const _StatusLine({required this.name, required this.text, required this.done});

  final String name;
  final String text;
  final bool done;

  @override
  Widget build(BuildContext context) => Row(
    children: [
      Icon(
        done ? Icons.check_circle_rounded : Icons.radio_button_unchecked_rounded,
        size: 20,
        color: done ? PhoenixColors.healthyGreen : PhoenixColors.textMuted,
      ),
      const SizedBox(width: 10),
      Text(
        '$name  ',
        style: const TextStyle(
          color: PhoenixColors.textPrimary,
          fontSize: PhoenixType.bodyLarge,
          fontWeight: FontWeight.w600,
        ),
      ),
      Flexible(
        child: Text(
          text,
          maxLines: 1,
          overflow: TextOverflow.ellipsis,
          style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.bodyLarge),
        ),
      ),
    ],
  );
}

/// A QR code from [size] × [size] modules (true = dark), on white with the
/// four-module quiet zone phone cameras need.
class PhoneSetupQr extends StatelessWidget {
  const PhoneSetupQr({super.key, required this.size, required this.dark});

  final int size;
  final List<bool> dark;

  @override
  Widget build(BuildContext context) => AspectRatio(
    aspectRatio: 1,
    child: DecoratedBox(
      decoration: BoxDecoration(color: Colors.white, borderRadius: BorderRadius.circular(PhoenixRadius.md)),
      child: CustomPaint(painter: _QrPainter(size, dark)),
    ),
  );
}

class _QrPainter extends CustomPainter {
  _QrPainter(this.modules, this.dark);

  final int modules;
  final List<bool> dark;

  static const _quietZone = 4;

  @override
  void paint(Canvas canvas, Size size) {
    final total = modules + 2 * _quietZone;
    final cell = size.shortestSide / total;
    final paint = Paint()
      ..color = Colors.black
      ..isAntiAlias = false;
    for (var y = 0; y < modules; y++) {
      for (var x = 0; x < modules; x++) {
        if (!dark[y * modules + x]) continue;
        canvas.drawRect(
          // A hair wider than the cell, so no seams show between modules.
          Rect.fromLTWH((x + _quietZone) * cell, (y + _quietZone) * cell, cell + 0.5, cell + 0.5),
          paint,
        );
      }
    }
  }

  @override
  bool shouldRepaint(_QrPainter old) => old.modules != modules || !identical(old.dark, dark);
}
