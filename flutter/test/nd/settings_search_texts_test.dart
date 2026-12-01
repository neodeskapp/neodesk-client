// The settings search described Clear branding as "Set by Fernhill IT.
// Without a server you can set name, logo, contact and color here." in
// every language: Fernhill IT is the sample company of the design and the
// docs, not the company that set anybody's branding.

import 'dart:io';

import 'package:flutter_hbb/desktop/pages/settings/settings_index.dart';
import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

void main() {
  test("no search description names the design's sample company", () {
    final languages = [
      for (final f in Directory('../src/lang').listSync().whereType<File>())
        if (f.path.endsWith('.rs'))
          f.uri.pathSegments.last.replaceAll('.rs', '')
    ];
    expect(languages, contains('de'));
    final named = <String>[];
    for (final lang in languages) {
      final table = langTable(lang);
      for (final e in kSettingsIndex) {
        final text = table[e.desc] ?? '';
        if (text.contains('Fernhill')) named.add('$lang ${e.desc}: $text');
      }
    }
    expect(named, isEmpty);
  });

  for (final (lang, connected) in [('en', 'connected'), ('de', 'verbunden')]) {
    test('Privacy mode method says it is for someone connected to this '
        'computer ($lang)', () {
      final entry = kSettingsIndex
          .firstWhere((e) => e.label == 'nd-set-row-privacy-mode-method');
      expect(langTable(lang)[entry.desc], contains(connected));
    });
  }
}
