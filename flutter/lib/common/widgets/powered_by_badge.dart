import 'package:flutter/widgets.dart';
import 'package:flutter_hbb/common/widgets/nd/nd.dart';
import 'package:flutter_hbb/models/branding_model.dart';
import 'package:url_launcher/url_launcher.dart';

/// The "Powered by NeoDesk" badge, linking to neode.sk, where
/// [BrandingModel.showsPoweredBy] says so; null elsewhere. Call it inside an
/// Obx so the badge follows the branding.
Widget? poweredByBadge({NdPoweredByForm form = NdPoweredByForm.full}) {
  if (!BrandingModel.current.showsPoweredBy) return null;
  return NdPoweredBy(
    form: form,
    onOpen: () => launchUrl(Uri.parse(kNeoDeskSiteUrl)),
  );
}
