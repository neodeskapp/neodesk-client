// The Devices tab after a failed pull (L500, L507): a refused envelope keeps
// a fresh sign-in, and without the NeoDesk service the tab says so in a
// sentence instead of the raw error.

import 'package:flutter_hbb/models/group_pull.dart';
import 'package:flutter_hbb/utils/http_service.dart' show httpErrorText;
import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

void main() {
  setUp(() => useLanguage('en'));

  test('a refused envelope keeps the account signed in', () {
    expect(groupPullSignsOut(401, 'secure_envelope_rejected'), isFalse);
  });

  test('an expired token still signs out', () {
    expect(groupPullSignsOut(401, ''), isTrue);
    expect(groupPullSignsOut(401, 'Invalid token'), isTrue);
    expect(groupPullSignsOut(200, ''), isFalse);
    expect(groupPullSignsOut(503, 'neodesk_service_unavailable'), isFalse);
  });

  test('without the service the Devices tab says what to do', () {
    final text = groupPullErrorText('neodesk_service_unavailable');
    expect(
        text,
        "The NeoDesk service isn't running on this computer, so the list of "
        "computers can't load. Start the service, then click Retry.");
    expect(text, isNot(contains('neodesk_service_unavailable')));
    expect(text, isNot(contains('Failed to parse response')));
  });

  test('a refused envelope is explained, not shown raw', () {
    expect(
        groupPullErrorText('secure_envelope_rejected'),
        "The server didn't take this computer's signed request for the list "
        "of computers. You're still signed in. Click Retry in a moment.");
  });

  test('both sentences in German', () {
    useLanguage('de');
    expect(
        groupPullErrorText('neodesk_service_unavailable'),
        'Der NeoDesk-Dienst läuft auf diesem Computer nicht, darum lädt die '
        'Liste der Computer nicht. Starte den Dienst und klick dann auf Erneut '
        'versuchen.');
    expect(
        groupPullErrorText('secure_envelope_rejected'),
        'Der Server hat die signierte Anfrage dieses Computers für die '
        'Liste der Computer nicht angenommen. Du bist weiter angemeldet. Klick gleich '
        'auf Erneut versuchen.');
  });

  test('other errors keep the old banner', () {
    expect(groupPullErrorText('Admin required!'), isNull);
    expect(groupPullErrorText(''), isNull);
  });

  // The address book and Devices tabs put this after "Failed to ...: "
  // when the server sends no error text of its own.
  test('a failed request reads as a sentence, not as "HTTP 500"', () {
    expect(httpErrorText(500),
        'The server answered with error 500. Try again later.');
    expect(
        httpErrorText(0),
        "NeoDesk couldn't reach the server. Check your internet connection "
        'and try again.');
    useLanguage('de');
    expect(httpErrorText(503),
        'Der Server hat mit Fehler 503 geantwortet. Versuch es später noch einmal.');
    expect(httpErrorText(0), isNot(contains('HTTP')));
  });
}
