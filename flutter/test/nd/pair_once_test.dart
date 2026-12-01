// Pair with code: a code pairs once. After it worked the dialog stayed open
// with Pair active, and a second click failed with "The code is wrong or
// has expired". Now Close is the only button and Enter closes.

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_hbb/common.dart'
    show OverlayDialogManager, OverlayKeyState;
import 'package:flutter_hbb/desktop/pages/desktop_setting_page.dart'
    show showPairWithCodeDialog;
import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

void main() {
  setUp(() => useLanguage('en'));

  testWidgets('a code that paired leaves only Close', (tester) async {
    final keyState = OverlayKeyState();
    final dialogs = OverlayDialogManager()..setOverlayState(keyState);
    final pairs = <String>[];
    await pumpScreen(
        tester,
        Overlay(key: keyState.key, initialEntries: [
          OverlayEntry(builder: (_) => const Material(child: SizedBox())),
        ]),
        size: const Size(800, 500));
    showPairWithCodeDialog(
        dialogs: dialogs,
        pair: (server, code) async {
          pairs.add('$server $code');
          return pairs.length == 1
              ? {'ok': true, 'status': 'approved'}
              : {'ok': false, 'message': 'The code is wrong or has expired.'};
        });
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField).at(0), 'help.example.com');
    await tester.enterText(find.byType(TextField).at(1), '482913');
    await tester.tap(find.text('Pair'));
    await tester.pumpAndSettle();

    expect(pairs, ['help.example.com 482913']);
    expect(find.text('Paired. This computer is approved.'), findsOneWidget);
    expect(find.text('Pair'), findsNothing);
    expect(find.text('Close'), findsOneWidget);
    for (final f in tester.widgetList<TextField>(find.byType(TextField))) {
      expect(f.enabled, isFalse);
    }

    // Enter, the dialog's submit, closes instead of pairing again.
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(pairs, hasLength(1));
    expect(find.text('Paired. This computer is approved.'), findsNothing);
  });

  testWidgets('a code that failed can be corrected and paired', (tester) async {
    final keyState = OverlayKeyState();
    final dialogs = OverlayDialogManager()..setOverlayState(keyState);
    final pairs = <String>[];
    await pumpScreen(
        tester,
        Overlay(key: keyState.key, initialEntries: [
          OverlayEntry(builder: (_) => const Material(child: SizedBox())),
        ]),
        size: const Size(800, 500));
    showPairWithCodeDialog(
        dialogs: dialogs,
        pair: (server, code) async {
          pairs.add(code);
          return code == '482913'
              ? {'ok': true, 'status': 'pending'}
              : {'ok': false, 'message': 'The code is wrong or has expired.'};
        });
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField).at(0), 'help.example.com');
    await tester.enterText(find.byType(TextField).at(1), '482912');
    await tester.tap(find.text('Pair'));
    await tester.pumpAndSettle();
    expect(find.text('The code is wrong or has expired.'), findsOneWidget);
    expect(find.text('Pair'), findsOneWidget);

    await tester.enterText(find.byType(TextField).at(1), '482913');
    await tester.tap(find.text('Pair'));
    await tester.pumpAndSettle();
    expect(pairs, ['482912', '482913']);
    expect(
        find.text('Paired. This computer is waiting for approval in the '
            'console.'),
        findsOneWidget);
    expect(find.text('Pair'), findsNothing);
  });
}
