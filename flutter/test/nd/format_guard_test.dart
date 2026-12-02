// Numbers, sizes, rates, percent and clock times reach people only through
// lib/common/nd_format.dart. This scans every Dart file under lib/ except
// that one and the generated bridge, and fails with file and line on:
//
// - toStringAsFixed / toStringAsPrecision: a fixed "." and no grouping,
//   whatever the region writes;
// - padLeft(2, '0'): a clock built by hand ("09:05"), not the system's;
// - a number put straight before a unit in a string: '$n%', '${x} MB',
//   '${ms}ms', '$rate kB/s'.

import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

final _rules = <String, RegExp>{
  'toStringAsFixed or toStringAsPrecision':
      RegExp(r'\.toStringAs(?:Fixed|Precision)\('),
  "padLeft(2, '0')": RegExp(r'''padLeft\(\s*2\s*,\s*['"]0['"]\s*\)'''),
  'a number typed before a unit': RegExp(
      r'''(?:\$[A-Za-z_]\w*|\$\{[^}]*\})\s?(?:%|B|KB|kB|MB|GB|TB|ms|kb|kbit/s|Mbit/s|KB/s|kB/s|MB/s)(?=['"\s)])'''),
};

const _exempt = {
  'lib/common/nd_format.dart',
};

bool _generated(String path) => RegExp(
        r'(generated_bridge.*|\.g|\.freezed|generated_plugin_registrant)\.dart$')
    .hasMatch(path);

/// The lines of [source] that break a rule, as "rule: path:line: text".
List<String> formatViolations(String path, String source) {
  final out = <String>[];
  final lines = source.split('\n');
  for (var i = 0; i < lines.length; i++) {
    final line = lines[i];
    final code = line.trimLeft();
    if (code.startsWith('//')) continue;
    for (final rule in _rules.entries) {
      if (rule.value.hasMatch(line)) {
        out.add('${rule.key}: $path:${i + 1}: ${code.trim()}');
      }
    }
  }
  return out;
}

void main() {
  test('the rules catch a number formatted by hand', () {
    expect(formatViolations('x.dart', "Text(speed.toStringAsFixed(2))"),
        hasLength(1));
    expect(
        formatViolations(
            'x.dart', "'\${d.hour}:\${d.minute.toString().padLeft(2, '0')}'"),
        hasLength(1));
    expect(formatViolations('x.dart', "label: '\$scaleValue%',"), hasLength(1));
    expect(
        formatViolations('x.dart', "Text('\${size / 1000} kB')"), hasLength(1));
    expect(formatViolations('x.dart', "'\${delay}ms'"), hasLength(1));
    expect(formatViolations('x.dart', "Text(NdFormat.bytes(size))"), isEmpty);
    expect(formatViolations('x.dart', "// was toStringAsFixed(2)"), isEmpty);
  });

  test('no file under lib/ formats a number, size, rate or clock by hand', () {
    final problems = <String>[];
    for (final f in Directory('lib').listSync(recursive: true)) {
      if (f is! File || !f.path.endsWith('.dart')) continue;
      final path = f.path.replaceAll('\\', '/');
      if (_exempt.contains(path) || _generated(path)) continue;
      problems.addAll(formatViolations(path, f.readAsStringSync()));
    }
    expect(problems, isEmpty,
        reason:
            'Use NdFormat (lib/common/nd_format.dart):\n${problems.join('\n')}');
  });
}
