// The hoster's branding for the connection window, from the branding the
// client applied (BrandingModel). The window's parts take it as a CmBrand
// (cm_widgets.dart), so the screenshot tests build them without app state.

import 'package:flutter_hbb/common/widgets/branding_logo.dart';
import 'package:flutter_hbb/desktop/pages/cm/cm_widgets.dart';
import 'package:flutter_hbb/models/branding_model.dart';
import 'package:flutter_hbb/models/server_model.dart' show Client;

/// The connection window's branding now, with the hoster's picture as the
/// other square places show it (the icon, else the logo), and the company
/// the service sent with the sessions (#820). Reads observables, so an Obx
/// around its use follows the branding.
CmBrand currentCmBrand() {
  final b = BrandingModel.current;
  return cmBrandOf(b.applied,
      logo: brandingSquareMark(b, cacheKeyPrefix: 'branding-cm', size: 18),
      company: cmSessionCompany(cmSessions()));
}

/// The sessions the connection window shows; its start points this at the
/// window's sessions (runConnectionManagerScreen).
Iterable<Client> Function() cmSessions = () => const [];
