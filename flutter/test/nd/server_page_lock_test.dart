// On an installed computer the Server page starts locked, but Join a
// server, Set up by hand and Pair with code above the lock notice still
// changed the server without Unlock. They are off now until Unlock, as the
// Connection settings under the lock are; Copy key stays. On Security the
// Allow connections switch looked as if it took a click while locked; it
// shows off as the other locked switches do.

import 'package:flutter/material.dart';
import 'package:flutter_hbb/common/widgets/nd/nd.dart';
import 'package:flutter_hbb/desktop/pages/settings/settings_widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

Widget _summary({required bool locked}) => ServerSummary(
      connected: true,
      server: 'help.fernhill.example',
      relay: '',
      api: '',
      keyText: 'OeVuKk5nlHiXp+APNn0Y3pC1Iwpwn44JGqrQCsWqmBw=',
      actions: serverSummaryActions(
        locked: locked,
        hasKey: true,
        onJoin: () {},
        onSetUpByHand: () {},
        onPair: () {},
        onCopyKey: () {},
      ),
    );

bool _on(WidgetTester tester, String label) =>
    tester.widget<NdButton>(find.widgetWithText(NdButton, label)).onPressed !=
    null;

void main() {
  testWidgets('a locked page changes no server', (tester) async {
    useLanguage('en');
    await pumpScreen(tester, _summary(locked: true),
        size: const Size(800, 400));
    expect(_on(tester, 'Join a server'), isFalse);
    expect(_on(tester, 'Set up by hand'), isFalse);
    expect(_on(tester, 'Pair with code'), isFalse);
    expect(_on(tester, 'Copy key'), isTrue);
  });

  testWidgets('after Unlock every button works', (tester) async {
    useLanguage('en');
    await pumpScreen(tester, _summary(locked: false),
        size: const Size(800, 400));
    expect(_on(tester, 'Join a server'), isTrue);
    expect(_on(tester, 'Set up by hand'), isTrue);
    expect(_on(tester, 'Pair with code'), isTrue);
    expect(_on(tester, 'Copy key'), isTrue);
  });

  test('without a key there is nothing to copy', () {
    useLanguage('en');
    final actions = serverSummaryActions(
      locked: false,
      hasKey: false,
      onJoin: () {},
      onSetUpByHand: () {},
      onPair: () {},
      onCopyKey: () {},
    );
    expect(actions, hasLength(3));
  });

  testWidgets('Allow connections is off while Security is locked',
      (tester) async {
    useLanguage('en');
    for (final locked in [true, false]) {
      await pumpScreen(
          tester,
          AllowConnectionsRow(
              label: 'Allow connections',
              on: true,
              locked: locked,
              onChanged: (_) {}),
          size: const Size(800, 200));
      final sw = tester.widget<NdSwitch>(find.byType(NdSwitch));
      expect(sw.onChanged == null, locked, reason: 'locked: $locked');
      expect(sw.value, isTrue);
    }
  });
}
