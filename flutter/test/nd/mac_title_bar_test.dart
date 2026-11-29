// On macOS the windows with their own title bar (quick support, the
// Companion) keep the system's close, minimize and zoom buttons at the
// start of the bar. The brand used to sit under them, next to a second
// set of buttons at the end.

import 'package:flutter/foundation.dart';
import 'package:flutter/material.dart';
import 'package:flutter_hbb/common/widgets/nd/nd.dart';
import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

Widget _bar() => Align(
      alignment: Alignment.topLeft,
      child: SizedBox(
        width: 480,
        child: NdTitleBar(
          height: 36,
          brand: const Text('Brand', key: Key('brand')),
          controls: NdWindowControls(
              onMinimize: () {}, onClose: () {}, height: 36),
        ),
      ),
    );

void main() {
  testWidgets('on macOS the brand starts after the system buttons and the bar adds none',
      (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.macOS;
    await pumpScreen(tester, _bar(), size: const Size(480, 720));
    final left = tester.getTopLeft(find.byKey(const Key('brand'))).dx;
    final controls = find.byType(NdWindowControls).evaluate().length;
    debugDefaultTargetPlatformOverride = null;
    expect(left, greaterThanOrEqualTo(78));
    expect(controls, 0);
  });

  testWidgets('elsewhere the brand starts the bar and the bar has its buttons',
      (tester) async {
    debugDefaultTargetPlatformOverride = TargetPlatform.windows;
    await pumpScreen(tester, _bar(), size: const Size(480, 720));
    final left = tester.getTopLeft(find.byKey(const Key('brand'))).dx;
    final controls = find.byType(NdWindowControls).evaluate().length;
    debugDefaultTargetPlatformOverride = null;
    expect(left, 14);
    expect(controls, 1);
  });
}
