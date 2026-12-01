// An ID pasted into the ID field on Home brings along what surrounded it:
// a tab from a table or spreadsheet cell, a line break from a mail, a
// direction mark from a right-to-left text. The field kept those, the
// server got "\t231254877" and the person read "This ID doesn't exist".

import 'package:flutter/services.dart';
import 'package:flutter_hbb/common/formatter/id_formatter.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('the ID loses what an ID never holds', () {
    for (final pasted in [
      '\t231 254 877',
      '231 254 877\n',
      '231 254 877\r\n',
      ' 231\u00A0254\u00A0877 ',
      '231\u202F254\u2009877',
      '\u200B231254877\uFEFF',
      '\u200F231 254 877\u200E',
      '\u2066231 254 877\u2069',
    ]) {
      expect(trimID(pasted), '231254877', reason: pasted.codeUnits.toString());
      expect(IDTextEditingController(text: pasted).id, '231254877');
    }
    // An ID of letters keeps its letters
    expect(trimID('\toffice-pc_2 '), 'office-pc_2');
  });

  // The text keeps the digits; the field draws the groups
  // (IDTextEditingController, test/nd/id_typing_test.dart).
  test('a pasted ID keeps only its digits, shown in groups', () {
    final formatted = IDTextInputFormatter().formatEditUpdate(
        TextEditingValue.empty,
        const TextEditingValue(
            text: '\t231 254 877',
            selection: TextSelection.collapsed(offset: 12)));
    expect(formatted.text, '231254877');
    expect(idGroupEnds(formatted.text), [3, 6]);
  });
}
