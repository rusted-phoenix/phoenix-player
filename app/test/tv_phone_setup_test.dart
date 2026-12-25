import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/accounts/application/accounts_providers.dart';
import 'package:phoenix/features/accounts/presentation/trakt_app_guide.dart' show traktRedirectUris;
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/player/application/keep_awake.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/accounts.dart' as accounts_api;
import 'package:phoenix/src/rust/api/phone_setup.dart' as phone;
import 'package:phoenix/ui/theme/phoenix_theme.dart';
import 'package:phoenix/ui/tv/tv_phone_setup.dart';
import 'package:phoenix/ui/tv/tv_widgets.dart' show TvPanelRow;

const _url = 'http://192.168.1.20:40123/s/0123456789abcdef0123456789abcdef';

phone.PhoneSetupInfoItem _info() =>
    phone.PhoneSetupInfoItem(url: _url, qrSize: 21, qrDark: List.generate(21 * 21, (i) => i.isEven));

accounts_api.TraktStatusItem _trakt({bool configured = false, bool connected = false, String? username}) =>
    accounts_api.TraktStatusItem(
      configured: configured,
      customKeys: configured,
      hasBuildKeys: false,
      connected: connected,
      username: username,
    );

accounts_api.OpenSubtitlesStatusItem _os({bool configured = false, bool signedIn = false, String? username}) =>
    accounts_api.OpenSubtitlesStatusItem(
      configured: configured,
      customApiKey: configured,
      hasBuildKey: false,
      signedIn: signedIn,
      username: username,
      vip: false,
      allowedDownloads: 0,
    );

class _CountingSettings extends SettingsNotifier {
  int reloads = 0;

  @override
  AppSettings build() => const AppSettings(streamAddons: ['https://addon.example.test/manifest.json']);

  @override
  void reload({bool includeCatalog = false}) => reloads++;
}

class _Fake {
  int revision = 0;
  int accounts = 0;
  int syncs = 0;
  String syncResult = 'Added 12 movies';
  bool opened = false;
  phone.PhoneSetupCard? lastSet;
  final starts = <phone.PhoneSetupTextItem>[];
  int stops = 0;
  bool running = true;
  phone.PhoneSetupTraktCodeItem? traktCode;
  final settings = _CountingSettings();

  /// What the TV's screen was told: stay on (true) or may sleep (false).
  final awake = <bool>[];
  Object? failWith;
  var trakt = _trakt();
  var os = _os();

  Future<phone.PhoneSetupInfoItem> start(phone.PhoneSetupTextItem text, phone.PhoneSetupCard? card) async {
    starts.add(text);
    if (failWith case final e?) throw e;
    return _info();
  }

  Future<void> stop() async => stops++;

  phone.PhoneSetupStatusItem status() => phone.PhoneSetupStatusItem(
    running: running,
    phoneOpened: opened,
    settingsRevision: revision,
    accountsRevision: accounts,
    lastSet: lastSet,
    traktCode: traktCode,
  );
}

