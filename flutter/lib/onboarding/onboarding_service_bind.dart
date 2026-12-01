// The app's onboarding service, on the generated bridge to the client core.

import '../common.dart' show gFFI;
import '../models/platform_model.dart';
import 'onboarding_service.dart';
import 'onboarding_service_ffi.dart';

class BindOnboardingNative implements OnboardingNative {
  const BindOnboardingNative();

  @override
  String state() => bind.mainOnboardState();

  @override
  bool isQuickSupport() => bind.mainOnboardIsQuickSupport();

  @override
  void redeemJoin(String text) => bind.mainOnboardRedeemJoin(text: text);

  @override
  void redeemSupport(String text) => bind.mainOnboardRedeemSupport(text: text);

  @override
  void consent(bool allow, bool clipboard, bool fileTransfer) =>
      bind.mainOnboardConsent(
          allow: allow, clipboard: clipboard, fileTransfer: fileTransfer);

  @override
  void dismissFailedJoin() => bind.mainOnboardDismissFailedJoin();

  @override
  void endSupport() => bind.mainOnboardEndSupport();

  @override
  void sendChat(String text) => bind.mainOnboardSendChat(text: text);

  @override
  void sendFeedback(String answers) =>
      bind.mainOnboardSendFeedback(answers: answers);

  @override
  void dismissSupport() =>
      bind.mainSetCommon(key: 'nd-support-dismiss', value: '');

  @override
  void installCompanion() =>
      bind.mainSetCommon(key: 'nd-companion-install', value: '');
}

/// The one onboarding service of the app. The link handler in common.dart
/// passes neodesk://join and neodesk://support links to it.
final FfiOnboardingService onboardingService =
    FfiOnboardingService(const BindOnboardingNative());

/// Makes [onboardingService] the one the screens use; main.dart calls it
/// at start.
void registerOnboardingService() {
  OnboardingService.registered = onboardingService;
  // A join to another server ends the sign-in of the old one, whose token
  // must not go to the new server.
  onboardingService.states.listen((s) {
    if (s.phase == OnboardingPhase.joined) {
      gFFI.userModel.accountServer.check();
    }
  });
}
