import 'package:flutter/material.dart';
import 'package:flutter_hbb/common/theme/nd_theme.dart';
import 'package:flutter_hbb/common/widgets/resizable_side_panel.dart';
import 'package:flutter_hbb/consts.dart';
import 'package:flutter_hbb/generated_bridge.dart';
import 'package:flutter_hbb/models/platform_model.dart';
import 'package:flutter_test/flutter_test.dart';

class _LocalOptions extends Fake implements RustdeskImpl {
  final values = <String, String>{};

  @override
  String mainGetLocalOption({required String key, dynamic hint}) =>
      values[key] ?? '';

  @override
  Future<void> mainSetLocalOption(
      {required String key, required String value, dynamic hint}) async {
    values[key] = value;
  }
}

void main() {
  testWidgets('panel width persists and leaves space for peers in a narrow row',
      (tester) async {
    final options = _LocalOptions();
    platformFFI.setBindingForTesting(options);
    const panelKey = ValueKey('panel');
    const contentKey = ValueKey('peers');
    final divider = find.byWidgetPredicate((w) =>
        w is MouseRegion && w.cursor == SystemMouseCursors.resizeLeftRight);
    double widthOf(Key key) => tester.getSize(find.byKey(key)).width;

    Future<void> mount(double width, {bool visible = true, String? option}) =>
        tester.pumpWidget(MaterialApp(
          theme: NdTheme.theme(Brightness.light, desktop: true),
          home: Center(
            child: SizedBox(
              width: width,
              height: 300,
              child: ResizableSidePanel(
                optionKey: option ?? kOptionAbTagsPanelWidth,
                defaultWidth: option == null ? 200 : 150,
                panelVisible: visible,
                panel: const SizedBox.expand(key: panelKey),
                content: const SizedBox.expand(key: contentKey),
              ),
            ),
          ),
        ));

    await mount(700);
    expect(widthOf(panelKey), 200);
    await tester.drag(divider, const Offset(140, 0));
    await tester.pumpAndSettle();
    expect(widthOf(panelKey), 300);
    expect(options.values[kOptionAbTagsPanelWidth], '300');

    await mount(420);
    expect(widthOf(panelKey), 176);
    expect(widthOf(contentKey), 232);
    await mount(700, visible: false);
    expect(widthOf(contentKey), 700);
    expect(divider, findsNothing);

    await tester.pumpWidget(const SizedBox());
    await mount(700);
    expect(widthOf(panelKey), 300);
    await tester.drag(divider, const Offset(-240, 0));
    await tester.pumpAndSettle();
    expect(widthOf(panelKey), 150);
    expect(options.values[kOptionAbTagsPanelWidth], '150');

    await tester.pumpWidget(const SizedBox());
    await mount(700, option: kOptionAccessibleDevicesPanelWidth);
    expect(widthOf(panelKey), 150);
    await tester.drag(divider, const Offset(100, 0));
    await tester.pumpAndSettle();
    expect(widthOf(panelKey), greaterThan(150));
    expect(options.values[kOptionAbTagsPanelWidth], '150');
    expect(options.values[kOptionAccessibleDevicesPanelWidth], isNotNull);
  });
}
