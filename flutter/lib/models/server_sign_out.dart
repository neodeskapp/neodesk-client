// The server ending the app's sign-in: it refuses the account's token
// (401), the app signs out, and Home says so with Sign in until the person
// signs in again or closes the notice.

import 'package:get/get.dart';

/// Signs out when the server refused the token and remembers that it did.
/// The reads and the sign-out are passed in, so it runs without the client
/// core.
class ServerSignOut {
  ServerSignOut({required this.token, required this.signOut});

  /// The account's token as stored now, empty when nobody is signed in.
  final String Function() token;

  /// Clears the account (the token, the address book and the groups).
  final Future<void> Function() signOut;

  /// The app signed out because the server ended the sign-in.
  final RxBool ended = false.obs;

  /// The server refused the token. Only a sign-in that was there ends: a
  /// second refusal of the same token, after the sign-out, changes nothing.
  Future<void> refused() async {
    final wasSignedIn = token().isNotEmpty;
    await signOut();
    if (wasSignedIn) ended.value = true;
  }

  /// Someone signed in, signed out themselves, or closed the notice.
  void clear() => ended.value = false;
}
