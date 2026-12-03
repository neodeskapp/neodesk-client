// The confirm dialog of "Restart remote device" (dialog.dart,
// restartRemoteDeviceDialogBuilder): it says that a notification comes
// when the device is back online, and offers an email only when the app
// is signed in to the server, ticked as the operator last chose. The
// notice itself comes from src/restart_notice.rs as an event with a
// language key (restartNoticeText).

import 'dart:io';

import 'package:flutter/material.dart';
import 'package:flutter_hbb/common.dart';
import 'package:flutter_hbb/common/widgets/dialog.dart';
import 'package:flutter_hbb/common/widgets/nd/nd_controls.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fixtures.dart';
import 'harness.dart';

const _hint = 'You get a notification when their computer is back online.';
const _mail = 'Also send me an email';

/// The dialog with [signedIn] and the stored choice [mail]; what OK stores
/// goes into [stored], what the dialog closes with into [closed].
Widget _dialog({
  required bool signedIn,
  required bool mail,
  required List<bool> stored,
  required List<dynamic> closed,
}) {
  final builder = restartRemoteDeviceDialogBuilder(
    peer: 'anna@PC-17(123456789)',
    signedIn: signedIn,
    mail: mail,
    storeMail: (v) async => stored.add(v),
  );
  return StatefulBuilder(
    builder: (context, setState) => withDialog(
      context,
      mainWindow(const SizedBox.expand()),
      builder(setState, ([v]) => closed.add(v), context),
    ),
  );
}

bool _ticked(WidgetTester tester) =>
    tester.widget<NdCheckbox>(find.byType(NdCheckbox)).value;

Future<void> _tapOk(WidgetTester tester) async {
  await tester.tap(find.text(translate('OK')));
  await tester.pump();
}

void main() {
  forBothThemes('signed out: no email to offer', (tester, b) async {
    final stored = <bool>[];
    final closed = <dynamic>[];
    await pumpScreen(
        tester, _dialog(signedIn: false, mail: true, stored: stored, closed: closed),
        size: mainSize, brightness: b);
    expect(find.text(_hint), findsOneWidget);
    expect(find.text(_mail), findsNothing);
    expect(find.byType(NdCheckbox), findsNothing);
    await shot(tester, 'client-dialog-restart-signed-out', b);

    await _tapOk(tester);
    // Nothing to store: the last choice stays for the next sign-in.
    expect(stored, isEmpty);
    expect(closed, [true]);
    await tester.pump(Duration.zero);
  });

  forBothThemes('signed in: the email is offered, unticked by default',
      (tester, b) async {
    final stored = <bool>[];
    final closed = <dynamic>[];
    await pumpScreen(
        tester, _dialog(signedIn: true, mail: false, stored: stored, closed: closed),
        size: mainSize, brightness: b);
    expect(find.text(_hint), findsOneWidget);
    expect(find.text(_mail), findsOneWidget);
    expect(_ticked(tester), isFalse);
    // A screen reader hears a checkbox with its label.
    expect(
        tester.getSemantics(find.byType(NdCheckbox)),
        containsSemantics(
            label: _mail, hasCheckedState: true, isChecked: false));

    await tester.tap(find.text(_mail));
    await tester.pump();
    expect(_ticked(tester), isTrue);
    expect(tester.getSemantics(find.byType(NdCheckbox)),
        containsSemantics(label: _mail, isChecked: true));
    await shot(tester, 'client-dialog-restart-signed-in', b);

    await _tapOk(tester);
    expect(stored, [true]);
    expect(closed, [true]);
    await tester.pump(Duration.zero);
  });

  testWidgets('the stored choice is ticked and OK keeps or changes it',
      (tester) async {
    final stored = <bool>[];
    final closed = <dynamic>[];
    await pumpScreen(
        tester, _dialog(signedIn: true, mail: true, stored: stored, closed: closed),
        size: mainSize);
    expect(_ticked(tester), isTrue);
    await _tapOk(tester);
    expect(stored, [true]);

    stored.clear();
    closed.clear();
    await pumpScreen(
        tester, _dialog(signedIn: true, mail: true, stored: stored, closed: closed),
        size: mainSize);
    await tester.tap(find.text(_mail));
    await tester.pump();
    await _tapOk(tester);
    expect(stored, [false]);
    expect(closed, [true]);
    await tester.pump(Duration.zero);
  });

  testWidgets('Cancel stores nothing and restarts nothing', (tester) async {
    final stored = <bool>[];
    final closed = <dynamic>[];
    await pumpScreen(
        tester, _dialog(signedIn: true, mail: false, stored: stored, closed: closed),
        size: mainSize);
    await tester.tap(find.text(_mail));
    await tester.pump();
    await tester.tap(find.text(translate('Cancel')));
    await tester.pump();
    expect(stored, isEmpty);
    expect(closed, isNot(contains(true)));
    await tester.pump(Duration.zero);
  });

  test('the notice says which device is back, in the app\'s language', () {
    useLanguage('en');
    expect(
        restartNoticeText(
            {'name': 'nd-restart-notice', 'key': 'nd-restart-notice-back', 'device': 'PC-17 (123456789)'}),
        'PC-17 (123456789) is back online.');
    expect(
        restartNoticeText({'key': 'nd-restart-mail-no-address', 'device': ''}),
        "You won't get an email because your account has no email address.");
    useLanguage('de');
    expect(
        restartNoticeText({'key': 'nd-restart-notice-back', 'device': 'PC-17'}),
        'PC-17 ist wieder online.');
    useLanguage('en');
    // Only the notice's own keys.
    expect(restartNoticeText({'key': 'Close'}), isNull);
    expect(restartNoticeText({'activated': true}), isNull);
  });

  test('the main window shows the notice', () {
    final code = File('lib/main.dart').readAsStringSync();
    expect(code, contains('kEventNdRestartNotice, kEventNdRestartNotice'));
    expect(code, contains('restartNoticeText(evt)'));
  });
}
