// Pair with code showed the server's English reason when it turned the
// computer away ("Device is banned"), whatever the app's language.

import 'package:flutter_hbb/desktop/pages/settings/pair_errors.dart';
import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

void main() {
  test('a refusal reads in the app language', () {
    useLanguage('de');
    final de = langTable('de');
    expect(pairErrorText('Device is banned'), de['nd-refused-banned']);
    expect(pairErrorText('Device has been removed'), de['nd-refused-removed']);
    expect(pairErrorText('Device enrollment was rejected'),
        de['nd-refused-rejected']);
    expect(pairErrorText('Device is banned'), isNot('Device is banned'));
  });

  test("the core's own messages keep their translation", () {
    useLanguage('de');
    expect(pairErrorText('The code is wrong or has expired.'),
        langTable('de')['The code is wrong or has expired.']);
    expect(pairErrorText(''), langTable('de')['Failed']);
    expect(pairErrorText('Something new'), 'Something new');
  });
}
