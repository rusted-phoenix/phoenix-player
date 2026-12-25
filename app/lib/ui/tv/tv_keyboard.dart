import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/l10n.dart';
import '../theme/phoenix_focus.dart';
import '../theme/phoenix_theme.dart';
import 'tv_theme.dart';

/// How the TV keyboard was closed (Back returns `null`).
enum TvKeyboardResult {
  /// The Done / Search key.
  done,

  /// The "TV keyboard" key: the caller hands over to the TV's own keyboard.
  system,
}

/// Opens the app's own on-screen keyboard at the bottom of the screen and edits
/// [controller] with it, live.
///
/// TVs ship very different keyboards, and with some of them the remote's arrows
/// never move over the letters once a Flutter text field opened them, so the
/// TV screens type with this one. [label] and the text are shown above the keys
/// when [preview] is on (off when the field itself stays in view, as on
/// Search). [dimPage] off keeps the page behind it bright (live search results).
Future<TvKeyboardResult?> showTvKeyboard(
  BuildContext context, {
  required TextEditingController controller,
  String? label,
  bool obscureText = false,
  bool preview = true,
  bool search = false,
  bool dimPage = true,
  ValueChanged<String>? onChanged,
}) {
  return showGeneralDialog<TvKeyboardResult>(
    context: context,
    barrierDismissible: true,
    barrierLabel: context.l10n.close,
    barrierColor: dimPage ? TvColors.panelScrim : Colors.transparent,
    pageBuilder: (dialogContext, _, _) => Align(
      alignment: Alignment.bottomCenter,
      child: TvKeyboard(
        controller: controller,
        label: label,
        obscureText: obscureText,
        preview: preview,
        search: search,
        onChanged: onChanged,
        onDone: () => Navigator.of(dialogContext).pop(TvKeyboardResult.done),
        onSystemKeyboard: () => Navigator.of(dialogContext).pop(TvKeyboardResult.system),
      ),
    ),
    transitionBuilder: (context, animation, _, child) => SlideTransition(
      position: Tween(begin: const Offset(0, 0.25), end: Offset.zero).animate(
        CurvedAnimation(parent: animation, curve: Curves.easeOutCubic),
      ),
      child: FadeTransition(opacity: animation, child: child),
    ),
  );
}

/// The pages of [TvKeyboard].
enum TvKeyboardPage { letters, symbols, accents }

/// The app's own TV keyboard (see [showTvKeyboard]): four rows of characters
/// and a row of actions, all moved over with the remote. A hardware keyboard
/// (or the number keys of a remote) types into it too.
class TvKeyboard extends StatefulWidget {
  const TvKeyboard({
    super.key,
    required this.controller,
    required this.onDone,
    this.onSystemKeyboard,
    this.onChanged,
    this.label,
    this.obscureText = false,
    this.preview = true,
    this.search = false,
  });

  final TextEditingController controller;
  final VoidCallback onDone;

  /// Null hides the "TV keyboard" key.
  final VoidCallback? onSystemKeyboard;
  final ValueChanged<String>? onChanged;
  final String? label;
  final bool obscureText;
  final bool preview;

  /// The Done key reads "Search".
  final bool search;

  /// The character rows of each page, 11 keys each. Letters are QWERTY (user,
  /// 2026-12-12) with what addresses and logins need at the row ends.
  static const pages = <TvKeyboardPage, List<String>>{
    TvKeyboardPage.letters: ['1234567890@', 'qwertyuiop-', 'asdfghjkl:_', 'zxcvbnm./,?'],
    TvKeyboardPage.symbols: ['1234567890=', r'!@#$%^&*()+', r'-_/\|~`[]{}', ':;"\',.?<>€£'],
    TvKeyboardPage.accents: ['àáâäãåæçèéê', 'ëìíîïñòóôöõ', 'øœùúûüýÿß¡¿', "«»€£'-.,:;!"],
  };

  /// The row the remote starts on: the first letter row (Q), not the digits.
  static const startRow = 1;

  /// How much of the screen it covers without the preview of the text.
  static const double height = _topPadding + 5 * _keyHeight + 4 * _gap + TvMetrics.safeBottom;

  @override
  State<TvKeyboard> createState() => _TvKeyboardState();
}

class _TvKeyboardState extends State<TvKeyboard> {
  var _page = TvKeyboardPage.letters;
  bool _shift = false;

  @override
  void initState() {
    super.initState();
    widget.controller.addListener(_onText);
  }

