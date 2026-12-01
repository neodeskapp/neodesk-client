// Home's macOS permission cards: input monitoring is for your own keyboard
// in sessions to other computers. Its card said it let others type on this
// Mac, and the Companion, which only takes connections, asked for it.

import 'dart:io';

import 'package:flutter_hbb/common/widgets/nd/nd.dart';
import 'package:flutter_hbb/desktop/pages/desktop_home_page.dart';
import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

MacPermission? ask({
  bool outgoingOnly = false,
  bool incomingOnly = false,
  bool screen = true,
  bool trusted = true,
  bool input = true,
}) =>
    macPermissionToAsk(
      outgoingOnly: outgoingOnly,
      incomingOnly: incomingOnly,
      screenRecording: () => screen,
      accessibility: () => trusted,
      inputMonitoring: () => input,
    );

void main() {
  test('NeoDesk Desktop asks for each missing permission in turn', () {
    expect(ask(screen: false, trusted: false, input: false),
        MacPermission.screenRecording);
    expect(ask(trusted: false, input: false), MacPermission.accessibility);
    expect(ask(input: false), MacPermission.inputMonitoring);
    expect(ask(), isNull);
  });

  test('the Companion never asks for input monitoring', () {
    expect(ask(incomingOnly: true, input: false), isNull);
    expect(ask(incomingOnly: true, screen: false, input: false),
        MacPermission.screenRecording);
    expect(ask(incomingOnly: true, trusted: false, input: false),
        MacPermission.accessibility);
  });

  test('an outgoing-only app asks for input monitoring alone', () {
    expect(ask(outgoingOnly: true, screen: false, trusted: false), isNull);
    expect(ask(outgoingOnly: true, screen: false, input: false),
        MacPermission.inputMonitoring);
  });

  test('a permission that is not needed is not even checked', () {
    var inputChecked = false;
    macPermissionToAsk(
      outgoingOnly: false,
      incomingOnly: true,
      screenRecording: () => true,
      accessibility: () => true,
      inputMonitoring: () => inputChecked = true,
    );
    expect(inputChecked, isFalse);
  });

  test('the input monitoring card says it is for your keyboard', () {
    useLanguage('en');
    final home =
        File('lib/desktop/pages/desktop_home_page.dart').readAsStringSync();
    expect(home, contains("notice(translate('config_input')"));
    expect(home, isNot(contains('nd-home-perm-input')));
    expect(tr('config_input'), contains('control another computer'));
  });
}
