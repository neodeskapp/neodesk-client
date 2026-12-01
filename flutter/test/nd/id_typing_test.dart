// The ID field on Home lost digits typed quickly on Linux (231254877 at
// 12 ms a key lost digits about 4 times in 5): its formatter put the spaces
// between the groups into the text on every key, and a key typed before
// that change reached the engine went into the engine's older text, which
// the change then overwrote. The text now stays digits only and the field
// draws the groups.

import 'package:flutter/material.dart';
import 'package:flutter/services.dart';
import 'package:flutter_hbb/common/formatter/id_formatter.dart';
import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

TextEditingValue _typed(TextEditingValue v, String key) {
  final at = v.selection.isValid ? v.selection.extentOffset : v.text.length;
  return TextEditingValue(
      text: v.text.substring(0, at) + key + v.text.substring(at),
      selection: TextSelection.collapsed(offset: at + 1));
}

/// Types [keys] as the Linux engine sends them when keys come faster than
/// the field answers: each key goes into the engine's own copy of the text,
/// and a change the field made to the text reaches the engine only after
/// the next key, replacing the engine's copy. What the field ends with.
String _typeFast(TextInputFormatter formatter, String keys) {
  var engine = TextEditingValue.empty;
  var field = TextEditingValue.empty;
  TextEditingValue? onTheWay;
  for (final key in keys.split('')) {
    engine = _typed(engine, key);
    final sent = engine;
    if (onTheWay != null) engine = onTheWay;
    final formatted = formatter.formatEditUpdate(field, sent);
    onTheWay = formatted.text == sent.text ? null : formatted;
    field = formatted;
  }
  return field.text;
}

void main() {
  test('every digit typed quickly reaches the field', () {
    final f = IDTextInputFormatter();
    for (final id in ['231254877', '1234567890', '41820573', '9001']) {
      expect(trimID(_typeFast(f, id)), id);
    }
  });

  test('typing digits leaves the text as typed', () {
    final f = IDTextInputFormatter();
    const typed = TextEditingValue(
        text: '2312', selection: TextSelection.collapsed(offset: 4));
    expect(
        f.formatEditUpdate(
            const TextEditingValue(
                text: '231', selection: TextSelection.collapsed(offset: 3)),
            typed),
        typed);
  });

  test('a pasted ID loses its spaces, the caret stays after it', () {
    final f = IDTextInputFormatter();
    for (final pasted in ['231 254 877', '231 254 877']) {
      final v = f.formatEditUpdate(
          TextEditingValue.empty,
          TextEditingValue(
              text: pasted,
              selection: TextSelection.collapsed(offset: pasted.length)));
      expect(v.text, '231254877');
      expect(v.selection, const TextSelection.collapsed(offset: 9));
    }
    // An ID with letters stays as it is.
    const custom = TextEditingValue(
        text: 'office pc', selection: TextSelection.collapsed(offset: 9));
    expect(f.formatEditUpdate(TextEditingValue.empty, custom), custom);
  });

  test('the groups end after the right digits', () {
    expect(idGroupEnds('231254877'), [3, 6]);
    expect(idGroupEnds('1234567890'), [1, 4, 7]);
    expect(idGroupEnds('2312'), [1]);
    expect(idGroupEnds('231'), isEmpty);
    expect(idGroupEnds('231 254 877'), isEmpty);
    expect(idGroupEnds('office-pc'), isEmpty);
  });

  testWidgets('the field shows the digits in groups of three', (tester) async {
    final grouped = IDTextEditingController(text: '231254877');
    final plain = TextEditingController(text: '231254877');
    addTearDown(grouped.dispose);
    addTearDown(plain.dispose);
    await pumpScreen(
        tester,
        Column(mainAxisSize: MainAxisSize.min, children: [
          for (final c in [grouped, plain])
            Align(
              alignment: Alignment.centerLeft,
              child: IntrinsicWidth(
                  child: EditableText(
                      controller: c,
                      focusNode: FocusNode(),
                      style: const TextStyle(fontSize: 16),
                      cursorColor: Colors.black,
                      backgroundCursorColor: Colors.grey)),
            ),
        ]),
        size: const Size(400, 200));
    expect(grouped.text, '231254877');
    final span = grouped.buildTextSpan(
        context: tester.element(find.byType(EditableText).first),
        style: const TextStyle(fontSize: 16),
        withComposing: false);
    expect(span.toPlainText(), '231254877');
    final spaced = <String>[];
    span.visitChildren((s) {
      final ls = s.style?.letterSpacing ?? 0;
      if (ls > 0 && s is TextSpan) spaced.add(s.text!);
      return true;
    });
    expect(spaced, ['1', '4']);
    // Two gaps of about a space each make the field wider.
    final w = tester.getSize(find.byType(EditableText).first).width;
    final wPlain = tester.getSize(find.byType(EditableText).last).width;
    expect(w - wPlain, greaterThan(6));
  });
}
