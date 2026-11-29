// The hoster's square icon from the server's branding: when the windows
// may use it, how it is read back after a restart, and which picture the
// square places show (the icon, else the logo).

import 'dart:io';

import 'package:flutter/services.dart';
import 'package:flutter_hbb/common/widgets/branding_logo.dart';
import 'package:flutter_hbb/consts.dart';
import 'package:flutter_hbb/models/branding_model.dart';
import 'package:flutter_hbb/onboarding/onboarding_service.dart';
import 'package:flutter_hbb/onboarding/quick_support_app.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:get/get.dart';

import 'fixtures.dart';
import 'harness.dart';

/// The options the client core keeps after custom branding with an icon.
Map<String, String> _stored({String mode = 'custom', String? icon}) => {
      kOptionBrandingSource: kBrandingSourceServer,
      kOptionBrandingRevision: '1764400000000',
      kOptionBrandingMode: mode,
      kOptionBrandingPoweredBy: 'Y',
      kOptionBrandingCompanyName: fernCompany,
      kOptionBrandingAccentColor: fernAccent,
      kOptionBrandingIconPath: icon ?? fernIconPath,
    };

BrandingModel _model(Map<String, String> options) =>
    BrandingModel(readOption: (key) => options[key] ?? '');

void main() {
  late Directory tmp;
  setUpAll(() => tmp = Directory.systemTemp.createTempSync('nd-icon'));
  tearDownAll(() => tmp.deleteSync(recursive: true));

  String file(String name, List<int> bytes) {
    final f = File('${tmp.path}/$name')..writeAsBytesSync(bytes);
    return f.path;
  }

  group('usableBrandingIcon', () {
    String? usable(String path,
            {String source = 'server', String mode = 'custom'}) =>
        usableBrandingIcon(source: source, mode: mode, path: path);

    test('a stored PNG from custom branding is used', () {
      expect(usable(fernIconPath), fernIconPath);
      // A server without modes never sends an icon, but one stored is kept
      expect(usable(fernIconPath, mode: ''), fernIconPath);
    });

    test('NeoDesk mode and branding not from the server drop it', () {
      expect(usable(fernIconPath, mode: 'neodesk'), isNull);
      expect(usable(fernIconPath, mode: 'NeoDesk'), isNull);
      expect(usable(fernIconPath, source: ''), isNull);
    });

    test('a file that is gone, not a PNG or too big is not used', () {
      expect(usable(''), isNull);
      expect(usable('${tmp.path}/missing.png'), isNull);
      expect(
          usable(file('jpeg.png', [0xff, 0xd8, 0xff, 0xe0, 0, 0x10])), isNull);
      expect(usable(file('svg.png', '<svg/>'.codeUnits)), isNull);
      expect(usable(file('empty.png', [])), isNull);
      final png = File(fernIconPath).readAsBytesSync();
      final big = List<int>.filled(kBrandingIconMaxBytes + 1, 0)
        ..setRange(0, png.length, png);
      expect(usable(file('big.png', big)), isNull);
      expect(usable(file('ok.png', png)), isNotNull);
    });
  });

  group('the model', () {
    test('reads the icon back from the stored options after a restart', () {
      final b = _model(_stored());
      expect(b.hasIcon.value, isTrue);
      expect(b.iconPath.value, fernIconPath);
    });

    test('has no icon when none is stored, in NeoDesk mode, or for a bad file',
        () {
      for (final options in [
        _stored(icon: ''),
        _stored(mode: 'neodesk'),
        {..._stored(), kOptionBrandingSource: ''},
        _stored(icon: file('text.png', 'not a png'.codeUnits)),
      ]) {
        final b = _model(options);
        expect(b.hasIcon.value, isFalse, reason: '$options');
        expect(b.iconPath.value, '');
      }
    });

    test('drops the icon when the branding changes to NeoDesk', () {
      final options = _stored();
      final b = _model(options);
      expect(b.hasIcon.value, isTrue);
      options[kOptionBrandingMode] = 'neodesk';
      b.load();
      expect(b.hasIcon.value, isFalse);
      expect(b.iconPath.value, '');
    });
  });

  test('square places pick the icon, else the logo, else nothing', () {
    String pick({bool icon = false, bool logo = false}) => brandingSquarePath(
        hasIcon: icon,
        iconPath: icon ? 'icon.png' : '',
        hasLogo: logo,
        logoPath: logo ? 'logo.png' : '');
    expect(pick(icon: true, logo: true), 'icon.png');
    expect(pick(icon: true), 'icon.png');
    expect(pick(logo: true), 'logo.png');
    expect(pick(), '');
  });

  test('every window shows the hoster picture through brandingSquareMark', () {
    // Settings keeps the wide logo: it is the Company logo field's preview.
    const allowed = {
      'lib/common/widgets/branding_logo.dart',
      'lib/desktop/pages/desktop_setting_page.dart',
    };
    final offenders = <String>[];
    for (final e in Directory('lib').listSync(recursive: true)) {
      if (e is! File || !e.path.endsWith('.dart')) continue;
      final p = e.path.replaceAll(r'\', '/');
      if (allowed.contains(p)) continue;
      if (e.readAsStringSync().contains('BrandingLogoImage(')) offenders.add(p);
    }
    expect(offenders, isEmpty);
    // The windows with a square place for it, the session window (its own
    // process) among them
    for (final p in [
      'lib/desktop/widgets/tabbar_widget.dart',
      'lib/desktop/pages/cm/cm_branding.dart',
      'lib/companion/companion_app.dart',
      'lib/onboarding/quick_support_app.dart',
      'lib/onboarding/onboarding_flow.dart',
    ]) {
      expect(File(p).readAsStringSync(), contains('brandingSquareMark('),
          reason: p);
    }
  });

  group('the quick support window', () {
    late List<MethodCall> calls;
    setUp(() {
      calls = [];
    });

    Future<String?> shownPath(WidgetTester tester, BrandingModel b) async {
      const channel = MethodChannel('window_manager');
      tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(channel,
          (call) async {
        calls.add(call);
        return call.method.startsWith('is') ? false : null;
      });
      addTearDown(() => tester.binding.defaultBinaryMessenger
          .setMockMethodCallHandler(channel, null));
      Get.delete<BrandingModel>(force: true);
      Get.put<BrandingModel>(b, permanent: true);
      addTearDown(() => Get.delete<BrandingModel>(force: true));
      final service = FakeOnboardingService(
          const OnboardingState(
              phase: OnboardingPhase.supportWaiting,
              server: fernServer,
              company: fernCompany),
          true);
      await pumpScreen(tester, QuickSupportWindow(service: service),
          size: const Size(480, 720));
      await tester.pump();
      final images = find.byType(BrandingLogoImage);
      if (images.evaluate().isEmpty) return null;
      return tester.widget<BrandingLogoImage>(images).path;
    }

    testWidgets('shows the icon next to the company', (tester) async {
      final b = _model(_stored());
      // A logo as well: the icon wins in the square place
      b.logoPath.value = 'logo.png';
      b.hasLogo.value = true;
      expect(await shownPath(tester, b), fernIconPath);
    });

    testWidgets('shows the logo without an icon', (tester) async {
      final b = _model(_stored(icon: ''));
      b.logoPath.value = 'logo.png';
      b.hasLogo.value = true;
      expect(await shownPath(tester, b), 'logo.png');
    });

    testWidgets('shows neither in NeoDesk mode', (tester) async {
      final b = _model(_stored(mode: 'neodesk'));
      expect(await shownPath(tester, b), isNull);
    });
  });
}