  @override
  void dispose() {
    widget.controller.removeListener(_onText);
    super.dispose();
  }

  void _onText() {
    if (mounted) setState(() {});
  }

  void _set(String text) {
    widget.controller.value = TextEditingValue(
      text: text,
      selection: TextSelection.collapsed(offset: text.length),
    );
    widget.onChanged?.call(text);
  }

  String _shown(String char) => _shift && char != 'ß' ? char.toUpperCase() : char;

  void _type(String char) => _set(widget.controller.text + char);

  void _delete() {
    final runes = widget.controller.text.runes.toList();
    if (runes.isEmpty) return;
    _set(String.fromCharCodes(runes..removeLast()));
  }

  void _clear() {
    if (widget.controller.text.isNotEmpty) _set('');
  }

  void _showPage(TvKeyboardPage page) => setState(() => _page = _page == page ? TvKeyboardPage.letters : page);

  /// A hardware keyboard, or a remote's number keys, types here too.
  KeyEventResult _onKey(FocusNode _, KeyEvent event) {
    if (event is KeyUpEvent) return KeyEventResult.ignored;
    if (event.logicalKey == LogicalKeyboardKey.backspace) {
      _delete();
      return KeyEventResult.handled;
    }
    final char = event.character;
    if (char == null || char.isEmpty || char.codeUnitAt(0) < 0x20 || char.codeUnitAt(0) == 0x7F) {
      return KeyEventResult.ignored;
    }
    _type(char);
    return KeyEventResult.handled;
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final rows = TvKeyboard.pages[_page]!;
    return Material(
      color: PhoenixColors.bgSurface,
      elevation: 24,
      child: Focus(
        canRequestFocus: false,
        skipTraversal: true,
        onKeyEvent: _onKey,
        child: Padding(
          padding: const EdgeInsets.fromLTRB(
            TvMetrics.detailsInset,
            _topPadding,
            TvMetrics.safeRight,
            TvMetrics.safeBottom,
          ),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            crossAxisAlignment: CrossAxisAlignment.stretch,
            children: [
              if (widget.preview) ...[_preview(), const SizedBox(height: 12)],
              for (final (r, row) in rows.indexed) ...[
                Row(
                  children: [
                    for (final (i, char) in row.characters.indexed) ...[
                      if (i > 0) const SizedBox(width: _gap),
                      Expanded(
                        child: _TvKey(
                          label: _shown(char),
                          autofocus: r == TvKeyboard.startRow && i == 0,
                          onPressed: () => _type(_shown(char)),
                        ),
                      ),
                    ],
                  ],
                ),
                const SizedBox(height: _gap),
              ],
              Row(
                children: [
                  Expanded(
                    child: _TvKey(
                      icon: Icons.keyboard_capslock_rounded,
                      semanticLabel: l.tvKeyboardShift,
                      active: _shift,
                      onPressed: () => setState(() => _shift = !_shift),
                    ),
                  ),
                  const SizedBox(width: _gap),
                  Expanded(
                    child: _TvKey(
                      label: _page == TvKeyboardPage.symbols ? 'abc' : '#+=',
                      semanticLabel: _page == TvKeyboardPage.symbols ? l.tvKeyboardLetters : l.tvKeyboardSymbols,
                      onPressed: () => _showPage(TvKeyboardPage.symbols),
                    ),
                  ),
                  const SizedBox(width: _gap),
                  Expanded(
                    child: _TvKey(
                      label: _page == TvKeyboardPage.accents ? 'abc' : 'àé',
                      semanticLabel: _page == TvKeyboardPage.accents ? l.tvKeyboardLetters : l.tvKeyboardAccents,
                      onPressed: () => _showPage(TvKeyboardPage.accents),
                    ),
                  ),
                  const SizedBox(width: _gap),
                  Expanded(
                    flex: 4,
                    child: _TvKey(
                      icon: Icons.space_bar_rounded,
                      semanticLabel: l.tvKeyboardSpace,
                      onPressed: () => _type(' '),
                    ),
                  ),
                  const SizedBox(width: _gap),
                  Expanded(
                    child: _TvKey(
                      icon: Icons.backspace_outlined,
                      semanticLabel: l.tvKeyboardDelete,
                      onPressed: _delete,
                      // Holding OK on Delete clears everything.
                      onLongPressed: _clear,
                    ),
                  ),
                  const SizedBox(width: _gap),
                  Expanded(
                    child: _TvKey(
                      icon: Icons.clear_rounded,
                      semanticLabel: l.tvKeyboardClear,
                      onPressed: _clear,
                    ),
                  ),
                  const SizedBox(width: _gap),
                  if (widget.onSystemKeyboard != null) ...[
                    Expanded(
                      child: _TvKey(
                        icon: Icons.keyboard_alt_outlined,
                        semanticLabel: l.tvKeyboardSystem,
                        onPressed: widget.onSystemKeyboard,
                      ),
                    ),
                    const SizedBox(width: _gap),
                  ],
                  Expanded(
                    flex: widget.onSystemKeyboard != null ? 3 : 4,
                    child: _TvKey(
                      label: widget.search ? l.tvKeyboardSearch : l.tvKeyboardDone,
                      icon: widget.search ? Icons.search_rounded : Icons.check_rounded,
                      onPressed: widget.onDone,
                    ),
                  ),
                ],
              ),
            ],
          ),
        ),
      ),
    );
  }

  /// The label and the text typed so far, with a caret at its end.
  Widget _preview() {
    final text = widget.controller.text;
    final shown = widget.obscureText ? '•' * text.runes.length : text;
    return Row(
      children: [
        if (widget.label != null) ...[
          Flexible(
            flex: 2,
            child: Text(
              widget.label!,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body),
            ),
          ),
          const SizedBox(width: 16),
        ],
        Expanded(
          flex: 5,
          child: Container(
            height: 40,
            padding: const EdgeInsets.symmetric(horizontal: 14),
            alignment: Alignment.centerLeft,
            decoration: BoxDecoration(
              color: const Color(0x14FFFFFF),
              borderRadius: BorderRadius.circular(PhoenixRadius.md),
              border: Border.all(color: PhoenixColors.borderMedium),
            ),
            child: Row(
              children: [
                Flexible(
                  child: Text(
                    shown,
                    maxLines: 1,
                    overflow: TextOverflow.fade,
                    softWrap: false,
                    style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.lead),
                  ),
                ),
                Container(width: 2, height: 22, margin: const EdgeInsets.only(left: 2), color: PhoenixColors.accent),
              ],
            ),
          ),
        ),
      ],
    );
  }
}

