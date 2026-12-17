import 'dart:io';

import 'package:flutter_test/flutter_test.dart';
import 'package:phoenix/features/diagnostics/application/error_report.dart';

void main() {
  final report = File('../crates/phoenix-diagnostics/src/report.rs').readAsStringSync();
  Set<String> labels(String name) {
    final table = report.split('const $name: Codes = &[').last.split('];').first;
    return RegExp(r'\(\s*"([a-z0-9_.]+)",').allMatches(table).map((m) => m[1]!).toSet();
  }

  test('every Dart operation and typed reason matches the Rust report vocabulary', () {
    expect(diagnosticOperations, labels('AREAS'));
    expect(DiagnosticFailure.values.map((f) => f.code), unorderedEquals(labels('KINDS')));
  });

  test('static Rust diagnostic and progress targets are recognized', () {
    final console = File('../crates/phoenix-diagnostics/src/console.rs').readAsStringSync();
    final targets = RegExp(r'target:\s*"(phoenix_(?:diag|progress)::[^"]+)"');
    var seen = 0;
    final roots = [
      Directory('rust/src/api'),
      for (final crate in Directory('../crates').listSync().whereType<Directory>())
        if (!crate.path.endsWith('phoenix-diagnostics') && Directory('${crate.path}/src').existsSync())
          Directory('${crate.path}/src'),
    ];
    for (final root in roots) {
      for (final file in root.listSync(recursive: true).whereType<File>()) {
        if (!file.path.endsWith('.rs')) continue;
        for (final match in targets.allMatches(file.readAsStringSync())) {
          final target = match[1]!;
          final parts = target.split('::');
          if (parts.first == 'phoenix_progress') {
            expect(console, contains('"$target"'), reason: file.path);
          } else {
            expect(parts, hasLength(3), reason: file.path);
            expect(diagnosticOperations, contains(parts[1]), reason: file.path);
            expect(labels('KINDS'), contains(parts[2]), reason: file.path);
          }
          seen++;
        }
      }
    }
    expect(seen, greaterThan(0));
  });
}
