// The "Powered by NeoDesk" badge for windows that show a hoster's branding.
// The artwork is the brand's (lead/brand/powered-by-on-light.svg and
// powered-by-on-dark.svg), used unchanged, with "Powered by" as outlines.
// Whether the badge shows is BrandingModel.showsPoweredBy's call.

import 'package:flutter/material.dart';
import 'package:flutter_svg/flutter_svg.dart';
import 'package:flutter_hbb/common.dart' show translate;

import '../../theme/nd_theme.dart';
import 'nd_misc.dart';
import 'nd_pressable.dart';

/// Where the badge leads.
const kNeoDeskSiteUrl = 'https://neode.sk';

/// The full badge's height, the smallest the brand allows.
const double kNdPoweredByHeight = 48;

/// The full badge's width at [kNdPoweredByHeight] (viewBox 136.4 x 34.8).
const double kNdPoweredByWidth = kNdPoweredByHeight * 136.4 / 34.8;

/// The clear space around the full badge: the circle's radius (16 of the
/// mark's 44 units) at 48 px, rounded up. The badge keeps it above and
/// below; the places that show it keep their other content that far from
/// its sides.
const double kNdPoweredByClearSpace = 18;

enum NdPoweredByForm {
  /// The badge image, 48 px high, with its clear space.
  full,

  /// The mark with "Powered by NeoDesk" beside it, where 48 px of height
  /// isn't there.
  compact,
}

class NdPoweredBy extends StatelessWidget {
  const NdPoweredBy({
    super.key,
    required this.onOpen,
    this.form = NdPoweredByForm.full,
  });

  /// Opens [kNeoDeskSiteUrl].
  final VoidCallback onOpen;
  final NdPoweredByForm form;

  @override
  Widget build(BuildContext context) {
    final c = context.nd;
    final label = translate('Powered by NeoDesk');
    final Widget child;
    switch (form) {
      case NdPoweredByForm.full:
        // The file follows the background the badge sits on, never the
        // hoster's accent.
        child = SvgPicture.asset(
          c.isDark
              ? 'assets/nd-powered-by-dark.svg'
              : 'assets/nd-powered-by-light.svg',
          key: const ValueKey('nd-powered-by-badge'),
          height: kNdPoweredByHeight,
          width: kNdPoweredByWidth,
          excludeFromSemantics: true,
        );
        break;
      case NdPoweredByForm.compact:
        final t = context.ndText;
        child = Row(
          key: const ValueKey('nd-powered-by-text'),
          mainAxisSize: MainAxisSize.min,
          children: [
            const NdLogoMark(size: 16),
            const SizedBox(width: 6),
            Flexible(
              child: Text(label, style: t.small.copyWith(color: c.textMuted)),
            ),
          ],
        );
        break;
    }
    final link = Tooltip(
      message: label,
      excludeFromSemantics: true,
      child: NdPressable(
        onPressed: onOpen,
        label: label,
        hint: kNeoDeskSiteUrl.replaceFirst('https://', ''),
        child: child,
      ),
    );
    if (form == NdPoweredByForm.compact) return link;
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: kNdPoweredByClearSpace),
      child: link,
    );
  }
}
