// Settings, Security: the Unlock with PIN switch was greyed out in a custom
// build that fixes the allowed IPs, because it asked whether the IP
// whitelist was fixed. It depends on the page's lock only now (#430).

import 'package:flutter/material.dart';
import 'package:flutter_hbb/desktop/pages/desktop_setting_page.dart'
    show UnlockPinSwitch;
import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

Future<int> _clicks(WidgetTester tester,
    {required bool enabled, bool pinSet = false}) async {
  var clicks = 0;
  await pumpScreen(
      tester,
      UnlockPinSwitch(
          pinSet: pinSet, enabled: enabled, onChanged: () => clicks++),
      size: const Size(400, 100));
  await tester.tap(find.byType(Checkbox));
  // The label takes the click too
  await tester.tap(find.text('Unlock with a PIN'));
  return clicks;
}

void main() {
  testWidgets('the switch takes a click on an unlocked page', (tester) async {
    expect(await _clicks(tester, enabled: true), 2);
    expect(tester.widget<Checkbox>(find.byType(Checkbox)).value, isFalse);
  });

  testWidgets('a set PIN shows the switch on', (tester) async {
    expect(await _clicks(tester, enabled: true, pinSet: true), 2);
    expect(tester.widget<Checkbox>(find.byType(Checkbox)).value, isTrue);
  });

  testWidgets('a locked page keeps the switch as it is', (tester) async {
    expect(await _clicks(tester, enabled: false), 0);
  });
}
