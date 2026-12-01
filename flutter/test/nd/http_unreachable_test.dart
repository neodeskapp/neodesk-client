// A request the Rust side couldn't send to the server (the server is down,
// no network) comes back with status 0 and the error in the body. Every
// such answer read "The server sent an answer NeoDesk can't read", in the
// address book, the Computers tab and the sign-in, because http.Response
// takes no status below 100.

import 'package:flutter_hbb/utils/http_service.dart';
import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

void main() {
  setUp(() => useLanguage('en'));

  test('a request that did not reach the server says so', () {
    const answer = '{"body":"reqwest::Error { kind: Request, url: '
        '\\"http://127.0.0.1:21121/api/ab/personal\\", source: Connect '
        'ConnectionRefused }","headers":{},"status_code":0}';
    expect(
        () => parseRustHttpResponse(answer),
        throwsA("NeoDesk couldn't reach the server. Check your internet "
            'connection and try again.'));
  });

  test('an answer of the server is read as before', () {
    final resp = parseRustHttpResponse(
        '{"body":"{\\"data\\":\\"{}\\"}","headers":{"content-type":"application/json"},"status_code":200}');
    expect(resp.statusCode, 200);
    expect(resp.body, '{"data":"{}"}');
    expect(resp.headers['content-type'], 'application/json');
    expect(parseRustHttpResponse('{"body":"","headers":{},"status_code":401}')
        .statusCode, 401);
  });

  test('something that is not an answer is named as such', () {
    expect(() => parseRustHttpResponse('not json'),
        throwsA(startsWith('The server sent an answer NeoDesk can')));
  });

  test('German', () {
    useLanguage('de');
    expect(() => parseRustHttpResponse('{"body":"x","headers":{},"status_code":0}'),
        throwsA(langTable('de')['nd-server-error-unreachable']));
  });
}
