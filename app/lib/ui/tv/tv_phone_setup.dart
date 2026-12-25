import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/accounts/application/accounts_providers.dart';
import '../../features/accounts/presentation/trakt_app_guide.dart' show traktRedirectUris;
import '../../features/browse/application/library_providers.dart';
import '../../features/browse/application/metadata_source.dart';
import '../../features/player/application/keep_awake.dart';
import '../../features/sources/presentation/metadata_source_panel.dart';
import '../../src/rust/api/types.dart';
import '../../l10n/l10n.dart';
import '../../src/rust/api/accounts.dart' as accounts_api;
import '../../src/rust/api/phone_setup.dart' as phone;
import '../theme/phoenix_theme.dart';
import 'tv_theme.dart';
import 'tv_widgets.dart';

/// Opens the setup page for [text] and returns its address and QR code.
typedef PhoneSetupStart = Future<phone.PhoneSetupInfoItem> Function(
  phone.PhoneSetupTextItem text,
  phone.PhoneSetupCard? card,
);

/// Shows [TvPhoneSetupScreen] over the TV Settings; its QR code opens the page
/// at [card]. When it closes, the
/// account statuses are read again so the Accounts rows show what the phone set.
Future<void> showTvPhoneSetup(BuildContext context, WidgetRef ref, {phone.PhoneSetupCard? card}) async {
  await showGeneralDialog<void>(
    context: context,
    barrierDismissible: true,
    barrierLabel: context.l10n.close,
    barrierColor: PhoenixColors.bg,
    pageBuilder: (_, _, _) => TvPhoneSetupScreen(card: card),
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
  connected: l.phonePageConnected,
  closed: l.phonePageClosed,
  unreachable: l.phonePageUnreachable,
  busy: l.checkingForUpdates,
  reloadHelp: l.phonePageReload,
  optional: l.phonePageOptional,
  notSetUp: l.phoneSetupNotSetUp,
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
  noStream: l.phonePageNoStream,
  remove: l.phonePageRemove,
  tmdbHeading: 'TMDB',
  tmdbHelp: l.phonePageTmdbHelp,
  tmdbOpen: l.phonePageTmdbOpen,
  tmdbTokenLabel: l.phonePageTmdbPaste,
  tmdbTokenName: l.tmdbOwnTokenPlaceholder,
  tmdbSave: l.phonePageTmdbSave,
  tmdbRemove: l.tmdbOwnTokenRemove,
  tmdbBuiltIn: l.phonePageTmdbBuiltIn,
  tmdbOwnToken: l.phonePageTmdbOwn,
  tmdbCinemeta: l.phonePageTmdbCinemeta,
  tmdbRefused: l.metadataSourceRejected,
  tmdbAccepted: l.tmdbOwnTokenAccepted,
  tmdbUnchecked: l.tmdbOwnTokenUnchecked,
  errorTmdbToken: l.tmdbOwnTokenRejected,
  traktHeading: 'Trakt',
  traktGuide: phone.PhoneSetupTraktGuideItem(
    intro: l.traktGuideIntro,
    account: l.traktGuideAccount,
    open: l.traktGuideOpen,
    create: l.traktGuideCreate,
    redirects: l.traktGuideRedirects,
    copy: l.traktGuideCopy,
    copied: l.traktGuideCopied,
    clientId: l.traktGuideClientId,
    reuse: l.traktGuideReuse,
    unused: l.traktGuideUnused,
    redirectUris: traktRedirectUris,
  ),
  traktStarting: l.phonePageTraktStarting,
  traktWaiting: l.phonePageTraktWaiting,
  traktCodeHelp: l.phonePageTraktSignInHelp,
  traktFinished: l.phonePageTraktDone,
  traktConnectedHelp: l.phonePageTraktConnectedHelp,
  traktConnectedAs: l.connectedAs('{name}'),
  traktOpenSignIn: l.phonePageTraktOpen,
  traktAfterHelp: l.phonePageTraktAfter,
  traktChangeClientId: l.phonePageTraktChangeClientId,
  osHeading: 'OpenSubtitles.com',
  osApiKeyHelp: l.phonePageOsHelp,
  osApiKeyLabel: l.phonePageApiKey,
  osReady: l.phoneSetupApiKeyReady,
  osUsernameLabel: l.username,
  osPasswordLabel: l.password,
  save: l.save,
  signIn: l.signIn,
  signedInAs: l.signedInAs('{name}'),
  saved: l.phonePageSaved,
  fillIn: l.phonePageFillIn,
  footer: l.phonePageFooter,
  errorTraktClientId: l.phonePageTraktRefused,
  errorOsLogin: l.errorOsLogin,
  errorOsApiKey: l.errorOsApiKey,
  errorNoManifest: l.errorNoManifest,
  errorAddonAddress: l.phonePageAddonFailed,
  errorCatalogAddon: l.catalogAddonNotUsed,
  errorOffline: l.phonePageOffline,
);

/// Setup from a phone: a QR code for a one-time page on this TV's Wi-Fi
/// address, where the phone's keyboard fills in sources, TMDB, Trakt and
/// OpenSubtitles.com. Once a phone is there, the QR code gives way to the
/// current step. The page closes with this screen (or after 30 minutes without use).
class TvPhoneSetupScreen extends ConsumerStatefulWidget {
  const TvPhoneSetupScreen({
    super.key,
    this.card,
    this.start = _startPage,
    this.stop = phone.phoneSetupStop,
    this.status = phone.phoneSetupStatus,
    this.syncTrakt = _syncNow,
    this.pollEvery = const Duration(seconds: 1),
    this.keepAwake,
  });

  /// The card the QR code opens.
  final phone.PhoneSetupCard? card;
  final PhoneSetupStart start;
  final Future<void> Function() stop;

  /// What the phone did so far (cheap: read every [pollEvery]).
  final phone.PhoneSetupStatusItem Function() status;

  /// Syncs with Trakt right after the approval; returns what it did.
  final Future<String> Function(ProviderContainer container) syncTrakt;
  final Duration pollEvery;

  /// Keeps the TV's screen on while the page is open (tests pass their own).
  final KeepAwake? keepAwake;

  static Future<phone.PhoneSetupInfoItem> _startPage(phone.PhoneSetupTextItem text, phone.PhoneSetupCard? card) =>
      phone.phoneSetupStart(text: text, card: card);

  static Future<String> _syncNow(ProviderContainer container) async {
    final report = await accounts_api.traktSyncNow();
    container.read(libraryProvider.notifier).reload();
    return describeTraktSync(report);
  }

  @override
  ConsumerState<TvPhoneSetupScreen> createState() => _TvPhoneSetupScreenState();
}

class _TvPhoneSetupScreenState extends ConsumerState<TvPhoneSetupScreen> {
  phone.PhoneSetupInfoItem? _info;
  String? _error;
  bool _expired = false;
  bool _showQr = false;

  /// What the Trakt sync after the approval is doing or did.
  String? _traktNotice;
  phone.PhoneSetupStatusItem? _status;
  Timer? _poll;

  /// Making the accounts on the phone takes a while: without this the TV's
  /// screensaver would start meanwhile.
  late final KeepAwake _keepAwake = widget.keepAwake ?? KeepAwake();

  /// Outlives the screen, unlike `ref`: a change made just before it closes
  /// must still reach the app.
  late ProviderContainer _container;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _container = ProviderScope.containerOf(context);
    if (_info == null && _error == null && _poll == null) unawaited(_open());
  }

  Future<void> _open() async {
    final text = phoneSetupPageText(context.l10n);
    _status ??= widget.status();
    setState(() {
      _info = null;
      _error = null;
      _expired = false;
      _showQr = false;
    });
    try {
      final info = await widget.start(text, widget.card);
      if (!mounted) return;
      setState(() => _info = info);
      _keepAwake.set(true);
    } catch (e) {
      if (!mounted) return;
      setState(() => _error = friendlyAccountError(e, operation: 'accounts.pair'));
    }
    _poll?.cancel();
    _poll = Timer.periodic(widget.pollEvery, (_) => _check());
  }

  void _check() {
    if (!mounted) return;
    final before = _status;
    final now = widget.status();
    _apply(before, now);
    if (now == before && (_info == null || _expired || now.running)) return;
    setState(() {
      _status = now;
      if (now.lastSet != before?.lastSet || now.traktCode != before?.traktCode) _showQr = false;
      if (_info != null && !now.running) _expired = true;
    });
    if (_expired) _keepAwake.set(false);
  }

  /// Loads what the phone changed between two looks at it.
  void _apply(phone.PhoneSetupStatusItem? before, phone.PhoneSetupStatusItem now) {
    if (before == null) return;
    if (now.settingsRevision != before.settingsRevision) {
      _container.read(settingsProvider.notifier).reload(includeCatalog: true);
      _container.invalidate(ownTmdbTokenProvider);
    }
    if (now.accountsRevision != before.accountsRevision) {
      _container
        ..invalidate(traktStatusProvider)
        ..invalidate(openSubtitlesStatusProvider);
      if (now.lastSet == phone.PhoneSetupCard.trakt) unawaited(_syncTrakt());
    }
  }

  Future<void> _syncTrakt() async {
    final l = currentL10n;
    if (mounted) setState(() => _traktNotice = l.tvTraktSyncing);
    String notice;
    try {
      notice = await widget.syncTrakt(_container);
    } catch (e) {
      notice = l.syncFailed(friendlyAccountError(e, operation: 'accounts.sync'));
    }
    if (mounted) setState(() => _traktNotice = notice);
  }

  @override
  void dispose() {
    _poll?.cancel();
    _keepAwake.set(false);
    // A change the phone made since the last look (or while the page shuts
    // down) must still reach the app's settings, or the next settings change
    // on the TV would save the old addon lists over it.
    final seen = _status;
    unawaited(widget.stop().then((_) => _apply(seen, widget.status())).catchError((Object _) {}));
    super.dispose();
  }

  /// The big square on the left: the code to scan, then the current step.
  Widget _square(AppLocalizations l) {
    final code = _status?.traktCode;
    final info = _info;
    if (_error != null || _expired) {
      return Text(
        _error != null ? l.phoneSetupFailed(_error!) : l.phoneSetupExpired,
        textAlign: TextAlign.center,
        style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.lead),
      );
    }
    if (info == null) return const CircularProgressIndicator();
    if (_showQr || !(_status?.phoneOpened ?? false)) return PhoneSetupQr(size: info.qrSize, dark: info.qrDark);
    if (code != null) {
      return _Step(icon: Icons.hourglass_top_rounded, title: code.userCode, big: true, text: l.phoneSetupCodeFilled);
    }
    final last = _status?.lastSet;
    if (last == null) return _Step(icon: Icons.phone_android_rounded, title: l.phoneSetupConnected);
    final card = _cardStatus(ref, l, last);
    return _Step(
      icon: card.done ? Icons.check_circle_rounded : Icons.phone_android_rounded,
      color: card.done ? PhoenixColors.healthyGreen : TvColors.textSoft,
      title: card.name,
      text: last == phone.PhoneSetupCard.trakt ? _traktNotice ?? card.text : card.text,
    );
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final info = _info;
    final onPhone = (_status?.phoneOpened ?? false) && !_showQr;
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
            // The QR code's size; a step with a lot to say may grow taller.
            ConstrainedBox(
              constraints: const BoxConstraints(minWidth: 300, maxWidth: 300, minHeight: 300),
              child: Center(
                heightFactor: 1,
                child: _square(l),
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
                    info == null && _error == null
                        ? l.phoneSetupStarting
                        : (onPhone ? l.phoneSetupContinue : l.phoneSetupScan),
                    style: const TextStyle(color: TvColors.textSoft, fontSize: PhoenixType.lead, height: 1.4),
                  ),
                  if (info != null && !_expired && !onPhone) ...[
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
                  _AccountStatusRows(traktCode: _expired ? null : _status?.traktCode),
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
                          title: l.tvKeyboardDone,
                          icon: Icons.check_rounded,
                          onPressed: () => Navigator.of(context).maybePop(),
                        ),
                        if (info != null && !_expired && onPhone) ...[
                          const SizedBox(height: 8),
                          TvPanelRow(
                            title: l.phoneSetupShowCode,
                            icon: Icons.qr_code_2_rounded,
                            onPressed: () => setState(() => _showQr = true),
                          ),
                        ],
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

/// One step in place of the QR code.
class _Step extends StatelessWidget {
  const _Step({
    required this.icon,
    required this.title,
    this.text,
    this.color = TvColors.textSoft,
    this.big = false,
  });

  final IconData icon;
  final Color color;
  final String title;
  final String? text;

  /// A code to read across the room.
  final bool big;

  @override
  Widget build(BuildContext context) => Column(
    mainAxisSize: MainAxisSize.min,
    children: [
      Icon(icon, size: 64, color: color),
      const SizedBox(height: 18),
      FittedBox(
        child: Text(
          title,
          style: TextStyle(
            color: PhoenixColors.textPrimary,
            fontSize: big ? PhoenixType.jumbo : PhoenixType.heading,
            fontWeight: FontWeight.w700,
          ),
        ),
      ),
      if (text case final text?) ...[
        const SizedBox(height: 10),
        // A Trakt sync can have a lot to say: too long for the screen, it gets
        // smaller instead of being cut off.
        Flexible(
          child: FittedBox(
            fit: BoxFit.scaleDown,
            child: SizedBox(
              width: 300,
              child: Text(
                text,
                textAlign: TextAlign.center,
                style: const TextStyle(color: TvColors.textSoft, fontSize: PhoenixType.lead, height: 1.4),
              ),
            ),
          ),
        ),
      ],
    ],
  );
}

/// One of the things the phone sets up, as it is on the TV right now.
/// [traktCode] waits for the user's approval on Trakt.
({String name, String text, bool done}) _cardStatus(
  WidgetRef ref,
  AppLocalizations l,
  phone.PhoneSetupCard card, {
  phone.PhoneSetupTraktCodeItem? traktCode,
}) {
  switch (card) {
    case phone.PhoneSetupCard.sources:
      final addons = ref.watch(settingsProvider.select((s) => s.streamAddons.length));
      return (name: l.settingsSourcesAddons, text: l.phoneSetupSourcesCount(addons), done: addons > 0);
    case phone.PhoneSetupCard.tmdb:
      final source = ref.watch(settingsProvider.select((s) => s.metadataSource));
      final own = source == MetadataSourceChoice.tmdbOwnToken && ref.watch(ownTmdbTokenProvider);
      final problem = metadataSourceProblem(ref, l);
      final text = switch (source) {
        MetadataSourceChoice.cinemeta => l.phonePageTmdbCinemeta,
        _ when own => l.phonePageTmdbOwn,
        _ => l.phonePageTmdbBuiltIn,
      };
      return (name: 'TMDB', text: problem ?? text, done: own && problem == null);
    case phone.PhoneSetupCard.trakt:
      final trakt = ref.watch(traktStatusProvider).value;
      final text = switch (trakt) {
        null => '…',
        final t when t.connected => l.connectedAs(t.username ?? ''),
        _ when traktCode != null => l.phoneSetupTraktCode(traktCode.userCode, shortUrl(traktCode.verificationUrl)),
        final t when t.configured => l.phoneSetupClientIdSaved,
        _ => l.phoneSetupNotSetUp,
      };
      return (name: 'Trakt', text: text, done: trakt?.connected ?? false);
    case phone.PhoneSetupCard.openSubtitles:
      final os = ref.watch(openSubtitlesStatusProvider).value;
      final text = switch (os) {
        null => '…',
        final o when o.signedIn => l.signedInAs(o.username ?? ''),
        final o when o.configured => l.phoneSetupApiKeyReady,
        _ => l.phoneSetupNotSetUp,
      };
      return (name: 'OpenSubtitles.com', text: text, done: os?.signedIn ?? false);
  }
}

/// Every [_cardStatus], one line each.
class _AccountStatusRows extends ConsumerWidget {
  const _AccountStatusRows({this.traktCode});

  final phone.PhoneSetupTraktCodeItem? traktCode;

  @override
  Widget build(BuildContext context, WidgetRef ref) {
    final l = context.l10n;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      spacing: 8,
      children: [
        for (final card in phone.PhoneSetupCard.values)
          _StatusLine(status: _cardStatus(ref, l, card, traktCode: traktCode)),
      ],
    );
  }
}

class _StatusLine extends StatelessWidget {
  const _StatusLine({required this.status});

  final ({String name, String text, bool done}) status;

  @override
  Widget build(BuildContext context) => Row(
    children: [
      Icon(
        status.done ? Icons.check_circle_rounded : Icons.radio_button_unchecked_rounded,
        size: 20,
        color: status.done ? PhoenixColors.healthyGreen : PhoenixColors.textMuted,
      ),
      const SizedBox(width: 10),
      Text(
        '${status.name}  ',
        style: const TextStyle(
          color: PhoenixColors.textPrimary,
          fontSize: PhoenixType.bodyLarge,
          fontWeight: FontWeight.w600,
        ),
      ),
      Flexible(
        child: Text(
          status.text,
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
