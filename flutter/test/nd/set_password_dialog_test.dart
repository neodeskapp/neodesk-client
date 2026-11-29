// The Set Password dialog for the permanent password (desktop_home_page.dart,
// setPasswordDialogBuilder): it refuses a password shorter than the minimum
// the Rust side gives (PERMANENT_PASSWORD_MIN_LEN in hbb_common) and stores
// one that is long enough.

import 'package:flutter/material.dart';
import 'package:flutter_hbb/common.dart';
import 'package:flutter_hbb/common/widgets/custom_password.dart';
import 'package:flutter_hbb/desktop/pages/desktop_home_page.dart';
import 'package:flutter_test/flutter_test.dart';

import 'fixtures.dart';
import 'harness.dart';

Widget _setPasswordDialog(List<String> stored, {int minLength = 8}) {
  final builder = setPasswordDialogBuilder(
    localPasswordSet: false,
    presetPassword: false,
    minLength: minLength,
    maxLength: 128,
    setPassword: (password) async {
      stored.add(password);
      return true;
    },
  );
  return StatefulBuilder(
    builder: (context, setState) => withDialog(
      context,
      mainWindow(const SizedBox.expand()),
      builder(setState, ([_]) {}, context),
    ),
  );
}

Future<void> _submit(WidgetTester tester, String password) async {
  final fields = find.byType(TextField);
  await tester.enterText(fields.at(0), password);
  await tester.enterText(fields.at(1), password);
  await tester.pump();
  await tester.tap(find.text(translate('OK')));
  await tester.pump();
}

void main() {
  test('the minimum length comes from the Rust side', () {
    expect(permanentPasswordMinLength('8'), 8);
    expect(permanentPasswordMinLength('12'), 12);
    // The web build has no Rust side
    expect(permanentPasswordMinLength(''), kPermanentPasswordMinLengthFallback);
    expect(MinCharactersValidationRule(8).validate('Abcdef1'), isFalse);
    expect(MinCharactersValidationRule(8).validate('Abcdef12'), isTrue);
  });

  forBothThemes('set password refuses a short password', (tester, b) async {
    final stored = <String>[];
    await pumpScreen(tester, _setPasswordDialog(stored),
        size: const Size(760, 560), brightness: b);

    await _submit(tester, 'Abcde12');

    expect(stored, isEmpty);
    expect(find.text('The password needs at least 8 characters.'),
        findsOneWidget);
    expect(find.text('At least 8 characters'), findsOneWidget);
    // The error and the field labels fade in
    await tester.pump(const Duration(milliseconds: 400));
    await shot(tester, 'client-dialog-set-password-too-short', b);

    await _submit(tester, 'Abcde123');

    expect(stored, ['Abcde123']);
    expect(find.text('The password needs at least 8 characters.'),
        findsNothing);
    // The dialog asks for focus on a zero timer at each build.
    await tester.pump(Duration.zero);
  });

  testWidgets('set password follows a longer minimum from the Rust side',
      (tester) async {
    final stored = <String>[];
    await pumpScreen(tester, _setPasswordDialog(stored, minLength: 10),
        size: const Size(760, 560));

    await _submit(tester, 'Abcdef123');

    expect(stored, isEmpty);
    expect(find.text('The password needs at least 10 characters.'),
        findsOneWidget);

    await _submit(tester, 'Abcdef1234');

    expect(stored, ['Abcdef1234']);
    await tester.pump(Duration.zero);
  });
}
