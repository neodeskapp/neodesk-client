// https://github.com/rodrigobastosv/fancy_password_field
import 'package:flutter/material.dart';
import 'package:flutter_hbb/common.dart';
import 'package:flutter_hbb/common/theme/nd_theme.dart';
import 'package:flutter_hbb/common/widgets/nd/nd_window.dart' show tr;
import 'package:get/get.dart';
import 'package:password_strength/password_strength.dart';
import 'package:flutter_hbb/common/nd_format.dart';

abstract class ValidationRule {
  String get name;
  bool validate(String value);
}

class UppercaseValidationRule extends ValidationRule {
  @override
  String get name => translate('uppercase');
  @override
  bool validate(String value) {
    return value.runes.any((int rune) {
      var character = String.fromCharCode(rune);
      return character.toUpperCase() == character &&
          character.toLowerCase() != character;
    });
  }
}

class LowercaseValidationRule extends ValidationRule {
  @override
  String get name => translate('lowercase');

  @override
  bool validate(String value) {
    return value.runes.any((int rune) {
      var character = String.fromCharCode(rune);
      return character.toLowerCase() == character &&
          character.toUpperCase() != character;
    });
  }
}

class DigitValidationRule extends ValidationRule {
  @override
  String get name => translate('digit');

  @override
  bool validate(String value) {
    return value.contains(RegExp(r'[0-9]'));
  }
}

class SpecialCharacterValidationRule extends ValidationRule {
  @override
  String get name => translate('special character');

  @override
  bool validate(String value) {
    return value.contains(RegExp(r'[!@#$%^&*(),.?":{}|<>]'));
  }
}

class MinCharactersValidationRule extends ValidationRule {
  final int _numberOfCharacters;
  MinCharactersValidationRule(this._numberOfCharacters);

  @override
  String get name =>
      tr('nd-password-min-length', [NdFormat.number(_numberOfCharacters)]);

  /// Counts characters as the Rust side does, not UTF-16 units.
  @override
  bool validate(String value) {
    return value.runes.length >= _numberOfCharacters;
  }
}

/// The minimum length of the permanent password if the Rust side gives
/// none (the web build).
const kPermanentPasswordMinLengthFallback = 8;

/// The minimum length of the permanent password from the Rust side's answer
/// to "permanent-password-min-len" (PERMANENT_PASSWORD_MIN_LEN in
/// hbb_common's config).
int permanentPasswordMinLength(String fromRust) {
  final n = int.tryParse(fromRust.trim());
  return n == null || n < 1 ? kPermanentPasswordMinLengthFallback : n;
}

/// What a new permanent password has to have in the Set Password dialog.
List<ValidationRule> permanentPasswordRules(int minLength) => [
      DigitValidationRule(),
      UppercaseValidationRule(),
      LowercaseValidationRule(),
      // SpecialCharacterValidationRule(),
      MinCharactersValidationRule(minLength),
    ];

class PasswordStrengthIndicator extends StatelessWidget {
  final RxString password;
  final double weakMedium = 0.33;
  final double mediumStrong = 0.67;
  const PasswordStrengthIndicator({Key? key, required this.password})
      : super(key: key);

  @override
  Widget build(BuildContext context) {
    return Obx(() {
      var strength = estimatePasswordStrength(password.value);
      return Row(
        children: [
          Expanded(
              child: _indicator(
                  password.isEmpty ? context.nd.rule : _getColor(strength))),
          Expanded(
              child: _indicator(password.isEmpty || strength < weakMedium
                  ? context.nd.rule
                  : _getColor(strength))),
          Expanded(
              child: _indicator(password.isEmpty || strength < mediumStrong
                  ? context.nd.rule
                  : _getColor(strength))),
          Text(password.isEmpty ? '' : translate(_getLabel(strength)))
              .marginOnly(left: password.isEmpty ? 0 : 8),
        ],
      );
    });
  }

  Widget _indicator(Color color) {
    return Container(
      height: 8,
      color: color,
    );
  }

  String _getLabel(double strength) {
    if (strength < weakMedium) {
      return 'Weak';
    } else if (strength < mediumStrong) {
      return 'Medium';
    } else {
      return 'Strong';
    }
  }

  Color _getColor(double strength) {
    final c = ndColors;
    if (strength < weakMedium) {
      return c.warning;
    } else if (strength < mediumStrong) {
      return c.accent;
    } else {
      return c.success;
    }
  }
}
