/// The docs and screenshots show the sample company Fernhill IT with its
/// console at desk.fernhill-it.de. That domain answers with a joke site, not
/// a NeoDesk server, so the client stops before it connects to it and says
/// the address is only the docs' example.
const docsExampleDomain = 'fernhill-it.de';

/// The translation key of the sentence shown instead of connecting.
const docsExampleServerKey = 'nd-docs-example-server';

/// The host of a server address or invite link as people type it: with or
/// without scheme, user, port, path, query or trailing dot, in any case.
/// neodesk://join/<host>/<code> and neodesk://support/<host>/<code> give
/// the host after join or support.
String typedHostOf(String text) {
  var s = text.trim().toLowerCase();
  final scheme = s.indexOf('://');
  if (scheme >= 0) {
    final isApp = s.substring(0, scheme) == 'neodesk';
    s = s.substring(scheme + 3);
    if (isApp) {
      final slash = s.indexOf('/');
      s = slash >= 0 ? s.substring(slash + 1) : '';
    }
  }
  final end = s.indexOf(RegExp(r'[/?#\\\s]'));
  if (end >= 0) s = s.substring(0, end);
  final at = s.lastIndexOf('@');
  if (at >= 0) s = s.substring(at + 1);
  if (s.startsWith('[')) {
    final close = s.indexOf(']');
    return close > 0 ? s.substring(1, close) : s;
  }
  // One colon is a port; more is an IPv6 address without brackets.
  final colon = s.indexOf(':');
  if (colon >= 0 && colon == s.lastIndexOf(':')) s = s.substring(0, colon);
  while (s.endsWith('.')) {
    s = s.substring(0, s.length - 1);
  }
  return s;
}

/// Whether [text], a server address or an invite link, points at the docs'
/// example domain or one of its subdomains.
bool isDocsExampleServer(String text) {
  final host = typedHostOf(text);
  return host == docsExampleDomain || host.endsWith('.$docsExampleDomain');
}
