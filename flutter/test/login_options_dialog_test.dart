import 'dart:convert';

import 'package:flutter/material.dart';
import 'package:flutter_hbb/common.dart' show globalKey, translate;
import 'package:flutter_hbb/common/theme/nd_theme.dart';
import 'package:flutter_hbb/common/widgets/login.dart';
import 'package:flutter_hbb/common/widgets/nd/nd.dart';
import 'package:flutter_hbb/generated_bridge.dart';
import 'package:flutter_hbb/models/platform_model.dart';
import 'package:flutter_test/flutter_test.dart';

import 'nd/harness.dart';

class _LoginServer extends Fake implements RustdeskImpl {
  _LoginServer(this.options, this.status);

  static const api = 'https://desk.example';
  final List<String> options;
  final int status;
  final requests = <({String url, String method})>[];

  @override
  String mainGetLocalOption({required String key, dynamic hint}) => '';

  @override
  Future<String> mainGetApiServer({dynamic hint}) async => api;

  @override
  Future<void> mainHttpRequest(
      {required String url,
      required String method,
      String? body,
      required String header,
      dynamic hint}) async {
    requests.add((url: url, method: method));
  }

  @override
  Future<String?> mainGetHttpStatus(
          {required String url, dynamic hint}) async =>
      jsonEncode({
        'status_code': status,
        'body': jsonEncode(options),
        'headers': {},
      });

  @override
  Future<void> mainAccountAuthCancel({dynamic hint}) async {}
}

void main() {
  final cases = [
    (
      name: 'browser-only response hides the account form',
      options: ['common-oidc/[{"name":"NeoDesk"}]'],
      status: 200,
      password: false,
      neodesk: true,
    ),
    (
      name: 'advertising both methods keeps the account form',
      options: ['', 'common-oidc/[{"name":"NeoDesk"}]'],
      status: 200,
      password: true,
      neodesk: true,
    ),
    (
      name: 'password-only response keeps the fallback form',
      options: [''],
      status: 200,
      password: true,
      neodesk: false,
    ),
    (
      name: 'an unusable browser option keeps the fallback form',
      options: ['common-oidc/[{"name":" "}]'],
      status: 200,
      password: true,
      neodesk: false,
    ),
    (
      name: 'a failed request keeps the fallback form',
      options: <String>[],
      status: 503,
      password: true,
      neodesk: false,
    ),
  ];

  for (final scenario in cases) {
    testWidgets(scenario.name, (tester) async {
      final server = _LoginServer(scenario.options, scenario.status);
      platformFFI.setBindingForTesting(server);
      useLanguage('en');
      await tester.pumpWidget(MaterialApp(
        navigatorKey: globalKey,
        theme: NdTheme.theme(Brightness.light, desktop: true),
        home: const Scaffold(),
      ));

      final result = loginDialog();
      try {
        await tester.pumpAndSettle();
        expect(server.requests,
            [(url: '${_LoginServer.api}/api/login-options', method: 'get')]);
        expect(find.byType(NdLoginDialog), findsOneWidget);
        expect(find.byType(NdNeoDeskSignInButton),
            scenario.neodesk ? findsOneWidget : findsNothing);
        final expectedFields = scenario.password ? findsOneWidget : findsNothing;
        expect(
            find.widgetWithText(NdField, translate('Username')), expectedFields);
        expect(
            find.widgetWithText(NdField, translate('Password')), expectedFields);
        expect(find.widgetWithText(NdButton, translate('nd-sign-in')),
            expectedFields);
      } finally {
        globalKey.currentState?.pop();
        await tester.pumpAndSettle();
        await result;
      }
    });
  }
}
