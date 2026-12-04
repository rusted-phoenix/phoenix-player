import 'dart:async';

import 'package:flutter/services.dart';
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../l10n/l10n.dart';
import '../desktop/desktop_browse_screen.dart' show DesktopSearchScreen;
import '../theme/phoenix_focus.dart';
import '../theme/phoenix_theme.dart';
import 'tv_theme.dart';

/// Android TV search: a search field at the top over the movies + series
/// results of the desktop search page.
///
/// The remote moves over the field like any button; OK starts typing with the
/// TV's own keyboard. The keyboard keeps the remote while it is up; once it is
/// closed (search key, Done or Back) the focus is on the field again, so Down
/// goes to the results (see [tvTypingKeyEvent]).
class TvSearchScreen extends StatefulWidget {
  const TvSearchScreen({super.key, required this.query});

  final String query;

  @override
  State<TvSearchScreen> createState() => _TvSearchScreenState();
}

class _TvSearchScreenState extends State<TvSearchScreen> {
  late final _controller = TextEditingController(text: widget.query);

  /// The field as a button (what the remote moves to).
  final _boxNode = FocusNode(debugLabel: 'tv-search-box');

  /// The text field itself; on a TV it only takes focus while typing.
  final _editNode = FocusNode(debugLabel: 'tv-search-field');
  bool _focused = false;

  /// TV: OK was pressed on the field and the keyboard is up. Kept in state and
  /// passed to the TextField (it resets its node's `canRequestFocus` on every
  /// build), never set on the node from a focus listener (that throws while
  /// Flutter applies the focus change).
  bool _typing = false;

  @override
  void initState() {
    super.initState();
    _boxNode.addListener(_onFocus);
    _editNode.addListener(_onFocus);
  }

  @override
  void didUpdateWidget(TvSearchScreen old) {
    super.didUpdateWidget(old);
    if (old.query != widget.query && _controller.text != widget.query) _controller.text = widget.query;
  }

  @override
  void dispose() {
    _boxNode.removeListener(_onFocus);
    _editNode.removeListener(_onFocus);
    _boxNode.dispose();
    _editNode.dispose();
    _controller.dispose();
    super.dispose();
  }

  void _onFocus() {
    if (!mounted) return;
    setState(() {
      if (isTvUi && !_editNode.hasFocus) _typing = false;
      _focused = _boxNode.hasFocus || _editNode.hasFocus;
    });
  }

  void _startTyping() {
    if (_editNode.hasFocus) {
      // OK in the field after Back hid the keyboard: bring it back.
      unawaited(SystemChannels.textInput.invokeMethod<void>('TextInput.show'));
      return;
    }
    setState(() => _typing = true);
    _editNode.canRequestFocus = true;
    _editNode.requestFocus();
  }

  void _stopTyping() {
    if (!isTvUi) return;
    _boxNode.requestFocus();
    setState(() => _typing = false);
  }

  /// The remote while typing, see [tvTypingKeyEvent].
  KeyEventResult _onEditKey(FocusNode _, KeyEvent event) =>
      tvTypingKeyEvent(context, event, typing: _typing && _editNode.hasFocus, stopTyping: _stopTyping);

  void _submit(String value) {
    _stopTyping();
    final q = value.trim();
    context.go(q.isEmpty ? '/home/search' : Uri(path: '/home/search', queryParameters: {'q': q}).toString());
  }

  @override
  Widget build(BuildContext context) {
    final q = widget.query.trim();
    return Stack(
      children: [
        if (q.isNotEmpty)
          Positioned.fill(
            // Results start below the search field.
            child: ShellPageInset(top: TvMetrics.safeTop + 44 + 22, child: DesktopSearchScreen(query: q)),
          )
        else
          Center(
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                const Icon(Icons.search_rounded, size: 48, color: PhoenixColors.textMuted),
                const SizedBox(height: 12),
                Text(
                  context.l10n.searchTitlesHint,
                  style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.title),
                ),
              ],
            ),
          ),
        // Results scroll under the field and fade out behind it.
        const Positioned(
          left: 0,
          right: 0,
          top: 0,
          height: TvMetrics.safeTop + 44 + 28,
          child: IgnorePointer(
            child: DecoratedBox(
              decoration: BoxDecoration(
                gradient: LinearGradient(
                  begin: Alignment.topCenter,
                  end: Alignment.bottomCenter,
                  stops: [0.0, 0.7, 1.0],
                  colors: [PhoenixColors.bg, Color(0xE6070709), Color(0x00070709)],
                ),
              ),
            ),
          ),
        ),
        Positioned(
          left: PhoenixMetrics.pageGutter,
          top: TvMetrics.safeTop,
          width: 420,
          height: 44,
          child: TvFocusable(
            focusNode: _boxNode,
            ring: false,
            scrollIntoView: false,
            onActivate: _startTyping,
            child: AnimatedContainer(
              duration: const Duration(milliseconds: 120),
              padding: const EdgeInsets.symmetric(horizontal: 14),
              decoration: BoxDecoration(
                color: const Color(0x14FFFFFF),
                borderRadius: BorderRadius.circular(PhoenixRadius.md),
                border: Border.all(
                  color: _focused && isTvUi ? kTvFocusColor : PhoenixColors.borderMedium,
                  width: _focused && isTvUi ? kTvFocusRingWidth : 1,
                ),
              ),
              child: Row(
                children: [
                  const Icon(Icons.search_rounded, size: 20, color: PhoenixColors.textSecondary),
                  const SizedBox(width: 10),
                  Expanded(
                    child: Focus(
                      canRequestFocus: false,
                      skipTraversal: true,
                      onKeyEvent: _onEditKey,
                      child: TextField(
                        controller: _controller,
                        focusNode: _editNode,
                        canRequestFocus: !isTvUi || _typing,
                        textInputAction: TextInputAction.search,
                        style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.lead),
                        cursorColor: PhoenixColors.accent,
                        onSubmitted: _submit,
                        // Keep the focus here (on the field) instead of dropping it.
                        onEditingComplete: () {},
                        decoration: InputDecoration(
                          hintText: context.l10n.searchTitlesHint,
                          hintStyle: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.lead),
                          border: InputBorder.none,
                          isCollapsed: true,
                          contentPadding: EdgeInsets.zero,
                        ),
                      ),
                    ),
                  ),
                ],
              ),
            ),
          ),
        ),
      ],
    );
  }
}
