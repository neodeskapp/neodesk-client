// About on a computer whose key no server has confirmed yet (a fresh
// install, no server reachable): the core has no fingerprint, and About
// showed the label Fingerprint with nothing after it.

import 'package:flutter/material.dart';
import 'package:flutter_hbb/common/widgets/nd/nd.dart';
import 'package:flutter_hbb/desktop/pages/settings/settings_widgets.dart';
import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

Widget _about(String fingerprint) => AboutView(
      facts: AboutFacts(
          version: '1.5.0',
          buildDate: '20 Nov 2026',
          id: '418205739',
          fingerprint: fingerprint),
      onViewLicence: () {},
      onSource: () {},
      onUpstream: () {},
      onCheckUpdates: () {},
    );

void main() {
  testWidgets('no fingerprint, no Fingerprint row', (tester) async {
    await pumpScreen(tester, _about(''), size: const Size(900, 700));
    expect(find.text(tr('nd-about-fingerprint')), findsNothing);
    expect(find.text(tr('nd-about-version')), findsOneWidget);
  });

  testWidgets('a confirmed key shows its fingerprint', (tester) async {
    await pumpScreen(tester, _about('8f3a 61c2 d09b 4e77'),
        size: const Size(900, 700));
    expect(find.text(tr('nd-about-fingerprint')), findsOneWidget);
    expect(find.text('8f3a 61c2 d09b 4e77'), findsOneWidget);
  });
}
