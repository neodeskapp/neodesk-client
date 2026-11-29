// The Android warning before screen sharing starts: it has the texts of the
// desktop warning, in every language, and none of them names RustDesk. With
// ND_SHOTS_DIR set the test writes the pull request's screenshots.

import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_hbb/common.dart' show translate;
import 'package:flutter_hbb/common/widgets/nd/nd.dart';
import 'package:flutter_hbb/common/widgets/scam_warning.dart';
import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

const _phone = Size(412, 860);

/// The entries of a language file, key to text.
Map<String, String> _entries(File file) {
  final re = RegExp(r'^\s*\("((?:[^"\\]|\\.)*)",\s*"((?:[^"\\]|\\.)*)"\),',
      multiLine: true);
  return {
    for (final m in re.allMatches(file.readAsStringSync()))
      m.group(1)!: m.group(2)!
  };
}

Widget _dialog(
        {int countdown = 0,
        bool dontShowAgain = false,
        VoidCallback? onAgree,
        ValueChanged<bool>? onDontShowAgain}) =>
    AlertDialog(
      contentPadding: EdgeInsets.zero,
      content: ScamWarningCard(
        countdown: countdown,
        dontShowAgain: dontShowAgain,
        onDontShowAgain: onDontShowAgain ?? (_) {},
        onAgree: onAgree ?? () {},
        onDecline: () {},
      ),
    );

void main() {
  final files = Directory('../src/lang')
      .listSync()
      .whereType<File>()
      .where((f) => f.path.endsWith('.rs'))
      .toList();

  test('every language has the shared warning and no RustDesk in it', () {
    expect(files.length, greaterThan(40));
    for (final file in files) {
      final name = file.uri.pathSegments.last;
      final entries = _entries(file);
      for (final old in ['scam_title', 'scam_text1', 'scam_text2']) {
        expect(entries.containsKey(old), isFalse,
            reason: '$name still has $old: the warning has one set of texts');
      }
      final scam = entries.entries.where((e) => e.key.startsWith('nd-scam-'));
      expect(scam.map((e) => e.key).toSet(),
          containsAll(['nd-scam-title', 'nd-scam-text', 'nd-scam-understood']),
          reason: name);
      for (final e in scam) {
        expect(e.value.contains('RustDesk'), isFalse,
            reason: '$name ${e.key}: ${e.value}');
        if (name != 'template.rs') {
          expect(e.value, isNotEmpty, reason: '$name ${e.key}');
        }
      }
    }
  });

  forBothThemes('the Android dialog says the desktop warning',
      (tester, b) async {
    await pumpScreen(tester, _dialog(), size: _phone, brightness: b);
    expect(find.text(tr('nd-scam-title')), findsOneWidget);
    expect(find.text(tr('nd-scam-text')), findsOneWidget);
    expect(find.text(tr('nd-scam-understood')), findsOneWidget);
    expect(find.text(translate('Decline')), findsOneWidget);
    expect(find.textContaining('RustDesk'), findsNothing);
    await shot(tester, 'android-scam-warning', b);
  });

  testWidgets('agree waits for the countdown, and the box is kept',
      (tester) async {
    var agreed = 0;
    bool? box;
    await pumpScreen(
        tester,
        _dialog(
            countdown: 12,
            onAgree: () => agreed++,
            onDontShowAgain: (v) => box = v),
        size: _phone);
    final waiting = find.text('${tr('nd-scam-understood')} (12s)');
    expect(waiting, findsOneWidget);
    await tester.tap(waiting);
    expect(agreed, 0, reason: 'locked during the countdown');
    await tester.tap(find.byType(Checkbox));
    expect(box, isTrue);

    await pumpScreen(tester, _dialog(onAgree: () => agreed++), size: _phone);
    await tester.tap(find.text(tr('nd-scam-understood')));
    expect(agreed, 1);
  });
}
