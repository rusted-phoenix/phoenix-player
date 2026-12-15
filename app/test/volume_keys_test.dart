import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/player/application/volume_keys.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  final sent = <Map<Object?, Object?>>[];
  final messenger = TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger;

  setUp(() {
    sent.clear();
    VolumeBoostKeys.debugSupportedOverride = true;
    messenger.setMockMethodCallHandler(volumeKeysChannel, (call) async {
      if (call.method == 'set') sent.add(call.arguments as Map<Object?, Object?>);
      return null;
    });
  });

  tearDown(() {
    VolumeBoostKeys.debugSupportedOverride = null;
    messenger.setMockMethodCallHandler(volumeKeysChannel, null);
  });

  /// Android sends a key as it would after the system had no use for it.
  Future<void> press(String method) => messenger.handlePlatformMessage(
    volumeKeysChannel.name,
    const StandardMethodCodec().encodeMethodCall(MethodCall(method)),
    (_) {},
  );

  test('takes the keys while open, tells Android when boosted, gives them back on close', () async {
    final keys = <bool>[];
    final player = VolumeBoostKeys(keys.add)..attach();
    player.setBoosted(true);
    await press('up');
    await press('down');
    player.detach();
    expect(keys, [true, false]);
    expect(sent, [
      {'active': true, 'boosted': false},
      {'active': true, 'boosted': true},
      {'active': false, 'boosted': false},
    ]);
  });

  test('while casting the keys stay the system\'s (also volume down when boosted)', () async {
    final player = VolumeBoostKeys((_) {})..attach();
    player.setBoosted(true);
    player.setActive(false);
    expect(sent.last, {'active': false, 'boosted': true});
    player.setActive(true);
    expect(sent.last, {'active': true, 'boosted': true});
    player.detach();
  });

  test('an older player closing after the next one opened leaves the keys with the new one', () async {
    final oldKeys = <bool>[];
    final newKeys = <bool>[];
    final old = VolumeBoostKeys(oldKeys.add)..attach();
    final next = VolumeBoostKeys(newKeys.add)..attach();
    sent.clear();
    old.detach();
    old.setBoosted(true);
    expect(sent, isEmpty, reason: 'the old player no longer speaks for the keys');
    await press('up');
    expect(newKeys, [true]);
    expect(oldKeys, isEmpty);
    next.detach();
  });

  test('does nothing off Android', () {
    VolumeBoostKeys.debugSupportedOverride = false;
    VolumeBoostKeys((_) {})
      ..attach()
      ..setBoosted(true)
      ..detach();
    expect(sent, isEmpty);
  });
}
