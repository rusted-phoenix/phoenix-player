// PHOENIX PATCH: tests for toolchain_file.dart.

import 'dart:io';

import 'package:build_tool/src/toolchain_file.dart';
import 'package:path/path.dart' as path;
import 'package:test/test.dart';

void main() {
  group('toolchainChannelOf', () {
    test('reads the channel of the TOML form', () {
      expect(
        toolchainChannelOf(
            '[toolchain]\nchannel = "1.100.0"\nprofile = "minimal"\n'),
        '1.100.0',
      );
    });

    test('reads the legacy one-line form', () {
      expect(toolchainChannelOf('1.100.0\n'), '1.100.0');
    });

    test('is null without a channel', () {
      expect(toolchainChannelOf('[toolchain]\ncomponents = ["clippy"]\n'),
          isNull);
      expect(toolchainChannelOf('  \n'), isNull);
    });
  });

  group('pinnedToolchainChannel', () {
    late Directory root;

    setUp(() => root = Directory.systemTemp.createTempSync('toolchain_file'));
    tearDown(() => root.deleteSync(recursive: true));

    test('finds the file in a parent of the crate', () {
      File(path.join(root.path, 'rust-toolchain.toml'))
          .writeAsStringSync('[toolchain]\nchannel = "1.100.0"\n');
      final crate = Directory(path.join(root.path, 'app', 'rust'))
        ..createSync(recursive: true);
      expect(pinnedToolchainChannel(crate.path), '1.100.0');
    });

    test('the nearest file wins', () {
      File(path.join(root.path, 'rust-toolchain.toml'))
          .writeAsStringSync('[toolchain]\nchannel = "1.100.0"\n');
      final crate = Directory(path.join(root.path, 'crate'))..createSync();
      File(path.join(crate.path, 'rust-toolchain'))
          .writeAsStringSync('nightly\n');
      expect(pinnedToolchainChannel(crate.path), 'nightly');
    });
  });
}
