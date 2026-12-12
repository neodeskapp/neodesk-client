import 'package:flutter/material.dart';
import 'package:flutter_hbb/common.dart';
import 'package:flutter_hbb/common/hbbs/hbbs.dart';
import 'package:flutter_hbb/common/theme/nd_theme.dart';
import 'package:flutter_hbb/common/widgets/address_book.dart';
import 'package:flutter_hbb/desktop/widgets/remote_toolbar.dart';
import 'package:flutter_hbb/generated_bridge.dart';
import 'package:flutter_hbb/models/ab_model.dart';
import 'package:flutter_hbb/models/chat_model.dart';
import 'package:flutter_hbb/models/peer_model.dart';
import 'package:flutter_hbb/models/platform_model.dart';
import 'package:flutter_test/flutter_test.dart';

class _Binding extends Fake implements RustdeskImpl {
  final stoppedCalls = <SessionID>[];

  @override
  String translate(
          {required String name, required String locale, dynamic hint}) =>
      'translated $name';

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
  Future<List<String>> mainGetSoundInputs({dynamic hint}) async => [];

  @override
  bool mainAudioSupportLoopback({dynamic hint}) => false;

  @override
  Future<String> getVoiceCallInputDevice(
          {required bool isCm, dynamic hint}) async =>
      '';

  @override
  Future<void> sessionCloseVoiceCall(
      {required SessionID sessionId, dynamic hint}) async {
    stoppedCalls.add(sessionId);
  }
}

void main() {
  final binding = _Binding();
  setUpAll(() async {
    isTest = true;
    platformFFI.setBindingForTesting(binding);
    await initGlobalFFI();
  });

  final theme = NdTheme.theme(Brightness.light, desktop: true);

  testWidgets('a duplicate address book ID shows the translated error',
      (tester) async {
    const peerId = '123456789';
    final ab = Ab(AbProfile.fromJson({}), true);
    ab.peers.add(Peer.fromJson({'id': peerId}));
    gFFI.abModel.addressbooks['personal'] = ab;
    gFFI.abModel.currentName.value = 'personal';
    final overlay = OverlayKeyState();
    gFFI.dialogManager.setOverlayState(overlay);

    await tester.pumpWidget(MaterialApp(
      theme: theme,
      home: Overlay(
        key: overlay.key,
        initialEntries: [
          OverlayEntry(builder: (_) => const Scaffold(body: AddressBook()))
        ],
      ),
    ));
    final dynamic addressBook = tester.state(find.byType(AddressBook));
    addressBook.addIdToCurrentAb();
    await tester.pumpAndSettle();
    await tester.enterText(find.byType(TextField).first, peerId);
    await tester.tap(find.text('translated OK'));
    await tester.pumpAndSettle();

    expect(find.text('translated Already exists'), findsOneWidget);
  });

  testWidgets('the translated call action ends the active voice call',
      (tester) async {
    gFFI.chatModel.voiceCallStatus.value = VoiceCallStatus.connected;
    await tester.pumpWidget(MaterialApp(
      theme: theme,
      home: Scaffold(
        body: VoiceCallMenu(id: gFFI.id, ffi: gFFI),
      ),
    ));
    await tester.tap(find.byType(SubmenuButton));
    await tester.pumpAndSettle();
    final action = find.text('translated Stop voice call');
    expect(action, findsOneWidget);
    await tester.tap(action);
    await tester.pumpAndSettle();

    expect(binding.stoppedCalls, [gFFI.sessionId]);
  });
}
