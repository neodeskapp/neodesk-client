// Set up by hand saved any text as the server's key: with a typo or half a
// copied key every session the computer started failed its handshake with
// the server's signature, and nothing said why. Save now names a key that
// can't be one under the Key field.

import 'package:flutter/material.dart';
import 'package:flutter_hbb/common.dart' show serverKeyLooksValid, translate;
import 'package:flutter_hbb/onboarding/setup_by_hand.dart';
import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

const _key = 'OeVuKk5nlHiXp+APNn0Y3pC1Iwpwn44JGqrQCsWqmBw=';

void main() {
  test('a server key is 32 bytes of standard base64', () {
    expect(serverKeyLooksValid(_key), isTrue);
    expect(serverKeyLooksValid(''), isTrue, reason: 'no key is allowed');
    expect(serverKeyLooksValid('nokey'), isFalse);
    expect(serverKeyLooksValid(_key.substring(0, 30)), isFalse,
        reason: 'half a copied key');
    expect(serverKeyLooksValid(_key.substring(0, 43)), isFalse,
        reason: 'the = left out');
    expect(serverKeyLooksValid('${_key}x'), isFalse);
    expect(serverKeyLooksValid(_key.replaceAll('+', '-')), isFalse,
        reason: 'URL-safe base64 is not what the core reads');
    expect(serverKeyLooksValid('OeVuKk5nlHiXp APNn0Y3pC1Iwpwn44JGqrQCsWqmBw='),
        isFalse);
  });

  testWidgets('the error shows under the Key field', (tester) async {
    await pumpScreen(
      tester,
      SetupByHandDialog(
        initial: const HandSetup(idServer: '', key: ''),
        onCancel: () {},
        onSave: (h) async => HandSetupErrors(
            key: serverKeyLooksValid(h.key)
                ? null
                : translate('nd-hand-key-invalid')),
      ),
      size: const Size(700, 600),
    );
    await tester.enterText(find.byType(TextField).at(0), 'help.fernhill.example');
    await tester.enterText(find.byType(TextField).at(1), 'nokey');
    await tester.tap(find.text('Save'));
    await tester.pumpAndSettle();
    expect(
        find.text(
            "That isn't a server key. A key has 44 characters and ends with =."),
        findsOneWidget);
  });
}
