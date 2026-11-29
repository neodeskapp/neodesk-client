// The pairing QR code on the Companion's Home carries the computer's ID. Until
// the service has reported it the ID field shows a placeholder, which is
// translated, and that placeholder must never end up in the code.

import 'package:flutter_hbb/common/widgets/nd/nd_window.dart' show tr;
import 'package:flutter_hbb/desktop/pages/home/home_widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

void main() {
  for (final lang in ['en', 'de']) {
    test('no ID for the QR code while the field shows the placeholder ($lang)',
        () {
      useLanguage(lang);
      final placeholder = tr('Generating ...');
      expect(pairingDeviceId(placeholder, placeholder), '');
      expect(pairingDeviceId(' $placeholder ', placeholder), '');
    });
  }

  test('the ID goes into the QR code once it is there', () {
    expect(pairingDeviceId(' 418205739 ', 'Generating…'), '418205739');
    expect(pairingDeviceId('', 'Generating…'), '');
  });
}
