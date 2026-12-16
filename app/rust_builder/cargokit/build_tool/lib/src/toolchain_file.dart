// PHOENIX PATCH: build the app's Rust code with the version pinned in the
// repository's rust-toolchain.toml, like every other cargo command in the repo,
// instead of whichever `stable` happens to be installed.

import 'dart:io';

import 'package:path/path.dart' as path;
import 'package:toml/toml.dart';

/// The `channel` of the nearest `rust-toolchain.toml` (or legacy one-line
/// `rust-toolchain`) file in [startDir] or one of its parents, or null when
/// there is none or it names no channel.
String? pinnedToolchainChannel(String startDir) {
  var dir = path.normalize(path.absolute(startDir));
  while (true) {
    for (final name in const ['rust-toolchain.toml', 'rust-toolchain']) {
      final file = File(path.join(dir, name));
      if (file.existsSync()) {
        return toolchainChannelOf(file.readAsStringSync());
      }
    }
    final parent = path.dirname(dir);
    if (parent == dir) {
      return null;
    }
    dir = parent;
  }
}

/// The channel named by the contents of a toolchain file: the
/// `[toolchain] channel` of the TOML form, or the whole legacy one-line form.
String? toolchainChannelOf(String contents) {
  final text = contents.trim();
  if (text.isEmpty) {
    return null;
  }
  if (!text.contains('[')) {
    return text;
  }
  final toolchain = TomlDocument.parse(text).toMap()['toolchain'];
  final channel = toolchain is Map ? toolchain['channel'] : null;
  return channel is String && channel.isNotEmpty ? channel : null;
}
