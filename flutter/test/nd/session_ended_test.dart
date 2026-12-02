// The box a session shows when the other side ends it (client.rs
// close_reason_msgbox, common.dart msgBox): an info box titled "Session
// ended" with OK, no red error. With ND_SHOTS_DIR set the test writes the
// pull request's screenshots.

import 'package:flutter/material.dart';
import 'package:flutter_hbb/common.dart';
import 'package:flutter_hbb/common/widgets/nd/nd.dart';
import 'package:flutter_hbb/consts.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fixtures.dart';
import 'harness.dart';

/// The box as msgBox builds it for [type], [title] and [text], with its OK.
Widget _box(String type, String title, String text) => Builder(
      builder: (context) => withDialog(
        context,
        mainWindow(const SizedBox.expand()),
        CustomAlertDialog(
          title: null,
          content: SelectionArea(child: msgboxContent(type, title, text)),
          actions: [dialogButton('OK', onPressed: () {})],
        ),
      ),
    );

void main() {
  forBothThemes('the other side ended the session', (tester, b) async {
    await pumpScreen(
        tester,
        _box('info-nocancel', kMsgboxTitleSessionEnded,
            'Closed manually by the peer'),
        size: mainSize,
        brightness: b);
    expect(find.text('Session ended'), findsOneWidget);
    expect(find.text('The other side closed the connection'), findsOneWidget);
    expect(find.byIcon(NdIcons.info), findsOneWidget);
    expect(find.byIcon(NdIcons.cancel), findsNothing);
    await shot(tester, 'session-ended', b);
    // The dialog asks for focus on a zero timer at each build.
    await tester.pump(Duration.zero);
  });
}
