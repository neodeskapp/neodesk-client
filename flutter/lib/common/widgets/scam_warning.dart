// The scam warning (src/onboard/scam_guard.rs): scammers call people,
// pretend to be their bank, Microsoft or the police, and talk them into
// letting them onto the computer. The desktop app warns once before the
// first session nobody vouches for on a computer no server manages, and
// before the first permanent password is set. Each warning shows until the
// person said they understood it.

import 'package:flutter/material.dart';
import 'package:flutter_hbb/common.dart' show translate;
import 'package:flutter_hbb/common/widgets/nd/nd.dart';
import 'package:flutter_hbb/common/widgets/nd/nd_dialog_host.dart';
import 'package:flutter_hbb/models/platform_model.dart';

/// The local options that say the person understood a warning
/// (scam_guard.rs SESSION_SEEN and PASSWORD_SEEN).
const kScamSeenSession = 'nd-scam-warning-session';
const kScamSeenPassword = 'nd-scam-warning-password';

/// The service's option while the computer follows its organization's
/// device policy (onboard/mod.rs OPTION_ORG_MANAGED).
const kOptionOrgManaged = 'nd-org-managed';

/// Whether the connection window warns for a session: the connection said
/// it may ([eligible], scam_guard.rs), the person has not understood the
/// warning yet ([seen]), the session still runs, and the window can let it
/// in: it came in with the one-time password ([authorized]) or the window
/// offers Allow ([offersAllow]).
bool cmScamWarningDue({
  required bool eligible,
  required bool seen,
  required bool authorized,
  required bool offersAllow,
  bool disconnected = false,
}) =>
    eligible && !seen && !disconnected && (authorized || offersAllow);

/// Whether setting a permanent password warns first: not on a managed
/// computer or in quick support, not when one is set already (changing it
/// keeps working as before), and only until the person understood it.
bool scamWarningBeforePasswordDue({
  required bool managed,
  required bool quickSupport,
  required bool alreadySet,
  required bool seen,
}) =>
    !managed && !quickSupport && !alreadySet && !seen;

/// The warning: its title and text in the danger tone.
class NdScamWarning extends StatelessWidget {
  const NdScamWarning({super.key});

  @override
  Widget build(BuildContext context) => NdNotice(
        tone: NdTone.danger,
        title: tr('nd-scam-title'),
        text: tr('nd-scam-text'),
      );
}

/// The dialog before the first permanent password: Cancel, or I understand
/// to go on to the password.
class NdScamPasswordDialog extends StatelessWidget {
  const NdScamPasswordDialog(
      {super.key, required this.onCancel, required this.onUnderstood});

  final VoidCallback onCancel;
  final VoidCallback onUnderstood;

  @override
  Widget build(BuildContext context) => NdDialog(
        title: tr('nd-scam-title'),
        width: 480,
        onClose: onCancel,
        closeTooltip: translate('Close'),
        children: [Text(tr('nd-scam-text'), style: context.ndText.body)],
        actions: [
          NdButton(label: translate('Cancel'), onPressed: onCancel),
          NdButton.primary(
              label: tr('nd-scam-understood'), onPressed: onUnderstood),
        ],
      );
}

/// Before the permanent password dialog: warns when it is due and says
/// whether to go on to the password.
Future<bool> scamWarningBeforePassword() async {
  final alreadySet =
      (await bind.mainGetCommon(key: 'permanent-password-set')) == 'true';
  final due = scamWarningBeforePasswordDue(
    managed: bind.mainOnboardIsCompanion() ||
        bind.mainGetOptionSync(key: kOptionOrgManaged) == 'Y',
    quickSupport: bind.mainOnboardIsQuickSupport(),
    alreadySet: alreadySet,
    seen: bind.mainGetLocalOption(key: kScamSeenPassword) == 'Y',
  );
  if (!due) return true;
  final understood = await showNdDialog<bool>((close, _) =>
      NdScamPasswordDialog(
          onCancel: () => close(false), onUnderstood: () => close(true)));
  if (understood != true) return false;
  await bind.mainSetLocalOption(key: kScamSeenPassword, value: 'Y');
  return true;
}
