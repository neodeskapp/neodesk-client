// On an installed computer the Server page starts locked, but Join a
// server, Set up by hand and Pair with code above the lock notice still
// changed the server without Unlock. Once the computer has a server they
// are off now until Unlock, as the Connection settings under the lock are;
// Copy key stays. Without a server ("No server is set up.") they still work
// without Unlock: a person without administrator rights pairs a fresh
// Companion or Desktop from here, as the console's pairing page says. On
// Security the Allow connections switch looked as if it took a click while
// locked; it shows off as the other locked switches do.

import 'package:flutter/material.dart';
import 'package:flutter_hbb/common.dart' show ServerConfig;
import 'package:flutter_hbb/common/widgets/nd/nd.dart';
import 'package:flutter_hbb/desktop/pages/settings/server_status.dart';
import 'package:flutter_hbb/desktop/pages/settings/settings_widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

const _key = 'OeVuKk5nlHiXp+APNn0Y3pC1Iwpwn44JGqrQCsWqmBw=';

/// The options after a join or a pairing: the ID server, the console's API
/// and the key.
const _joined = {
  'custom-rendezvous-server': 'help.fernhill.example',
  'api-server': 'https://help.fernhill.example',
  'key': _key,
};

/// The summary as the Server page builds it from the [options] it read.
Widget _summary(Map<String, dynamic> options,
    {required bool locked, VoidCallback? onPair, bool connected = false}) {
  final config = ServerConfig.fromOptions(options);
  return ServerSummary(
    connected: connected,
    server: config.idServer,
    relay: config.relayServer,
    api: config.apiServer,
    keyText: config.key,
    actions: serverSummaryActions(
      locked: locked,
      config: config,
      onJoin: () {},
      onSetUpByHand: () {},
      onPair: onPair ?? () {},
      onCopyKey: () {},
    ),
  );
}

Future<void> _show(WidgetTester tester, Map<String, dynamic> options,
    {required bool locked}) async {
  useLanguage('en');
  await pumpScreen(tester, _summary(options, locked: locked),
      size: const Size(800, 400));
}

bool _on(WidgetTester tester, String label) =>
    tester.widget<NdButton>(find.widgetWithText(NdButton, label)).onPressed !=
    null;

/// Join a server, Set up by hand and Pair with code: on or off together.
void _changesServer(WidgetTester tester, bool on) {
  for (final label in ['Join a server', 'Set up by hand', 'Pair with code']) {
    expect(_on(tester, label), on, reason: label);
  }
}

void main() {
  testWidgets('with a server a locked page changes no server', (tester) async {
    await _show(tester, _joined, locked: true);
    expect(find.text('Not connected to help.fernhill.example'), findsOneWidget);
    _changesServer(tester, false);
    expect(_on(tester, 'Copy key'), isTrue);
  });

  testWidgets('without a server a locked page still sets one up',
      (tester) async {
    await _show(tester, const {}, locked: true);
    expect(find.text('No server is set up.'), findsOneWidget);
    _changesServer(tester, true);
    expect(find.text('Copy key'), findsNothing);
  });

  // The MSI's SERVER (and KEY, API) and an install command's server end up
  // in the same option once the service starts, as a custom config's
  // default server does.
  testWidgets('a server the installer set locks the page too', (tester) async {
    await _show(tester, const {'custom-rendezvous-server': '10.0.0.5:21116'},
        locked: true);
    expect(find.text('Not connected to 10.0.0.5:21116'), findsOneWidget);
    _changesServer(tester, false);
  });

  // Set up by hand saved with empty fields: the options stay, empty. A key
  // left from before does not count as a server.
  testWidgets('a cleared server opens the buttons again', (tester) async {
    await _show(
        tester,
        const {
          'custom-rendezvous-server': '',
          'relay-server': '',
          'api-server': '',
          'key': _key,
        },
        locked: true);
    expect(find.text('No server is set up.'), findsOneWidget);
    _changesServer(tester, true);
    expect(_on(tester, 'Copy key'), isTrue);
  });

  testWidgets('after Unlock every button works', (tester) async {
    await _show(tester, _joined, locked: false);
    _changesServer(tester, true);
    expect(_on(tester, 'Copy key'), isTrue);
  });

  // The page reads the options again every second (LiveServerReading): the
  // server a pairing or join from this page sets locks the buttons without
  // leaving Settings.
  testWidgets('a pairing from the locked page locks the buttons at once',
      (tester) async {
    useLanguage('en');
    Map<String, dynamic> options = {};
    await pumpScreen(
      tester,
      LiveServerReading(
        read: () async => ServerReading(options: options, connected: false),
        builder: (context, r) => _summary(r.options,
            locked: true, onPair: () => options = Map.of(_joined)),
      ),
      size: const Size(800, 400),
    );
    await tester.pump();
    _changesServer(tester, true);

    await tester.tap(find.widgetWithText(NdButton, 'Pair with code'));
    await tester.pump(const Duration(seconds: 1));
    await tester.pump();
    expect(find.text('Not connected to help.fernhill.example'), findsOneWidget);
    _changesServer(tester, false);
    expect(_on(tester, 'Copy key'), isTrue);

    await tester.pumpWidget(const SizedBox());
  });

  test('without a key there is nothing to copy', () {
    useLanguage('en');
    final actions = serverSummaryActions(
      locked: false,
      config: ServerConfig(idServer: 'help.fernhill.example'),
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
