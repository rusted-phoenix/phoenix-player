import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/details_common.dart';
import 'package:phoenix/ui/mobile/mobile_home_screen.dart';
import 'package:phoenix/ui/theme/phoenix_poster_marks.dart';

SourceItem _src({int seeds = 12, int peers = 0, String? provider}) => SourceItem(
      magnet: 'magnet:?xt=urn:btih:0123456789abcdef0123456789abcdef01234567',
      quality: '1080p',
      height: 1080,
      seeds: seeds,
      peers: peers,
      title: 'Sintel 1080p',
      provider: provider,
    );

void main() {
  final l = lookupAppLocalizations(const Locale('en'));

  test('a source row names the indexer, not the stream addon in front of it', () {
    expect(sourceProviderLabel(_src(provider: 'Addon · Indexer')), 'Indexer');
    expect(sourceProviderLabel(_src(provider: 'Catalog')), 'Catalog');
    expect(sourceProviderLabel(_src()), '');
  });

  test('peers are shown only when the source reports them', () {
    // Stream addons report seeds alone: no "0 peers".
    expect(sourceSwarmParts(l, _src()), ['12 seeds']);
    expect(sourceSwarmParts(l, _src(peers: 40)), ['12 seeds', '40 peers']);
  });

  testWidgets('a poster tile runs its long-press action', (tester) async {
    var taps = 0;
    var holds = 0;
    await tester.pumpWidget(
      ProviderScope(
        child: MaterialApp(
          home: Center(
            child: SizedBox(
              height: 206,
              child: MobilePosterTile(
                width: 126,
                title: 'Sintel',
                poster: null,
                rating: null,
                onTap: () => taps++,
                onLongPress: () => holds++,
              ),
            ),
          ),
        ),
      ),
    );
    await tester.longPress(find.byType(MobilePosterTile));
    expect((taps, holds), (0, 1));
    await tester.tap(find.byType(MobilePosterTile));
    expect((taps, holds), (1, 1));
  });

  testWidgets('a phone poster tile marks watched and favorite titles, like the desktop card',
      (tester) async {
    const sintel = MovieItem(
      imdbId: 'tt0000001',
      title: 'Sintel',
      synopsis: '',
      genres: [],
      directors: [],
      cast: [],
      sources: [],
    );
    final container = ProviderContainer();
    addTearDown(container.dispose);
    var opened = 0;
    Widget tile(String? id) => SizedBox(
          width: 126,
          height: 206,
          child: MobilePosterTile(
            title: 'Sintel',
            poster: null,
            rating: null,
            imdbId: id,
            onTap: () => opened++,
          ),
        );
    await tester.pumpWidget(
      UncontrolledProviderScope(
        container: container,
        child: MaterialApp(
          localizationsDelegates: phoenixLocalizationsDelegates,
          supportedLocales: AppLocalizations.supportedLocales,
          home: Row(children: [tile('tt0000001'), tile(null)]),
        ),
      ),
    );
    final check = find.byIcon(Icons.check_rounded);
    final eye = find.byIcon(Icons.visibility_rounded);
    final heart = find.byIcon(Icons.favorite_rounded);
    expect(find.byType(PosterStateMarks), findsNothing);

    final library = container.read(libraryProvider.notifier);
    library.toggleWatched(LibraryEntry.movie(sintel));
    await tester.pump();
    // Only the tile that knows its id shows the marks: check top-left, eye bottom-right.
    expect(check, findsOneWidget);
    expect(eye, findsOneWidget);
    expect(find.byIcon(Icons.favorite_border_rounded), findsOneWidget);

    library.toggleFavorite(LibraryEntry.movie(sintel));
    await tester.pump();
    expect(heart, findsOneWidget);
    // The marks only show the state: a tap on them opens the title.
    await tester.tap(eye);
    expect(opened, 1);
    expect(container.read(libraryProvider).isWatched('tt0000001'), isTrue);

    library
      ..toggleWatched(LibraryEntry.movie(sintel))
      ..toggleFavorite(LibraryEntry.movie(sintel));
    await tester.pump();
    expect(find.byType(PosterStateMarks), findsNothing);
    expect(check, findsNothing);
  });
}
