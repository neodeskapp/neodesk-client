import 'package:flutter/material.dart';
import 'package:flutter/services.dart';

class IDTextEditingController extends TextEditingController {
  IDTextEditingController({String? text}) : super(text: text);

  String get id => trimID(value.text);

  set id(String newID) => text = formatID(newID);

  /// A numeric ID typed into the field stays digits only (see
  /// [IDTextInputFormatter]); the field shows it in groups of three by
  /// spacing out the last digit of each group as wide as a space.
  @override
  TextSpan buildTextSpan(
      {required BuildContext context,
      TextStyle? style,
      required bool withComposing}) {
    final ends = idGroupEnds(text);
    if (ends.isEmpty) {
      return super.buildTextSpan(
          context: context, style: style, withComposing: withComposing);
    }
    final space = (TextPainter(
            text: TextSpan(text: ' ', style: style),
            textDirection: TextDirection.ltr)
          ..layout())
        .width;
    final children = <TextSpan>[];
    var from = 0;
    for (final end in ends) {
      children
        ..add(TextSpan(text: text.substring(from, end - 1)))
        ..add(TextSpan(
            text: text.substring(end - 1, end),
            style: TextStyle(letterSpacing: space)));
      from = end;
    }
    children.add(TextSpan(text: text.substring(from)));
    return TextSpan(style: style, children: children);
  }
}

/// Where the groups of a numeric ID typed as digits end, as offsets into
/// [text]: 231254877 gives [3, 6]. Empty for a short ID, an ID with
/// letters, or a text that has its own spaces.
List<int> idGroupEnds(String text) {
  var digits = text;
  if (digits.endsWith(r'\r') || digits.endsWith(r'/r')) {
    digits = digits.substring(0, digits.length - 2);
  }
  if (digits.length <= 3 || !RegExp(r'^[0-9]+$').hasMatch(digits)) return [];
  final first = digits.length % 3 != 0 ? digits.length % 3 : 3;
  return [for (var i = first; i < digits.length; i += 3) i];
}

bool _isNumericId(String id) {
  if (id.endsWith(r'\r') || id.endsWith(r'/r')) {
    id = id.substring(0, id.length - 2);
  }
  return id.isNotEmpty && RegExp(r'^[0-9]+$').hasMatch(id);
}

/// Keeps a numeric ID as digits: separators that come with a pasted ID go,
/// and nothing is put in. The field draws the groups
/// ([IDTextEditingController.buildTextSpan]). Changing the text on every
/// key lost keys on Linux: a key typed before the field's change reached
/// the engine went into the engine's older text, and the change then
/// overwrote it.
class IDTextInputFormatter extends TextInputFormatter {
  @override
  TextEditingValue formatEditUpdate(
      TextEditingValue oldValue, TextEditingValue newValue) {
    final text = newValue.text;
    final digits = trimID(text);
    // Typed digits, or an ID with letters: as it is.
    if (digits == text || !_isNumericId(digits)) return newValue;
    int at(int offset) => offset < 0
        ? offset
        : trimID(text.substring(0, offset.clamp(0, text.length))).length;
    return TextEditingValue(
      text: digits,
      selection: TextSelection(
          baseOffset: at(newValue.selection.baseOffset),
          extentOffset: at(newValue.selection.extentOffset)),
    );
  }
}

String formatID(String id) {
  String id2 = trimID(id);
  String suffix = '';
  if (id2.endsWith(r'\r') || id2.endsWith(r'/r')) {
    suffix = id2.substring(id2.length - 2, id2.length);
    id2 = id2.substring(0, id2.length - 2);
  }
  if (int.tryParse(id2) == null) return id;
  String newID = '';
  if (id2.length <= 3) {
    newID = id2;
  } else {
    var n = id2.length;
    var a = n % 3 != 0 ? n % 3 : 3;
    newID = id2.substring(0, a);
    for (var i = a; i < n; i += 3) {
      newID += " ${id2.substring(i, i + 3)}";
    }
  }
  return newID + suffix;
}

/// The ID without the spaces between its groups, also the no-break spaces
/// of an ID copied from the app (formatNdId), and without what comes along
/// when an ID is pasted from a mail, a table or a right-to-left text: tabs,
/// line breaks, other spaces, zero-width and direction marks. An ID never
/// holds any of them.
String trimID(String id) => id.replaceAll(_notInId, '');

final _notInId =
    RegExp(r'[\s\u200B-\u200F\u202A-\u202E\u2060-\u2069\uFEFF]');
