import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';
import 'package:phoenix/features/player/presentation/subtitle_preview.dart';
import 'package:phoenix/l10n/l10n.dart';

void main() {
  Widget app(Widget preview, {double width = 600}) => MaterialApp(
    localizationsDelegates: phoenixLocalizationsDelegates,
    supportedLocales: AppLocalizations.supportedLocales,
    home: Scaffold(
      body: Align(
        alignment: Alignment.topLeft,
        child: SizedBox(width: width, child: preview),
      ),
    ),
  );

  Text sample(WidgetTester tester) =>
      tester.widget<Text>(find.byKey(const ValueKey('subtitle-preview-text')));

  testWidgets('preview text follows the color, size and style settings', (tester) async {
    await tester.pumpWidget(app(const SubtitlePreview(
      hexColor: '#F5D76E',
      scalePct: 150,
      background: 'box',
      drawnByMpv: true,
    )));
    final style = sample(tester).style!;
    expect(style.color, const Color(0xFFF5D76E));
    expect(style.fontSize, 48);
    expect(style.backgroundColor, isNotNull);
    expect(find.text('Preview'), findsOneWidget);
  });

  testWidgets('desktop preview keeps mpv size relative to the picture', (tester) async {
    await tester.pumpWidget(app(const SubtitlePreview(
      hexColor: '#FFFFFF',
      scalePct: 100,
      background: 'outline',
      drawnByMpv: true,
    )));
    final text = find.byKey(const ValueKey('subtitle-preview-text'));
    // Drawn size / laid-out size = how far the player canvas is scaled down.
    final shrink = tester.getRect(text).width / tester.getSize(text).width;
    // A 600 px wide preview = a 600 px wide 16:9 player: mpv's 55 of 720
    // scaled pixels is 600 * 9 / 16 * 55 / 720 = 25.8 px.
    expect(sample(tester).style!.fontSize! * shrink, closeTo(600 * 9 / 16 * 55 / 720, 0.1));
    // The sample sits at the bottom of the preview, about 5% above its edge.
    final preview = tester.getRect(find.byType(SubtitlePreview));
    expect(preview.bottom - tester.getRect(text).bottom, closeTo(600 * 9 / 16 * 0.05, 0.5));
  });

  testWidgets('phone preview draws the text at the player real size', (tester) async {
    // A 1920x1080 logical screen: media_kit's factor is 1, so 32 px at 100%.
    tester.view.physicalSize = const Size(1920, 1080);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(app(
      const SubtitlePreview(
        hexColor: '#FFFFFF',
        scalePct: 125,
        background: 'none',
        drawnByMpv: false,
      ),
      width: 400,
    ));
    final text = sample(tester);
    expect(text.style!.fontSize, 40);
    expect(text.textScaler, const TextScaler.linear(1));
    expect(text.style!.shadows, hasLength(1));
  });
}
