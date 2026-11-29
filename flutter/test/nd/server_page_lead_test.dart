// The Server page of the settings says "Your invite set this up." only for
// a computer that joined with an invite; without one it said so over "No
// server is set up."

import 'package:flutter_hbb/common/widgets/nd/nd.dart';
import 'package:flutter_hbb/desktop/pages/settings/settings_widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

void main() {
  test('without a join the page only says what it is for', () {
    useLanguage('en');
    expect(serverPageLead(''), 'Where this computer connects to.');
    expect(serverPageLead('  '), 'Where this computer connects to.');
    useLanguage('de');
    expect(serverPageLead(''), 'Wohin sich dieser Computer verbindet.');
  });

  test('after a join it names the invite', () {
    useLanguage('en');
    expect(serverPageLead('https://help.fernhill.example'),
        'Where this computer connects to. Your invite set this up.');
    useLanguage('de');
    expect(serverPageLead('https://help.fernhill.example'),
        'Wohin sich dieser Computer verbindet. Deine Einladung hat das eingerichtet.');
  });

  test('languages without a space between sentences get none', () {
    useLanguage('ja');
    expect(serverPageLead('https://help.fernhill.example'),
        '${tr('nd-set-server-lead')}${tr('nd-set-server-lead-invite')}');
    expect(serverPageLead('https://help.fernhill.example'), isNot(contains(' ')));
  });
}