Future<void> _pump(WidgetTester tester, _Fake fake, {Duration pollEvery = const Duration(seconds: 1)}) async {
  tester.view
    ..physicalSize = const Size(1920, 1080)
    ..devicePixelRatio = 2;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    ProviderScope(
      overrides: [
        traktStatusProvider.overrideWith((ref) async => fake.trakt),
        openSubtitlesStatusProvider.overrideWith((ref) async => fake.os),
        settingsProvider.overrideWith(() => fake.settings),
      ],
      child: MaterialApp(
        localizationsDelegates: phoenixLocalizationsDelegates,
        supportedLocales: AppLocalizations.supportedLocales,
        theme: phoenixTheme(),
        home: Builder(
          builder: (context) => Scaffold(
            body: Center(
              child: TextButton(
                onPressed: () => Navigator.of(context).push(
                  MaterialPageRoute<void>(
                    builder: (_) => TvPhoneSetupScreen(
                      start: fake.start,
                      stop: fake.stop,
                      status: fake.status,
                      syncTrakt: (_) async {
                        fake.syncs++;
                        return fake.syncResult;
                      },
                      pollEvery: pollEvery,
                      keepAwake: KeepAwake(apply: (on) async => fake.awake.add(on)),
                    ),
                  ),
                ),
                child: const Text('open'),
              ),
            ),
          ),
        ),
      ),
    ),
  );
  await tester.tap(find.text('open'));
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('a long Trakt sync result fits next to the steps', (tester) async {
    final fake = _Fake()
      ..opened = true
      ..syncResult = 'Synced: 555 movies imported, 5299 episodes imported, 67 shows marked watched\n'
          'Not found on Trakt, but still in your library: '
          '${[for (var i = 1; i <= 5; i++) 'A Series With a Rather Long Name $i ($i episodes)'].join(', ')} and 12 more. '
          'Trakt may number these episodes differently.';
    await _pump(tester, fake);
    fake
      ..accounts = 1
      ..lastSet = phone.PhoneSetupCard.trakt
      ..trakt = _trakt(configured: true, connected: true);
    await tester.pump(const Duration(seconds: 1));
    await tester.pumpAndSettle();
    expect(find.text(fake.syncResult), findsOneWidget);
    expect(tester.takeException(), isNull, reason: 'no overflow');
  });

  testWidgets('shows the QR code and address, then follows what the phone sets', (tester) async {
    final fake = _Fake();
    await _pump(tester, fake);

    expect(fake.starts, hasLength(1));
    final text = fake.starts.single;
    expect(text.lang, 'en');
    expect(text.signedInAs, 'Signed in as {name}', reason: 'Rust fills in the name');
    expect(text.traktGuide.create, contains('Create app'));

    expect(find.byType(PhoneSetupQr), findsOneWidget);
    expect(find.text(_url), findsOneWidget);
    expect(find.text('Not set up'), findsNWidgets(2));
    expect(find.text('1 stream addon'), findsOneWidget);

    // The phone changed the sources: the TV reloads them.
    expect(fake.settings.reloads, 0);
    fake.revision = 1;
    await tester.pump(const Duration(seconds: 1));
    await tester.pumpAndSettle();
    expect(fake.settings.reloads, 1);
    await tester.pump(const Duration(seconds: 1));
    expect(fake.settings.reloads, 1, reason: 'only when it changes');

    // The phone saves a Client ID, then signs in; OpenSubtitles too.
    fake
      ..opened = true
      ..accounts = 1
      ..trakt = _trakt(configured: true)
      ..os = _os(configured: true);
    await tester.pump(const Duration(seconds: 1));
    await tester.pumpAndSettle();
    expect(find.text('Client ID saved, not signed in yet'), findsOneWidget);

    expect(find.byType(PhoneSetupQr), findsNothing, reason: 'the phone is there');
    expect(find.text('Phone connected'), findsOneWidget);
    await tester.tap(find.widgetWithText(TvPanelRow, 'Show the QR code'));
    await tester.pumpAndSettle();
    expect(find.byType(PhoneSetupQr), findsOneWidget);

    // The phone page asked Trakt for a code: the TV shows it too.
    fake.traktCode = const phone.PhoneSetupTraktCodeItem(
      userCode: '5055CC52',
      verificationUrl: 'https://trakt.tv/activate',
    );
    await tester.pump(const Duration(seconds: 1));
    await tester.pumpAndSettle();
    expect(find.text('5055CC52'), findsOneWidget, reason: 'large, instead of the QR code');
    expect(find.text('Enter 5055CC52 at trakt.tv/activate'), findsOneWidget);
    expect(find.text('Ready, not signed in'), findsOneWidget);

    fake
      ..accounts = 2
      ..lastSet = phone.PhoneSetupCard.trakt
      ..traktCode = null
      ..trakt = _trakt(configured: true, connected: true, username: 'sintel')
      ..os = _os(configured: true, signedIn: true, username: 'bunny');
    await tester.pump(const Duration(seconds: 1));
    await tester.pumpAndSettle();
    // The TV syncs at once and says what it added.
    expect(fake.syncs, 1);
    expect(find.text('Added 12 movies'), findsOneWidget);
    expect(find.text('Connected as sintel'), findsOneWidget);
    expect(find.text('Signed in as bunny'), findsOneWidget);

    // Close stops the page.
    await tester.tap(find.widgetWithText(TvPanelRow, 'Done'));
    await tester.pumpAndSettle();
    expect(find.byType(TvPhoneSetupScreen), findsNothing);
    expect(fake.stops, 1);
  });

  testWidgets('a sources change the phone made just before closing is still loaded', (tester) async {
    final fake = _Fake();
    await _pump(tester, fake, pollEvery: const Duration(hours: 1));
    fake.revision = 1;
    await tester.tap(find.widgetWithText(TvPanelRow, 'Done'));
    await tester.pumpAndSettle();
    expect(fake.stops, 1);
    expect(fake.settings.reloads, 1);
  });

  testWidgets('when the page has run out, a new code can be shown', (tester) async {
    final fake = _Fake();
    await _pump(tester, fake);
    fake.running = false;
    await tester.pump(const Duration(seconds: 1));
    await tester.pumpAndSettle();
    expect(find.text('The setup page closed after 30 minutes without use.'), findsOneWidget);
    expect(find.byType(PhoneSetupQr), findsNothing);
    expect(find.text(_url), findsNothing);

    fake.running = true;
    await tester.tap(find.widgetWithText(TvPanelRow, 'Show a new code'));
    await tester.pumpAndSettle();
    expect(fake.starts, hasLength(2));
    expect(find.byType(PhoneSetupQr), findsOneWidget);
  });

  testWidgets('the TV stays on while the setup page is open', (tester) async {
    final fake = _Fake();
    await _pump(tester, fake);
    expect(fake.awake, [true]);

    fake.running = false;
    await tester.pump(const Duration(seconds: 1));
    await tester.pumpAndSettle();
    expect(fake.awake, [true, false], reason: 'nothing is open any more');

    fake.running = true;
    await tester.tap(find.widgetWithText(TvPanelRow, 'Show a new code'));
    await tester.pumpAndSettle();
    expect(fake.awake, [true, false, true]);

    await tester.tap(find.widgetWithText(TvPanelRow, 'Done'));
    await tester.pumpAndSettle();
    expect(fake.awake, [true, false, true, false]);
  });

  testWidgets('without a network it says why and can try again', (tester) async {
    final fake = _Fake()..failWith = Exception('no network');
    await _pump(tester, fake);
    expect(find.textContaining("Couldn't open the setup page"), findsOneWidget);
    expect(find.byType(PhoneSetupQr), findsNothing);
    fake.failWith = null;
    await tester.tap(find.widgetWithText(TvPanelRow, 'Show a new code'));
    await tester.pumpAndSettle();
    expect(find.byType(PhoneSetupQr), findsOneWidget);
  });

  test('every language fills the whole phone page', () async {
    for (final locale in AppLocalizations.supportedLocales) {
      final l = await AppLocalizations.delegate.load(locale);
      final t = phoneSetupPageText(l);
      for (final s in [
        t.title,
        t.sourcesHeading,
        t.addAddonHelp,
        t.importHelp,
        t.noStream,
        t.remove,
        t.errorNoManifest,
        t.intro,
        t.traktGuide.intro,
        t.traktGuide.account,
        t.traktGuide.open,
        t.traktGuide.create,
        t.traktGuide.redirects,
        t.traktGuide.copy,
        t.traktGuide.copied,
        t.traktGuide.clientId,
        t.traktGuide.reuse,
        t.traktGuide.unused,
        t.traktCodeHelp,
        t.traktFinished,
        t.tmdbHelp,
        t.tmdbOpen,
        t.closed,
        t.errorAddonAddress,
        t.errorCatalogAddon,
        t.errorOffline,
        t.traktOpenSignIn,
        t.traktAfterHelp,
        t.osApiKeyHelp,
        t.saved,
        t.fillIn,
        t.footer,
        t.errorTraktClientId,
      ]) {
        expect(s, isNotEmpty, reason: locale.toString());
      }
      expect(t.signedInAs, contains('{name}'), reason: locale.toString());
      expect(t.traktGuide.redirectUris, traktRedirectUris);
      expect(t.lang, locale.languageCode);
    }
  });

  test('shortUrl drops the scheme and a bare slash', () {
    expect(shortUrl('https://trakt.tv/activate'), 'trakt.tv/activate');
    expect(shortUrl('https://trakt.tv/'), 'trakt.tv');
    expect(shortUrl('not a url'), 'not a url');
  });
}
