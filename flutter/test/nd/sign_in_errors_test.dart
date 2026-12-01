// The sign-in dialog and the code dialog show the server's sign-in errors
// in the app's language. The NeoDesk server words them in English
// (neodesk-server/api/client_api_handlers.go, login_auth.go and
// two_factor_required.go); they used to show as the server sent them.

import 'package:flutter_hbb/common/widgets/login.dart';
import 'package:flutter_test/flutter_test.dart';

import 'harness.dart';

/// The server's error texts of /api/login, as it sends them.
const _serverErrors = [
  'Invalid credentials',
  'Invalid verification code',
  'Invalid or expired TFA session',
  'Too many login attempts. Please try again later.',
  'This account is disabled',
  'This account uses single sign-on. Please log in with your identity provider.',
  'Password sign-in is turned off on this server. Sign in with single sign-on or a passkey in the web console (Sign in with NeoDesk in the desktop app).',
  'This account signs in with a passkey or security key. Sign in through the web console instead (Sign in with NeoDesk in the desktop app).',
  'Two-factor sign-in is required for this account. Sign in to the web console once to set it up.',
  'This account must choose a new password. Sign in to the web console once to set it.',
  'The directory server took too long to answer',
];

void main() {
  test('a wrong password reads in German in the German app', () {
    useLanguage('de');
    expect(signInErrorText('Invalid credentials'),
        'Benutzername oder Passwort ist falsch.');
    expect(signInErrorText('Invalid verification code'),
        startsWith('Der Code ist falsch.'));
  });

  test('every sign-in error of the server has a text in every checked language',
      () {
    for (final lang in checkedLanguages) {
      useLanguage(lang);
      for (final error in _serverErrors) {
        final text = signInErrorText(error);
        expect(text, isNot(error), reason: '$lang: $error');
        expect(text, isNot(startsWith('nd-')), reason: '$lang: $error');
        expect(translationLog.english, isEmpty,
            reason: '$lang lacks ${translationLog.english}');
      }
    }
  });

  test('the texts that point to the web console name its button', () {
    useLanguage('en');
    expect(
        signInErrorText(
            'This account uses single sign-on. Please log in with your identity provider.'),
        "This account can't sign in with a password here. Use Sign in with NeoDesk instead.");
  });

  test('an error the app does not know is shown as the server sent it', () {
    useLanguage('de');
    expect(signInErrorText('Something new'), 'Something new');
  });
}
