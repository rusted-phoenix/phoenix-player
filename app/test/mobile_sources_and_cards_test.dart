import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/l10n/l10n.dart';
import 'package:phoenix/src/rust/api/types.dart';
import 'package:phoenix/ui/desktop/details_common.dart';
import 'package:phoenix/ui/mobile/mobile_home_screen.dart';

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
      MaterialApp(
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
    );
    await tester.longPress(find.byType(MobilePosterTile));
    expect((taps, holds), (0, 1));
    await tester.tap(find.byType(MobilePosterTile));
    expect((taps, holds), (1, 1));
  });
}
