// Set up by hand had no way to take a server configuration string, so
// someone who got one from their admin typed the fields one by one. Import
// server configuration fills the fields from the clipboard; Export server
// configuration copies them as such a string. Neither saves: Save still
// checks the addresses.

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_hbb/common.dart' show ServerConfig;
import 'package:flutter_hbb/common/widgets/nd/nd.dart';
import 'package:flutter_hbb/onboarding/setup_by_hand.dart';
import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

const _key = 'OeVuKk5nlHiXp+APNn0Y3pC1Iwpwn44JGqrQCsWqmBw=';

/// The configuration an admin hands out, as the server prints it.
final _config = ServerConfig(
  idServer: 'help.fernhill.example',
  relayServer: 'relay.fernhill.example:21117',
  apiServer: 'https://help.fernhill.example',
  key: _key,
).encode();

void main() {
  String? clipboard;
  setUp(() {
    clipboard = null;
    TestDefaultBinaryMessengerBinding.instance.defaultBinaryMessenger
        .setMockMethodCallHandler(SystemChannels.platform, (call) async {
      if (call.method == 'Clipboard.getData') {
        return clipboard == null ? null : {'text': clipboard};
      }
      if (call.method == 'Clipboard.setData') {
        clipboard = (call.arguments as Map)['text'] as String?;
      }
      return null;
    });
  });

  var saved = <HandSetup>[];

  Future<void> show(WidgetTester tester,
      {HandSetup initial = const HandSetup(idServer: '', key: ''),
      bool locked = false}) async {
    useLanguage('en');
    saved = [];
    await pumpScreen(
      tester,
      Center(
        child: SetupByHandDialog(
          initial: initial,
          locked: locked,
          onSave: (s) async {
            saved.add(s);
            return const HandSetupErrors();
          },
          onCancel: () {},
        ),
      ),
      size: const Size(700, 760),
    );
  }

  String field(WidgetTester tester, String label) => tester
      .widget<NdField>(find.widgetWithText(NdField, label))
      .controller!
      .text;

  testWidgets('Import fills every field from the clipboard', (tester) async {
    await show(tester);
    clipboard = ' $_config\n';
    await tester.tap(find.text('Import server configuration'));
    await tester.pumpAndSettle();

    expect(field(tester, 'Server address'), 'help.fernhill.example');
    expect(field(tester, 'Key'), _key);
    expect(field(tester, 'Relay server'), 'relay.fernhill.example:21117');
    expect(field(tester, 'API server'), 'https://help.fernhill.example');
    expect(saved, isEmpty, reason: 'Import fills the fields, Save saves');
  });

  testWidgets('something else on the clipboard leaves the fields',
      (tester) async {
    await show(tester,
        initial: const HandSetup(idServer: 'old.example', key: ''));
    clipboard = 'not a configuration';
    await tester.tap(find.text('Import server configuration'));
    await tester.pumpAndSettle();
    expect(find.text('Invalid server configuration'), findsOneWidget);
    expect(field(tester, 'Server address'), 'old.example');

    clipboard = null;
    await tester.tap(find.text('Import server configuration'));
    await tester.pumpAndSettle();
    expect(find.text('Clipboard is empty'), findsOneWidget);
  });

  testWidgets('Export copies the fields as a configuration', (tester) async {
    await show(tester);
    expect(find.text('Export server configuration'), findsNothing,
        reason: 'nothing to copy without a server');

    await tester.enterText(
        find.descendant(
            of: find.widgetWithText(NdField, 'Server address'),
            matching: find.byType(EditableText)),
        'help.fernhill.example');
    await tester.enterText(
        find.descendant(
            of: find.widgetWithText(NdField, 'Key'),
            matching: find.byType(EditableText)),
        _key);
    await tester.pump();
    await tester.tap(find.text('Export server configuration'));
    await tester.pump();

    final copied = ServerConfig.decode(clipboard!);
    expect(copied.idServer, 'help.fernhill.example');
    expect(copied.key, _key);
    expect(find.text('Copied'), findsOneWidget);
    await tester.pump(const Duration(seconds: 2));
  });

  testWidgets('fields the server fixes take no import', (tester) async {
    await show(tester,
        initial: const HandSetup(idServer: 'fixed.example', key: ''),
        locked: true);
    final import = tester.widget<NdButton>(
        find.widgetWithText(NdButton, 'Import server configuration'));
    expect(import.onPressed, isNull);
  });
}
