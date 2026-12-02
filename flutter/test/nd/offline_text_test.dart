// The connection error for an ID the server can't reach (client.rs: the
// server answers OFFLINE for an ID no computer has): it says the ID may not
// exist. With ND_SHOTS_DIR set the test writes the pull request's
// screenshots.

import 'package:flutter/material.dart';
import 'package:flutter_hbb/common.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fixtures.dart';
import 'harness.dart';

/// The box as msgBox builds it for a connection error, with its OK.
Widget _box() => Builder(
      builder: (context) => withDialog(
        context,
        mainWindow(const SizedBox.expand()),
        CustomAlertDialog(
          title: null,
          content: SelectionArea(
              child: msgboxContent(
                  'error', 'Connection Error', 'Remote desktop is offline')),
          actions: [dialogButton('OK', onPressed: () {})],
        ),
      ),
    );

void main() {
  forBothThemes('an ID nobody has', (tester, b) async {
    await pumpScreen(tester, _box(), size: mainSize, brightness: b);
    expect(find.text('The other computer is offline or the ID doesn\'t exist'),
        findsOneWidget);
    await shot(tester, 'offline-or-unknown-id', b);
    // The dialog asks for focus on a zero timer at each build.
    await tester.pump(Duration.zero);
  });
}
