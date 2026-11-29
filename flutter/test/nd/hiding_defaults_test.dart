// What Settings shows and stores for "Enable privacy mode" and "Enable
// blocking user input" (src/onboard/scam_guard.rs hiding_allowed): off by
// default on a computer no server manages, as sessions there have them, and
// the owner's tick holds.

import 'package:flutter_hbb/common/widgets/scam_warning.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('unset shows off on a computer no server manages', () {
    expect(hidingOptionShownOn('', managed: false), isFalse);
  });

  test('unset shows on on a managed computer, as before', () {
    expect(hidingOptionShownOn('', managed: true), isTrue);
  });

  test('a choice shows as it was made, the access rule\'s too', () {
    for (final managed in [false, true]) {
      expect(hidingOptionShownOn('Y', managed: managed), isTrue);
      expect(hidingOptionShownOn('N', managed: managed), isFalse);
    }
  });

  test('ticking the box stores Y, so the choice outlives the default', () {
    expect(hidingOptionValue(true), 'Y');
    expect(hidingOptionValue(false), 'N');
    expect(hidingOptionShownOn(hidingOptionValue(true), managed: false), isTrue);
  });
}
