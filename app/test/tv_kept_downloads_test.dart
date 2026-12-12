import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/browse/application/library_providers.dart';
import 'package:phoenix/features/player/application/storage_space.dart';
import 'package:phoenix/ui/theme/phoenix_focus.dart';

void main() {
  tearDown(() => debugTvUiOverride = null);

  const allOn = AppSettings(keepCacheAfterPlayback: true, shareDownloads: true);

  test('computers and phones follow the switches', () {
    debugTvUiOverride = false;
    expect(downloadsNextEpisode(allOn), isTrue);
    expect(sharesDownloads(allOn), isTrue);
    expect(keepsDownloadedFiles(allOn), isTrue);
    const allOff = AppSettings(downloadNextEpisode: false);
    expect(downloadsNextEpisode(allOff), isFalse);
    expect(sharesDownloads(allOff), isFalse);
    expect(keepsDownloadedFiles(allOff), isFalse);
  });

  test('TVs never download ahead, keep or share downloads, whatever is stored', () {
    debugTvUiOverride = true;
    expect(allOn.downloadNextEpisode, isTrue, reason: 'on by default');
    expect(downloadsNextEpisode(allOn), isFalse);
    expect(sharesDownloads(allOn), isFalse);
    expect(keepsDownloadedFiles(allOn), isFalse);
  });
}
