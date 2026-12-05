import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:nsd/nsd.dart' as nsd;

import '../../../src/rust/api/cast.dart' as cast_api;
import '../../../src/rust/api/types.dart';

/// Chromecasts and DLNA TVs on the network: the Rust discovery, plus on iOS the
/// Chromecasts the system's Bonjour finds (both run at the same time).
Future<List<CastDeviceItem>> discoverCastDevicesOnNetwork() async {
  final system = discoverChromecastsWithSystemBonjour(
    const Duration(milliseconds: 2500),
  );
  List<CastDeviceItem> found;
  try {
    found = await cast_api.discoverCastDevices();
  } on Object {
    final fromSystem = await system;
    if (fromSystem.isEmpty) rethrow;
    return fromSystem;
  }
  return mergeCastDevices(found, await system);
}

/// Chromecasts found through the system's own Bonjour (iOS).
///
/// iOS lets an app send multicast (the Rust side's mDNS browse) only with an
/// entitlement Apple grants on request, which a sideloaded app can't have; the
/// system's Bonjour browse is allowed with the `NSBonjourServices` entry in
/// Info.plist. Other platforms find Chromecasts in Rust, so this returns nothing
/// there.
Future<List<CastDeviceItem>> discoverChromecastsWithSystemBonjour(
  Duration timeout,
) async {
  if (!Platform.isIOS) return const [];
  nsd.Discovery? discovery;
  try {
    discovery = await nsd.startDiscovery(
      '_googlecast._tcp',
      ipLookupType: nsd.IpLookupType.v4,
    );
    await Future<void>.delayed(timeout);
    return [
      for (final service in discovery.services)
        ?chromecastFromBonjour(
          name: service.name,
          host: service.host,
          port: service.port,
          txt: service.txt,
          addresses: service.addresses,
        ),
    ];
  } on Object {
    // Local network access denied, or no Bonjour: the Rust discovery still runs.
    return const [];
  } finally {
    if (discovery != null) {
      try {
        await nsd.stopDiscovery(discovery);
      } on Object {
        // Already stopped.
      }
    }
  }
}

/// A Chromecast from a resolved `_googlecast._tcp` service, named and identified
/// the way the Rust discovery does (TXT `fn`, `md`, `id`), so the two lists merge.
/// `null` until the service has a port and an address (or host name).
CastDeviceItem? chromecastFromBonjour({
  required String? name,
  required String? host,
  required int? port,
  required Map<String, Uint8List?>? txt,
  required List<InternetAddress>? addresses,
}) {
  if (port == null || port <= 0) return null;
  final ipv4 = addresses?.where((a) => a.type == InternetAddressType.IPv4);
  final ip = ipv4 == null || ipv4.isEmpty ? null : ipv4.first.address;
  final hostName = host?.endsWith('.') == true
      ? host!.substring(0, host.length - 1)
      : host;
  final target = ip ?? hostName;
  if (target == null || target.isEmpty) return null;
  final address = '$target:$port';
  String? field(String key) {
    final value = txt?[key];
    if (value == null || value.isEmpty) return null;
    final text = utf8.decode(value, allowMalformed: true).trim();
    return text.isEmpty ? null : text;
  }

  final id = field('id');
  return CastDeviceItem(
    id: id != null ? 'chromecast:$id' : 'chromecast:$address',
    name: field('fn') ?? name ?? 'Chromecast',
    kind: 'chromecast',
    address: address,
    model: field('md'),
  );
}

/// The devices of [first], then those of [more] that it doesn't have (same id or
/// same address).
List<CastDeviceItem> mergeCastDevices(
  List<CastDeviceItem> first,
  List<CastDeviceItem> more,
) {
  final ids = {for (final d in first) d.id};
  final addresses = {for (final d in first) d.address};
  return [
    ...first,
    for (final d in more)
      if (!ids.contains(d.id) && !addresses.contains(d.address)) d,
  ];
}
