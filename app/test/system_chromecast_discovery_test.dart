import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/cast/data/system_chromecast_discovery.dart';
import 'package:phoenix/src/rust/api/types.dart';

Uint8List _b(String s) => Uint8List.fromList(utf8.encode(s));

void main() {
  test(
    'a Bonjour Chromecast is named and identified like the Rust discovery',
    () {
      final device = chromecastFromBonjour(
        name: 'Chromecast-Ultra-a111',
        host: 'a111.local.',
        port: 8009,
        txt: {
          'id': _b('a111b222'),
          'fn': _b('Living Room TV'),
          'md': _b('Chromecast Ultra'),
        },
        addresses: [
          InternetAddress('fe80::1'),
          InternetAddress('192.168.1.40'),
        ],
      );
      expect(device, isNotNull);
      expect(device!.id, 'chromecast:a111b222');
      expect(device.name, 'Living Room TV');
      expect(device.kind, 'chromecast');
      expect(device.address, '192.168.1.40:8009');
      expect(device.model, 'Chromecast Ultra');
    },
  );

  test(
    'without an IPv4 address the host name is used; without a port nothing',
    () {
      final byHost = chromecastFromBonjour(
        name: 'TV',
        host: 'a111.local.',
        port: 8009,
        txt: null,
        addresses: null,
      );
      expect(byHost!.address, 'a111.local:8009');
      expect(byHost.id, 'chromecast:a111.local:8009');
      expect(byHost.name, 'TV');
      expect(
        chromecastFromBonjour(
          name: 'TV',
          host: 'a111.local.',
          port: null,
          txt: null,
          addresses: null,
        ),
        isNull,
      );
      expect(
        chromecastFromBonjour(
          name: 'TV',
          host: null,
          port: 8009,
          txt: null,
          addresses: const [],
        ),
        isNull,
      );
    },
  );

  test('merging keeps the first list and adds only new devices', () {
    const rust = [
      CastDeviceItem(
        id: 'chromecast:a1',
        name: 'TV',
        kind: 'chromecast',
        address: '192.168.1.40:8009',
      ),
      CastDeviceItem(
        id: 'dlna:uuid',
        name: 'DLNA TV',
        kind: 'dlna',
        address: 'http://192.168.1.41/ctl',
      ),
    ];
    const system = [
      CastDeviceItem(
        id: 'chromecast:a1',
        name: 'TV',
        kind: 'chromecast',
        address: '192.168.1.40:8009',
      ),
      CastDeviceItem(
        id: 'chromecast:other',
        name: 'TV',
        kind: 'chromecast',
        address: '192.168.1.40:8009',
      ),
      CastDeviceItem(
        id: 'chromecast:b2',
        name: 'Bedroom',
        kind: 'chromecast',
        address: '192.168.1.42:8009',
      ),
    ];
    final merged = mergeCastDevices(rust, system);
    expect(merged.map((d) => d.id), [
      'chromecast:a1',
      'dlna:uuid',
      'chromecast:b2',
    ]);
  });

  test('other platforms leave Chromecast discovery to Rust', () async {
    if (Platform.isIOS) return;
    expect(await discoverChromecastsWithSystemBonjour(Duration.zero), isEmpty);
  });
}
