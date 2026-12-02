// When the server ended the app's sign-in (a 401 for the account's token),
// the app signed out without a word; the person found out only when the
// address book stopped working (neodeskapp/neodesk#428). Now Home shows a
// notice with Sign in.

import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_hbb/desktop/pages/home/home_widgets.dart'
    show SignedOutNotice;
import 'package:flutter_hbb/models/server_sign_out.dart';
import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

void main() {
  setUpAll(loadNdFonts);

  group('ServerSignOut', () {
    late String token;
    late int signOuts;
    late ServerSignOut s;

    setUp(() {
      token = 'abc';
      signOuts = 0;
      s = ServerSignOut(
        token: () => token,
        signOut: () async {
          signOuts++;
          token = '';
        },
      );
    });

    test('a refused token signs out and says so', () async {
      await s.refused();
      expect(signOuts, 1);
      expect(s.ended.value, isTrue);
      // The address book and the groups refuse the same token as well.
      await s.refused();
      expect(s.ended.value, isTrue);
      s.clear();
      expect(s.ended.value, isFalse);
    });

    test('a refusal without a sign-in says nothing', () async {
      token = '';
      await s.refused();
      expect(signOuts, 1);
      expect(s.ended.value, isFalse);
    });
  });

  test('every 401 sign-out of the models goes through ServerSignOut', () {
    for (final f in [
      'lib/models/user_model.dart',
      'lib/models/ab_model.dart',
      'lib/models/group_model.dart',
    ]) {
      final code = File(f).readAsStringSync();
      expect(code, isNot(contains('userModel.reset(resetOther: true)')),
          reason: f);
      expect(code, contains('serverSignOut.refused()'), reason: f);
    }
  });

  for (final (lang, text, signIn) in [
    ('en', 'The server signed you out of your account.', 'Sign in'),
    ('de', 'Der Server hat dich von deinem Konto abgemeldet.', 'Anmelden'),
  ]) {
    for (final b in Brightness.values) {
      testWidgets('Home says the server signed you out ($lang, $b)',
          (tester) async {
        var signIns = 0;
        var closes = 0;
        await pumpScreen(
          tester,
          size: const Size(420, 160),
          brightness: b,
          lang: lang,
          Padding(
            padding: const EdgeInsets.all(16),
            child: SignedOutNotice(
                onSignIn: () => signIns++, onClose: () => closes++),
          ),
        );
        expect(find.text(text), findsOneWidget);
        await shot(tester, 'signed-out-notice-$lang', b);
        await tester.tap(find.text(signIn));
        expect(signIns, 1);
        await tester.tap(find.byTooltip(lang == 'en' ? 'Close' : 'Schließen'));
        expect(closes, 1);
      });
    }
  }
}
