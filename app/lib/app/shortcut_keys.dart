import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';

import '../l10n/l10n.dart';

/// Keyboard shortcuts follow the platform: ⌘ (Command) on Apple systems,
/// Ctrl everywhere else, written the way each platform writes them
/// ("⌘F" vs "Ctrl+F").
///
/// [defaultTargetPlatform] decides, so tests can switch it with
/// `debugDefaultTargetPlatformOverride`.
bool get usesCommandKey =>
    defaultTargetPlatform == TargetPlatform.macOS || defaultTargetPlatform == TargetPlatform.iOS;

/// Whether the platform's shortcut modifier is held: only ⌘ on Apple systems
/// (Ctrl there moves the text cursor or switches Spaces), only Ctrl elsewhere
/// (the Windows key belongs to the system). Not Ctrl with Alt: Windows reports
/// AltGr as that, which types letters ("ś" is AltGr+S on a Polish keyboard).
bool isShortcutModifierPressed([HardwareKeyboard? keyboard]) {
  final k = keyboard ?? HardwareKeyboard.instance;
  return usesCommandKey ? k.isMetaPressed : k.isControlPressed && !k.isAltPressed;
}

/// Label of the shortcut modifier: "⌘" or the translated "Ctrl".
String shortcutModifierLabel(AppLocalizations l) => usesCommandKey ? '⌘' : l.keyCtrl;

/// Label of Shift: "⇧" on Apple systems, else the translated word.
String shiftKeyLabel(AppLocalizations l) => usesCommandKey ? '⇧' : l.keyShift;

/// [key] with the shortcut modifier as one label: "⌘F" or "Ctrl+F".
String shortcutLabel(AppLocalizations l, String key) =>
    usesCommandKey ? '⌘$key' : '${l.keyCtrl}+$key';

/// Key caps for the shortcuts dialog: [modifier] then [keys], with a "+"
/// separator except on Apple systems, where modifiers sit right before the key.
List<String> shortcutCaps(String modifier, List<String> keys) =>
    usesCommandKey ? [modifier, ...keys] : [modifier, '+', ...keys];
