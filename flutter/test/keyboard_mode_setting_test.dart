import 'package:flutter_hbb/common.dart';
import 'package:flutter_hbb/consts.dart';
import 'package:flutter_hbb/desktop/pages/desktop_setting_page.dart';
import 'package:flutter_hbb/generated_bridge.dart';
import 'package:flutter_hbb/models/platform_model.dart';
import 'package:flutter_hbb/models/state_model.dart';
import 'package:flutter_test/flutter_test.dart';

class _KeyboardBinding extends Fake implements RustdeskImpl {
  final writtenModes = <String>[];
  String? savedMode = kKeyLegacyMode;
  String inputSource = 'Input source 2';

  @override
  String translate(
          {required String name, required String locale, dynamic hint}) =>
      name;

  @override
  String mainGetInputSource({dynamic hint}) => inputSource;

  @override
  String mainGetLocalOption({required String key, dynamic hint}) => '';

  @override
  String getLocalFlutterOption({required String k, dynamic hint}) => '';

  @override
  bool isDisableAb({dynamic hint}) => false;

  @override
  bool isDisableAccount({dynamic hint}) => false;

  @override
  bool isDisableGroupPanel({dynamic hint}) => false;

  @override
  Future<String?> sessionGetKeyboardMode(
          {required SessionID sessionId, dynamic hint}) async =>
      savedMode;

  @override
  bool sessionIsKeyboardModeSupported(
          {required SessionID sessionId, required String mode, dynamic hint}) =>
      mode == kKeyMapMode || mode == kKeyLegacyMode || mode == 'auto';

  @override
  Future<void> sessionSetKeyboardMode(
      {required SessionID sessionId,
      required String value,
      dynamic hint}) async {
    writtenModes.add(value);
  }
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  test('keyboard defaults are offered when Input Source 1 is available', () {
    const source1 = '["Input source 1","input_source_1_tip"]';
    const source2 = '["Input source 2","input_source_2_tip"]';

    expect(supportsKeyboardModeDefault('[$source1,$source2]'), isTrue);
    expect(supportsKeyboardModeDefault('[$source1]'), isTrue);
    expect(supportsKeyboardModeDefault('[$source2]'), isFalse);
    expect(supportsKeyboardModeDefault(''), isFalse);
    expect(supportsKeyboardModeDefault('[[],null]'), isFalse);
  });

  test(
      'Input Source 2 preserves a supported peer mode and replaces an unsupported mode',
      () async {
    isTest = true;
    final binding = _KeyboardBinding();
    platformFFI.setBindingForTesting(binding);
    await initGlobalFFI();

    await gFFI.ffiModel.checkDesktopKeyboardMode();
    expect(binding.writtenModes, isEmpty);

    binding.savedMode = kKeyTranslateMode;
    await gFFI.ffiModel.checkDesktopKeyboardMode();
    expect(binding.writtenModes, [kKeyMapMode]);
  });

  test('Input Source 1 keeps an existing automatic mode', () async {
    isTest = true;
    final binding = _KeyboardBinding()
      ..inputSource = 'Input source 1'
      ..savedMode = 'auto';
    platformFFI.setBindingForTesting(binding);
    stateGlobal.getInputSource(force: true);
    await initGlobalFFI();

    await gFFI.ffiModel.checkDesktopKeyboardMode();
    expect(binding.writtenModes, isEmpty);
  });
}