const double _gap = 8;

/// Height of a key.
const double _keyHeight = 38;

/// Room above the keys.
const double _topPadding = 16;

/// One key of [TvKeyboard]: white while the remote is on it, red while it is
/// switched on (Shift).
class _TvKey extends StatefulWidget {
  const _TvKey({
    this.label,
    this.icon,
    this.semanticLabel,
    this.active = false,
    this.autofocus = false,
    required this.onPressed,
    this.onLongPressed,
  });

  final String? label;
  final IconData? icon;
  final String? semanticLabel;
  final bool active;
  final bool autofocus;
  final VoidCallback? onPressed;
  final VoidCallback? onLongPressed;

  @override
  State<_TvKey> createState() => _TvKeyState();
}

class _TvKeyState extends State<_TvKey> {
  bool _focused = false;

  @override
  Widget build(BuildContext context) {
    final Color bg;
    final Color fg;
    if (_focused) {
      bg = Colors.white;
      fg = PhoenixColors.ctaPrimaryOn;
    } else if (widget.active) {
      bg = PhoenixColors.accent;
      fg = PhoenixColors.accentOn;
    } else {
      bg = TvColors.button;
      fg = PhoenixColors.textPrimary;
    }
    final label = widget.label;
    final icon = widget.icon;
    return Semantics(
      button: true,
      toggled: widget.active ? true : null,
      label: widget.semanticLabel ?? label,
      excludeSemantics: true,
      child: GestureDetector(
        onTap: widget.onPressed,
        onLongPress: widget.onLongPressed,
        child: TvFocusable(
          ring: false,
          scrollIntoView: false,
          autofocus: widget.autofocus,
          onActivate: widget.onPressed,
          onLongActivate: widget.onLongPressed,
          onFocusChange: (f) => setState(() => _focused = f),
          child: AnimatedContainer(
            duration: const Duration(milliseconds: 90),
            height: _keyHeight,
            alignment: Alignment.center,
            decoration: BoxDecoration(color: bg, borderRadius: BorderRadius.circular(PhoenixRadius.sm)),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                if (icon != null) Icon(icon, size: 20, color: fg),
                if (icon != null && label != null) const SizedBox(width: 6),
                if (label != null)
                  Flexible(
                    child: Text(
                      label,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: TextStyle(color: fg, fontSize: PhoenixType.lead, fontWeight: FontWeight.w600),
                    ),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
  }
}
