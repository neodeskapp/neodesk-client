// The hoster's branding for the connection window, from the branding the
// client applied (BrandingModel). The window's parts take it as a CmBrand
// (cm_widgets.dart), so the screenshot tests build them without app state.

import 'package:flutter/material.dart';
import 'package:flutter_hbb/common/widgets/branding_logo.dart';
import 'package:flutter_hbb/desktop/pages/cm/cm_widgets.dart';
import 'package:flutter_hbb/models/branding_model.dart';

/// The connection window's branding now. Reads observables, so an Obx
/// around its use follows the branding.
CmBrand currentCmBrand() {
  final b = BrandingModel.current;
  final path = b.logoPath.value;
  return cmBrandOf(
    b.applied,
    logo: b.hasLogo.value && path.isNotEmpty
        ? BrandingLogoImage(
            path: path,
            cacheKey: 'branding-cm-$path-${b.logoEpoch.value}',
            maxHeight: 18,
            fit: BoxFit.contain,
            alignment: Alignment.center,
          )
        : null,
  );
}
