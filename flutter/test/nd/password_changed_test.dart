// The box a session shows when it reconnects with the password it logged in
// with and the other computer turns it down (client.rs handle_login_error,
// dialog.dart wrongPasswordDialog): it says the password changed there, not
// that a wrong one was typed. With ND_SHOTS_DIR set the test writes the pull
// request's screenshots.

import 'package:flutter/material.dart';
import 'package:flutter_hbb/common.dart';
import 'package:flutter_hbb/common/widgets/dialog.dart';
import 'package:flutter_hbb/common/widgets/nd/nd.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fixtures.dart';
import 'harness.dart';

/// The box as wrongPasswordDialog builds it, with Cancel and Retry.
Widget _box(String title, String text) => Builder(
      builder: (context) => withDialog(
        context,
        mainWindow(const SizedBox.expand()),
        CustomAlertDialog(
          title: null,
          content: msgboxContent(
              wrongPasswordIconType('re-input-password', title), title, text),
          actions: [
            dialogButton('Cancel', onPressed: () {}, isOutline: true),
            dialogButton('Retry', onPressed: () {}),
          ],
        ),
      ),
    );

void main() {
  forBothThemes('the password changed during the drop', (tester, b) async {
    await pumpScreen(
        tester, _box('nd-password-changed-title', 'nd-password-changed-text'),
        size: mainSize, brightness: b);
    expect(find.text('Password changed'), findsOneWidget);
    expect(
        find.text('The password on the other computer changed while the '
            'connection was down. Enter the new password to connect again.'),
        findsOneWidget);
    expect(find.text('Wrong password'), findsNothing);
    // Nobody typed a wrong password: no red error icon
    expect(find.byIcon(NdIcons.info), findsOneWidget);
    expect(find.byIcon(NdIcons.cancel), findsNothing);
    await shot(tester, 'password-changed', b);
    // The dialog asks for focus on a zero timer at each build.
    await tester.pump(Duration.zero);
  });

  testWidgets('a wrong password keeps the red icon', (tester) async {
    await pumpScreen(tester,
        _box('Wrong Password', 'Do you want to enter again?'),
        size: mainSize);
    expect(find.byIcon(NdIcons.cancel), findsOneWidget);
    expect(find.byIcon(NdIcons.info), findsNothing);
    await tester.pump(Duration.zero);
  });

  testWidgets('in German', (tester) async {
    await pumpScreen(
        tester, _box('nd-password-changed-title', 'nd-password-changed-text'),
        size: mainSize, lang: 'de');
    expect(find.text('Passwort geändert'), findsOneWidget);
    expect(translationLog.english, isEmpty);
    expect(translationLog.missing, isEmpty);
    await tester.pump(Duration.zero);
  });
}
