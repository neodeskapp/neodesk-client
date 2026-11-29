import 'package:flutter_hbb/onboarding/docs_server.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  test('the docs domain and its subdomains match, however they are typed', () {
    for (final s in [
      'fernhill-it.de',
      'desk.fernhill-it.de',
      'DESK.Fernhill-IT.de',
      '  desk.fernhill-it.de  ',
      'desk.fernhill-it.de.',
      'desk.fernhill-it.de:3375',
      'desk.fernhill-it.de.:21116',
      'https://desk.fernhill-it.de',
      'https://desk.fernhill-it.de/',
      'http://desk.fernhill-it.de:3375/settings',
      'HTTPS://DESK.FERNHILL-IT.DE:3375',
      'https://desk.fernhill-it.de/join/K7Q4-M2XD',
      'https://desk.fernhill-it.de/s/K7Q4M2XD',
      'https://desk.fernhill-it.de?x=1',
      'https://admin@desk.fernhill-it.de',
      'neodesk://join/desk.fernhill-it.de/K7Q4-M2XD',
      'neodesk://support/desk.fernhill-it.de:3375/K7Q4M2XD',
      'a.b.fernhill-it.de',
    ]) {
      expect(isDocsExampleServer(s), isTrue, reason: s);
    }
  });

  test('hosts that only contain the docs domain do not match', () {
    for (final s in [
      '',
      '   ',
      'fernhill-it.de.example.com',
      'desk.fernhill-it.de.example.com',
      'notfernhill-it.de',
      'desk.notfernhill-it.de',
      'fernhill-it.dev',
      'fernhill-it.de-desk.com',
      'https://example.com/fernhill-it.de',
      'https://example.com/join/K7Q4-M2XD?from=desk.fernhill-it.de',
      'https://fernhill-it.de@example.com',
      'neodesk://join/desk.example.com/K7Q4-M2XD',
      'desk.neode.sk',
      '10.10.10.74:21116',
      '[2001:db8::1]:21116',
      'K7Q4-M2XD',
    ]) {
      expect(isDocsExampleServer(s), isFalse, reason: s);
    }
  });

  test('typedHostOf keeps the host and drops everything around it', () {
    expect(typedHostOf(' HTTPS://Desk.Example.com.:3375/join/X '),
        'desk.example.com');
    expect(typedHostOf('neodesk://join/desk.example.com:3375/K7Q4M2XD'),
        'desk.example.com');
    expect(typedHostOf('[2001:db8::1]:21116'), '2001:db8::1');
  });
}
