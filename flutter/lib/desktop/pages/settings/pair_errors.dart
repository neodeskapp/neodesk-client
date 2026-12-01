// What Pair with code says when it didn't work. The client core words its
// own messages in English and Settings translates them by their text; a
// server that turns the computer away adds its own English sentence
// (neodesk-server api/branding_handlers.go), which gets the app's words
// for the same refusal (nd-refused-*).

import 'package:flutter_hbb/common.dart' show translate;

/// The server's reasons for turning a paired computer away, with the key of
/// the app's sentence.
const kPairRefusals = {
  'Device is banned': 'nd-refused-banned',
  'Device has been removed': 'nd-refused-removed',
  'Device enrollment was rejected': 'nd-refused-rejected',
};

/// The sentence of the pairing dialog for the core's [message].
String pairErrorText(String message) {
  final text = message.trim();
  if (text.isEmpty) return translate('Failed');
  return translate(kPairRefusals[text] ?? text);
}
