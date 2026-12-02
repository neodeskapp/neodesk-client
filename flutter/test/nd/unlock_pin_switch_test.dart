// Settings, Security: Unlock with PIN was greyed out in a custom build that
// fixes the allowed IPs, because it asked whether the IP whitelist was
// fixed. It depends on the page's lock only now (#430). The row has Set
// PIN, or Change once a PIN is set (#419).

import 'package:flutter/material.dart';
import 'package:flutter_hbb/common/widgets/nd/nd.dart';
import 'package:flutter_hbb/desktop/pages/desktop_setting_page.dart'
    show UnlockPinRow;
import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

Future<int> _clicks(WidgetTester tester,
    {required bool enabled, bool pinSet = false}) async {
  var clicks = 0;
  useLanguage('en');
  await pumpScreen(
      tester,
      UnlockPinRow(pinSet: pinSet, enabled: enabled, onChanged: () => clicks++),
      size: const Size(600, 100));
  await tester.tap(find.byType(NdButton));
  return clicks;
}

void main() {
  testWidgets('Set PIN takes a click on an unlocked page', (tester) async {
    expect(await _clicks(tester, enabled: true), 1);
    expect(find.text('Set PIN'), findsOneWidget);
  });

  testWidgets('a set PIN offers Change', (tester) async {
    expect(await _clicks(tester, enabled: true, pinSet: true), 1);
    expect(find.text('Change'), findsOneWidget);
  });

  testWidgets('a locked page keeps the PIN as it is', (tester) async {
    expect(await _clicks(tester, enabled: false), 0);
  });
}
