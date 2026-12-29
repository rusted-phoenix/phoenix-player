import 'dart:async';
import 'dart:math' as math;

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../tv/tv_keyboard.dart' show TvKeyboardResult, showTvKeyboard;
import 'phoenix_focus.dart';
import 'phoenix_text_measure.dart';

/// Phoenix Player — Cinema Noir design tokens.
/// Pure film-black surfaces, ultra-crisp hairlines, editorial typography with
/// tabular figures, pure-white primary CTAs, and a Phoenix ember-red accent.
/// Star ratings keep their own amber [rating] color.
abstract final class PhoenixColors {
  static const bg = Color(0xFF070709);
  static const bgElevated = Color(0xFF0F1014);
  static const bgSurface = Color(0xFF15171D);

  /// Dimming behind dialogs.
  static const scrim = Color(0x52000000);
  static const surfaceControl = Color(0x10FFFFFF);

  // Phoenix ember red: eyebrows, active chips/tabs, selection edges, badges.
  static const accent = Color(0xFFEF4A3C);
  static const accentHover = Color(0xFFFF6455);
  static const accentOn = Color(0xFFFFFFFF);

  /// Translucent accent fills (badge and icon-tile backgrounds).
  static const accentTint = Color(0x24EF4A3C);

  /// Disabled accent buttons and faded accent outlines.
  static const accentDisabled = Color(0x55EF4A3C);

  /// Star ratings stay amber (universally read as "rating").
  static const rating = Color(0xFFE8B959);

  // Pure editorial primary CTA surface (Apple TV+ / MUBI cinema feel)
  static const ctaPrimary = Color(0xFFF5F5F7);
  static const ctaPrimaryHover = Color(0xFFFFFFFF);
  static const ctaPrimaryOn = Color(0xFF09090B);

  static const textPrimary = Color(0xFFF4F4F6);
  static const textSecondary = Color(0xFFA1A6B2);
  static const textMuted = Color(0xFF6B707D);
  static const textDim = Color(0xFF4B4F5A);

  static const borderSubtle = Color(0x12FFFFFF);
  static const borderMedium = Color(0x22FFFFFF);
  static const borderStrong = Color(0x38FFFFFF);
  static const borderAccent = Color(0x88EF4A3C);

  static const favorite = Color(0xFFE54865);
  static const healthyGreen = Color(0xFF34C759);

  /// Seek bar: parts of the file on disk (the Cached badge's green).
  static const seekDownloaded = Color(0xD934C759);

  /// Seek bar: what the player has read ahead and can play at once.
  static const seekBuffered = Color(0xE6FFFFFF);

  /// Seek bar: shade under the track, so bright video doesn't wash its colours out.
  static const seekTrackShade = Color(0x59000000);
  static const mediumYellow = Color(0xFFE8B959);
  static const badRed = Color(0xFFE5484D);

  // Redesign glass (see phoenix_glass.dart, ADR 0015).
  /// Rim of every glass surface.
  static const glassRim = Color(0x1CFFFFFF);

  /// Dark smoked glass over artwork (captions, chips). No real blur, so it is
  /// opaque enough to keep text readable on bright art.
  static const glassSmoke = Color(0x8C0C0A0E);

  /// Top-bar islands and floating chrome.
  static const glassIsland = Color(0x660E0D11);

  /// Fallback wallpaper tint when a screen has no artwork yet (neutral slate).
  static const wallpaperTint = Color(0xFF2E333D);

  /// Menus, dropdown lists, tooltips, snackbars and plain dialogs: nearly
  /// opaque smoked glass (they cannot blur what is behind them).
  static const glassPopover = Color(0xF2141217);

  /// Rim of controls and floating glass (a touch brighter than [glassRim]).
  static const glassRimStrong = Color(0x24FFFFFF);

  /// Fill of glass controls and inset panels (buttons, inputs, grouped rows).
  static const glassFill = Color(0x0AFFFFFF);
}

/// Shared desktop control dimensions so inputs, buttons, and dropdowns align
/// on the exact same pixel grid across every screen.
/// How far down a shell tab page starts its own content. Desktop pages start
/// below the floating top bar; the TV shell has no top bar and sets less.
class ShellPageInset extends InheritedWidget {
  const ShellPageInset({super.key, required this.top, required super.child});

  final double top;

  /// The inset around [context]; the desktop one when no shell set it.
  static double of(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<ShellPageInset>()?.top ?? PhoenixMetrics.shellBarExtent + 30;

  @override
  bool updateShouldNotify(ShellPageInset oldWidget) => oldWidget.top != top;
}

abstract final class PhoenixMetrics {
  /// Standard height for form inputs, toolbar buttons, and Settings dropdowns.
  static const double controlHeight = 40.0;

  /// Height for hero action bar buttons (`WatchNowSplitButton`, `PhoenixGlassButton`).
  static const double heroButtonHeight = 42.0;

  /// Left/right page margin shared by the top bar and every section, so all
  /// edges line up from screen to screen.
  static const double pageGutter = 40.0;

  /// [pageGutter] on phones, for the shared screens (Settings, Downloads)
  /// that phones open too; 40 px would take a fifth of a phone's width.
  static const double phoneGutter = 16.0;

  /// How far above the bottom safe area a notice floats on phones and tablets, so it
  /// clears the tab bar.
  static const double mobileNoticeInset = 92.0;

  /// Height of the top-bar islands.
  static const double islandHeight = 52.0;

  /// Gap above the shell's floating top-bar islands.
  static const double shellBarTop = 14.0;

  /// Height of the shell's floating top bar. Tab pages start their scroll
  /// content this far down, so it begins below the bar and scrolls under it.
  static const double shellBarExtent = shellBarTop + islandHeight;

  /// Settings and Downloads centre at this width on large windows; their Back
  /// pill lines up with the centred content (`DesktopDetailTopBar.centredWidth`).
  static const double utilityPageMax = 1280.0;

  /// Standard corner radius for form inputs, buttons, and dropdowns.
  static const double controlRadius = PhoenixRadius.md;

  /// Width of every Settings dropdown, so their left edges line up.
  static const double settingsDropdownWidth = 200.0;
}

/// Corner radius scale. Use these instead of literal values so the same kind
/// of element is rounded the same everywhere.
abstract final class PhoenixRadius {
  /// Tiny chips: keycaps, inline badges, progress tracks.
  static const double xs = 5.0;

  /// Small elements: tags, thumbnails, compact menu rows.
  static const double sm = 8.0;

  /// Controls: buttons, inputs, dropdowns, icon tiles.
  static const double md = 12.0;

  /// Posters, cards, panels, lists, menus, top-bar islands.
  static const double lg = 18.0;

  /// Dialogs, large panels and feature cards.
  static const double xl = 22.0;

  /// Feature cards (Spotlight).
  static const double xxl = 26.0;

  /// Fully rounded (pills, switches, rating badges).
  static const double pill = 999.0;
}

/// Desktop type scale (logical px). Every text size on desktop comes from here.
abstract final class PhoenixType {
  /// Eyebrows, badges, tags, keycaps.
  static const double micro = 10.5;

  /// Secondary meta (years, counts, sizes).
  static const double caption = 11.5;

  /// Supporting text: row subtitles, hints, table cells, small buttons.
  static const double small = 12.5;

  /// Default body and row labels.
  static const double body = 13.5;

  /// Card titles and empty-state titles.
  static const double bodyLarge = 14.0;

  /// Dialog titles and featured card titles.
  static const double lead = 16.0;

  /// Page and section titles ("Top picks for you", "Available sources").
  static const double title = 20.0;

  /// Large titles (episode title, spotlight).
  static const double heading = 24.0;

  /// Page hero titles.
  static const double display = 30.0;

  /// Oversized hero / rank numerals.
  static const double jumbo = 42.0;
}

/// Small neutral label (source site, addon type). Red is kept for selection
/// and active state, so tags never look like warnings.
class PhoenixTag extends StatelessWidget {
  const PhoenixTag({super.key, required this.label});

  final String label;

  @override
  Widget build(BuildContext context) {
    return Container(
      padding: const EdgeInsets.symmetric(horizontal: 7, vertical: 2),
      decoration: BoxDecoration(
        color: const Color(0x0FFFFFFF),
        borderRadius: BorderRadius.circular(PhoenixRadius.sm),
        border: Border.all(color: PhoenixColors.borderSubtle),
      ),
      child: Text(
        label,
        style: _style,
      ),
    );
  }

  static const _style = TextStyle(
    color: PhoenixColors.textSecondary,
    fontSize: PhoenixType.micro,
    fontWeight: FontWeight.w500,
  );

  /// How wide a tag with [label] is.
  static double widthOf(BuildContext context, String label) => phoenixTextWidth(context, label, _style) + 2 * (7 + 1);
}

/// TV: the remote's focus ring on Material buttons (null = keep [normal]).
WidgetStateProperty<BorderSide?> tvButtonFocusSide([BorderSide? normal]) =>
    WidgetStateProperty.resolveWith(
      (states) => states.contains(WidgetState.focused)
          ? const BorderSide(color: kTvFocusColor, width: kTvFocusRingWidth)
          : normal,
    );

/// Consistent dark Cinema Noir [OutlinedButton] style, [height] high (immune to Material 3
/// desktop `VisualDensity.compact` height shrinkage) and higher only where its text needs it.
ButtonStyle phoenixOutlinedButtonStyle({
  double height = PhoenixMetrics.controlHeight,
  Color foregroundColor = PhoenixColors.textPrimary,
  EdgeInsetsGeometry padding = const EdgeInsets.symmetric(horizontal: 13, vertical: 4),
}) {
  final style = OutlinedButton.styleFrom(
      foregroundColor: foregroundColor,
      backgroundColor: PhoenixColors.glassFill,
      disabledForegroundColor: PhoenixColors.textDim,
      side: const BorderSide(color: PhoenixColors.glassRimStrong),
      minimumSize: Size(0, height),
      padding: padding,
      visualDensity: VisualDensity.standard,
      tapTargetSize: MaterialTapTargetSize.shrinkWrap,
      textStyle: const TextStyle(
        fontSize: PhoenixType.small,
        fontWeight: FontWeight.w500,
        letterSpacing: -0.1,
      ),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(PhoenixMetrics.controlRadius),
      ),
    );
  return isTvUi
      ? style.copyWith(side: tvButtonFocusSide(const BorderSide(color: PhoenixColors.glassRimStrong)))
      : style;
}

/// Consistent Phoenix ember-red [FilledButton] style, see [phoenixOutlinedButtonStyle].
ButtonStyle phoenixAccentButtonStyle({
  double height = PhoenixMetrics.controlHeight,
  EdgeInsetsGeometry padding = const EdgeInsets.symmetric(horizontal: 15, vertical: 4),
}) =>
    FilledButton.styleFrom(
      backgroundColor: PhoenixColors.accent,
      foregroundColor: PhoenixColors.accentOn,
      disabledBackgroundColor: PhoenixColors.accentDisabled,
      disabledForegroundColor: Colors.white54,
      minimumSize: Size(0, height),
      padding: padding,
      visualDensity: VisualDensity.standard,
      tapTargetSize: MaterialTapTargetSize.shrinkWrap,
      textStyle: const TextStyle(
        fontSize: PhoenixType.small,
        fontWeight: FontWeight.w600,
        letterSpacing: -0.1,
      ),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(PhoenixMetrics.controlRadius),
      ),
    );

/// Consistent Cinema Noir [TextButton] style, see [phoenixOutlinedButtonStyle].
ButtonStyle phoenixTextButtonStyle({
  double height = PhoenixMetrics.controlHeight,
  Color foregroundColor = PhoenixColors.textSecondary,
  EdgeInsetsGeometry padding = const EdgeInsets.symmetric(horizontal: 10, vertical: 4),
}) =>
    TextButton.styleFrom(
      foregroundColor: foregroundColor,
      disabledForegroundColor: PhoenixColors.textDim,
      minimumSize: Size(0, height),
      padding: padding,
      visualDensity: VisualDensity.standard,
      tapTargetSize: MaterialTapTargetSize.shrinkWrap,
      textStyle: const TextStyle(
        fontSize: PhoenixType.small,
        fontWeight: FontWeight.w500,
      ),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(PhoenixMetrics.controlRadius),
      ),
    );

/// Consistent Cinema Noir single-line text input locked to [height] (default
/// 36px) with exact vertical centering for both text and optional [suffixIcon],
/// regardless of OS font metrics or Material desktop density.
class PhoenixTextField extends StatefulWidget {
  const PhoenixTextField({
    super.key,
    required this.controller,
    required this.hintText,
    this.obscureText = false,
    this.onSubmitted,
    this.suffixIcon,
    this.height = PhoenixMetrics.controlHeight,
    this.fillColor = const Color(0x0DFFFFFF),
    this.borderColor = const Color(0x1FFFFFFF),
    this.focusedBorderColor = const Color(0x99EF4A3C),
    this.fontSize = PhoenixType.body,
    this.wholeHint = false,
  });

  final TextEditingController controller;
  final String hintText;

  /// While the field is empty, a hint too long for one line makes it higher (phones); otherwise
  /// such a hint ends in dots.
  final bool wholeHint;
  final bool obscureText;
  final ValueChanged<String>? onSubmitted;
  final Widget? suffixIcon;
  final double height;
  final Color fillColor;
  final Color borderColor;
  final Color focusedBorderColor;
  final double fontSize;

  TextStyle get _hintStyle => TextStyle(color: PhoenixColors.textMuted, fontSize: fontSize - 0.5, height: 1.2);

  /// How wide the field must be for its hint to fit on one line.
  double _hintWidth(BuildContext context) =>
      phoenixTextWidth(context, hintText, _hintStyle) + 12 + (suffixIcon != null ? 2 : 12) + 2 * kTvFocusRingWidth;

  @override
  State<PhoenixTextField> createState() => _PhoenixTextFieldState();
}

class _PhoenixTextFieldState extends State<PhoenixTextField> {
  /// The text field itself; on a TV it only takes focus while typing, so
  /// moving onto it does not pop up the TV's keyboard.
  final _focus = FocusNode();

  /// TV: OK was pressed on the field and the keyboard is up.
  bool _typing = false;

  /// TV: the field as a button (what the remote moves to); OK starts typing.
  final _box = FocusNode(debugLabel: 'text-field-box');
  bool _focused = false;

  @override
  void initState() {
    super.initState();
    _focus.addListener(_onFocusChange);
    _box.addListener(_onFocusChange);
  }

  void _onFocusChange() {
    if (!mounted) return;
    setState(() {
      if (isTvUi && !_focus.hasFocus) _typing = false;
      _focused = _focus.hasFocus || _box.hasFocus;
    });
  }

  @override
  void dispose() {
    _focus.removeListener(_onFocusChange);
    _box.removeListener(_onFocusChange);
    _focus.dispose();
    _box.dispose();
    super.dispose();
  }

  /// TV: OK on the field opens the app's own keyboard ([showTvKeyboard]); its
  /// "TV keyboard" key hands over to the TV's keyboard instead.
  Future<void> _startTyping() async {
    if (_focus.hasFocus) {
      // OK in the field after Back hid the TV's keyboard: bring it back.
      unawaited(SystemChannels.textInput.invokeMethod<void>('TextInput.show'));
      return;
    }
    final result = await showTvKeyboard(
      context,
      controller: widget.controller,
      label: widget.hintText,
      obscureText: widget.obscureText,
    );
    if (!mounted) return;
    switch (result) {
      case TvKeyboardResult.done:
        widget.onSubmitted?.call(widget.controller.text);
      case TvKeyboardResult.system:
        _startSystemTyping();
      case null:
        break;
    }
  }

  /// TV: types with the TV's own keyboard.
  void _startSystemTyping() {
    setState(() => _typing = true);
    _focus.canRequestFocus = true;
    _focus.requestFocus();
  }

  void _stopTyping() {
    if (!isTvUi || !_focus.hasFocus) return;
    _box.requestFocus();
    setState(() => _typing = false);
  }

  /// TV: the remote while typing, see [tvTypingKeyEvent].
  KeyEventResult _onEditKey(FocusNode _, KeyEvent event) =>
      tvTypingKeyEvent(context, event, typing: _typing && _focus.hasFocus, stopTyping: _stopTyping);

  @override
  Widget build(BuildContext context) {
    final field = _build(context);
    if (!isTvUi) return field;
    return TvFocusable(
      focusNode: _box,
      ring: false,
      onActivate: _startTyping,
      child: Focus(canRequestFocus: false, skipTraversal: true, onKeyEvent: _onEditKey, child: field),
    );
  }

  Widget _build(BuildContext context) {
    final tvFocused = isTvUi && _box.hasFocus;
    return GestureDetector(
      behavior: HitTestBehavior.opaque,
      onTap: isTvUi ? _startTyping : _focus.requestFocus,
      child: AnimatedContainer(
        duration: const Duration(milliseconds: 110),
        constraints: widget.wholeHint
            ? BoxConstraints(minHeight: widget.height)
            : BoxConstraints.tightFor(height: widget.height),
        padding: EdgeInsets.symmetric(vertical: widget.wholeHint ? 4 : 0).copyWith(
          left: 12,
          right: widget.suffixIcon != null ? 2 : 12,
        ),
        decoration: BoxDecoration(
          color: widget.fillColor,
          borderRadius: BorderRadius.circular(PhoenixMetrics.controlRadius),
          border: Border.all(
            color: tvFocused
                ? kTvFocusColor
                : _focused
                ? widget.focusedBorderColor
                : widget.borderColor,
            width: tvFocused ? kTvFocusRingWidth : 1,
          ),
        ),
        child: Row(
          children: [
            Expanded(
              child: TextField(
                focusNode: _focus,
                canRequestFocus: !isTvUi || _typing,
                controller: widget.controller,
                obscureText: widget.obscureText,
                // Addresses, keys, names and folders: typed as they are.
                autocorrect: false,
                smartDashesType: SmartDashesType.disabled,
                smartQuotesType: SmartQuotesType.disabled,
                onSubmitted: (v) {
                  _stopTyping();
                  widget.onSubmitted?.call(v);
                },
                // TV: keep the focus on the field when the keyboard's Done is pressed.
                onEditingComplete: isTvUi ? () {} : null,
                style: TextStyle(
                  color: PhoenixColors.textPrimary,
                  fontSize: widget.fontSize,
                  height: 1.2,
                ),
                decoration: InputDecoration(
                  isCollapsed: true,
                  border: InputBorder.none,
                  contentPadding: EdgeInsets.zero,
                  hintText: widget.hintText,
                  hintMaxLines: widget.wholeHint ? 4 : 1,
                  maintainHintSize: !widget.wholeHint,
                  hintStyle: widget._hintStyle,
                ),
              ),
            ),
            if (widget.suffixIcon case final icon?) widget.wholeHint ? SizedBox(height: widget.height - 10, child: icon) : icon,
          ],
        ),
      ),
    );
  }
}

/// Two fields that belong together, side by side where both hints fit on their line, else one
/// below the other.
class PhoenixFieldPair extends StatelessWidget {
  const PhoenixFieldPair(this.first, this.second, {super.key});

  final PhoenixTextField first;
  final PhoenixTextField second;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, box) {
      final each = (box.maxWidth - 8) / 2;
      final beside = [first, second].every((field) => field._hintWidth(context) <= each);
      return Flex(
        direction: beside ? Axis.horizontal : Axis.vertical,
        mainAxisSize: MainAxisSize.min,
        spacing: 8,
        children: [for (final field in [first, second]) beside ? Expanded(child: field) : field],
      );
    },
  );
}

/// Shared dark theme tuned for Cinema Noir typography & minimal chrome.
ThemeData phoenixTheme() {
  // TV: Material buttons show the remote's focus as the app's white ring (their
  // own focus tint is too faint to find from the sofa).
  final tvButtons = isTvUi ? ButtonStyle(side: tvButtonFocusSide()) : null;
  const scheme = ColorScheme.dark(
    primary: PhoenixColors.ctaPrimary,
    onPrimary: PhoenixColors.ctaPrimaryOn,
    secondary: PhoenixColors.accent,
    onSecondary: PhoenixColors.accentOn,
    surface: PhoenixColors.bgElevated,
    onSurface: PhoenixColors.textPrimary,
    error: PhoenixColors.badRed,
  );
  return ThemeData(
    useMaterial3: true,
    brightness: Brightness.dark,
    colorScheme: scheme,
    filledButtonTheme: FilledButtonThemeData(style: tvButtons),
    textButtonTheme: TextButtonThemeData(style: tvButtons),
    outlinedButtonTheme: OutlinedButtonThemeData(style: tvButtons),
    elevatedButtonTheme: ElevatedButtonThemeData(style: tvButtons),
    iconButtonTheme: IconButtonThemeData(style: tvButtons),
    scaffoldBackgroundColor: PhoenixColors.bg,
    canvasColor: PhoenixColors.bg,
    dividerColor: PhoenixColors.borderSubtle,
    // M3 `Divider` / `PopupMenuDivider` default to the bright `outlineVariant`;
    // keep every hairline as quiet as the explicit ones.
    dividerTheme: const DividerThemeData(
      color: PhoenixColors.borderSubtle,
      thickness: 1,
    ),
    // M3 draws the off switch with a bright outline and grey thumb; use a
    // filled, borderless dim track instead so on/off differ by fill, not stroke.
    switchTheme: SwitchThemeData(
      trackColor: WidgetStateProperty.resolveWith((states) {
        if (states.contains(WidgetState.selected)) {
          return states.contains(WidgetState.disabled)
              ? PhoenixColors.accentDisabled
              : PhoenixColors.accent;
        }
        return states.contains(WidgetState.hovered)
            ? const Color(0x24FFFFFF)
            : const Color(0x17FFFFFF);
      }),
      trackOutlineColor: WidgetStateProperty.all(Colors.transparent),
      trackOutlineWidth: WidgetStateProperty.all(0),
      thumbColor: WidgetStateProperty.resolveWith((states) {
        if (states.contains(WidgetState.disabled)) return PhoenixColors.textDim;
        return states.contains(WidgetState.selected)
            ? PhoenixColors.accentOn
            : PhoenixColors.textSecondary;
      }),
      overlayColor: WidgetStateProperty.resolveWith((states) {
        // TV: a clear halo shows which switch the remote is on.
        if (isTvUi && states.contains(WidgetState.focused)) return const Color(0x59FFFFFF);
        if (states.contains(WidgetState.hovered) || states.contains(WidgetState.focused)) {
          return const Color(0x0FFFFFFF);
        }
        return Colors.transparent;
      }),
    ),
    textTheme: ThemeData.dark().textTheme.apply(
          bodyColor: PhoenixColors.textPrimary,
          displayColor: PhoenixColors.textPrimary,
        ),
    scrollbarTheme: ScrollbarThemeData(
      thumbColor: WidgetStateProperty.all(const Color(0x33FFFFFF)),
      radius: const Radius.circular(PhoenixRadius.pill),
      thickness: WidgetStateProperty.all(5),
    ),
    // One scrim and one glass frame for every plain dialog (confirmations,
    // Trakt, import); the bigger ones use PhoenixGlassDialog.
    dialogTheme: DialogThemeData(
      barrierColor: PhoenixColors.scrim,
      backgroundColor: PhoenixColors.glassPopover,
      surfaceTintColor: Colors.transparent,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(PhoenixRadius.xxl),
        side: const BorderSide(color: PhoenixColors.glassRimStrong),
      ),
      titleTextStyle: const TextStyle(
        color: PhoenixColors.textPrimary,
        fontSize: PhoenixType.lead,
        fontWeight: FontWeight.w700,
        letterSpacing: -0.2,
      ),
      contentTextStyle: const TextStyle(
        color: PhoenixColors.textSecondary,
        fontSize: PhoenixType.body,
        height: 1.45,
      ),
    ),
    popupMenuTheme: PopupMenuThemeData(
      color: PhoenixColors.glassPopover,
      surfaceTintColor: Colors.transparent,
      elevation: 16,
      shadowColor: const Color(0xB3000000),
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(PhoenixRadius.lg),
        side: const BorderSide(color: PhoenixColors.glassRimStrong),
      ),
    ),
    tooltipTheme: TooltipThemeData(
      decoration: BoxDecoration(
        color: PhoenixColors.glassPopover,
        borderRadius: BorderRadius.circular(PhoenixRadius.sm),
        border: Border.all(color: PhoenixColors.glassRimStrong),
      ),
      textStyle: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.caption),
      padding: const EdgeInsets.symmetric(horizontal: 9, vertical: 5),
      waitDuration: const Duration(milliseconds: 400),
    ),
    snackBarTheme: SnackBarThemeData(
      behavior: SnackBarBehavior.floating,
      backgroundColor: PhoenixColors.glassPopover,
      elevation: 12,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(PhoenixRadius.lg),
        side: const BorderSide(color: PhoenixColors.glassRimStrong),
      ),
      contentTextStyle: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.body),
      actionTextColor: PhoenixColors.accentHover,
    ),
  );
}

/// Pure film-noir canvas with a whisper-subtle top-edge studio luminance gradient.
/// No neon purple/orange gradient blobs.
class PhoenixBackdropCanvas extends StatelessWidget {
  const PhoenixBackdropCanvas({super.key, required this.child});

  final Widget child;

  @override
  Widget build(BuildContext context) {
    return ColoredBox(
      color: PhoenixColors.bg,
      child: Stack(
        fit: StackFit.expand,
        children: [
          const RepaintBoundary(
            child: IgnorePointer(
              child: DecoratedBox(
                decoration: BoxDecoration(
                  gradient: LinearGradient(
                    begin: Alignment.topCenter,
                    end: Alignment.bottomCenter,
                    stops: [0.0, 0.35, 1.0],
                    colors: [Color(0xFF101116), Color(0xFF08090C), PhoenixColors.bg],
                  ),
                ),
              ),
            ),
          ),
          child,
        ],
      ),
    );
  }
}

/// The app's brand mark (`assets/images/icon.png`, matching the Windows
/// `app_icon.ico`), used in the top bar and on the startup screen.
class PhoenixMark extends StatelessWidget {
  const PhoenixMark({super.key, this.size = 18});

  final double size;

  @override
  Widget build(BuildContext context) {
    return Image.asset(
      'assets/images/icon.png',
      width: size,
      height: size,
      filterQuality: FilterQuality.high,
      cacheWidth: (size * 3).round(),
    );
  }
}

/// Crisp, minimal dark-scrim rating badge (`★ 8.4`) with tabular figures.
/// Zero `BackdropFilter` inside list/grid items for locked 120fps scrolling.
class RatingPill extends StatelessWidget {
  const RatingPill({super.key, required this.rating});

  final double rating;

  @override
  Widget build(BuildContext context) {
    // Small smoked-glass pill (redesign), amber star + value.
    return DecoratedBox(
      decoration: BoxDecoration(
        color: PhoenixColors.glassSmoke,
        borderRadius: BorderRadius.circular(PhoenixRadius.pill),
        border: Border.all(color: PhoenixColors.glassRim),
      ),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            const Icon(Icons.star_rounded, size: 11, color: PhoenixColors.rating),
            const SizedBox(width: 3.5),
            Text(
              rating.toStringAsFixed(1),
              style: const TextStyle(
                color: PhoenixColors.rating,
                fontSize: PhoenixType.caption,
                fontWeight: FontWeight.w700,
                fontFeatures: [FontFeature.tabularFigures()],
                height: 1,
              ),
            ),
          ],
        ),
      ),
    );
  }
}

/// Restrained 3D perspective tilt that follows the pointer smoothly (eased
/// per frame), with a small lift and scale on hover. A local [ValueNotifier]
/// inside a [RepaintBoundary] keeps it to a transform: no subtree rebuilds.
class TiltCard3D extends StatefulWidget {
  const TiltCard3D({
    super.key,
    required this.child,
    required this.onTap,
    this.borderRadius = 9,
    this.maxTilt = 0.04,
    this.hoverScale = 1.022,
    this.hoverLiftY = -4,
    this.onHoverChanged,
    this.onLongActivate,
  });

  final Widget child;
  final VoidCallback onTap;

  /// TV: holding OK on the card (quick actions); null = OK only opens it.
  final VoidCallback? onLongActivate;
  final double borderRadius;
  final double maxTilt;
  final double hoverScale;
  final double hoverLiftY;
  final ValueChanged<bool>? onHoverChanged;

  @override
  State<TiltCard3D> createState() => _TiltCard3DState();
}

class _TiltCard3DState extends State<TiltCard3D> with SingleTickerProviderStateMixin {
  /// Current tilt (-1..1 on each axis) and hover amount (0..1), eased every
  /// frame towards the pointer, so the card glides after the mouse instead of
  /// restarting a tween on each pointer event.
  final _state = ValueNotifier<(Offset, double)>((Offset.zero, 0.0));
  late final _ticker = createTicker(_tick);
  Offset _target = Offset.zero;
  double _targetHover = 0;
  Duration _last = Duration.zero;

  @override
  void dispose() {
    _ticker.dispose();
    _state.dispose();
    super.dispose();
  }

  void _tick(Duration now) {
    final dt = _last == Duration.zero ? 1 / 60 : (now - _last).inMicroseconds / 1e6;
    _last = now;
    // Frame-rate independent smoothing (~70 ms to close most of the gap).
    final k = 1 - math.exp(-dt * 16);
    final (cur, hover) = _state.value;
    final next = Offset.lerp(cur, _target, k)!;
    final nextHover = hover + (_targetHover - hover) * k;
    if ((next - _target).distanceSquared < 1e-6 && (nextHover - _targetHover).abs() < 1e-3) {
      _state.value = (_target, _targetHover);
      _ticker.stop();
      _last = Duration.zero;
      return;
    }
    _state.value = (next, nextHover);
  }

  void _run() {
    if (!_ticker.isActive) {
      _last = Duration.zero;
      _ticker.start();
    }
  }

  void _aim(PointerEvent e, Size size) {
    if (size.width <= 0 || size.height <= 0) return;
    _target = Offset(
      ((e.localPosition.dx / size.width) * 2 - 1).clamp(-1.0, 1.0),
      ((e.localPosition.dy / size.height) * 2 - 1).clamp(-1.0, 1.0),
    );
    _run();
  }

  /// TV remote focus: the card lifts like on hover (no tilt) and wears a ring.
  bool _focused = false;

  void _onFocusChange(bool focused) {
    setState(() => _focused = focused);
    _target = Offset.zero;
    _targetHover = focused ? 1 : 0;
    _run();
    widget.onHoverChanged?.call(focused);
  }

  @override
  Widget build(BuildContext context) {
    return TvFocusable(
      onActivate: widget.onTap,
      onLongActivate: widget.onLongActivate,
      ring: false,
      onFocusChange: _onFocusChange,
      child: _buildCard(context),
    );
  }

  Widget _buildCard(BuildContext context) {
    return RepaintBoundary(
      child: LayoutBuilder(
        builder: (context, constraints) {
          final size = constraints.biggest;
          return MouseRegion(
            cursor: SystemMouseCursors.click,
            onEnter: (e) {
              _targetHover = 1;
              _aim(e, size);
              widget.onHoverChanged?.call(true);
            },
            onHover: (e) => _aim(e, size),
            onExit: (_) {
              _target = Offset.zero;
              _targetHover = 0;
              _run();
              widget.onHoverChanged?.call(false);
            },
            child: GestureDetector(
              onTap: widget.onTap,
              child: ValueListenableBuilder<(Offset, double)>(
                valueListenable: _state,
                child: widget.child,
                builder: (context, v, staticChild) {
                  final (tilt, hover) = v;
                  final scale = 1 + (widget.hoverScale - 1) * hover;
                  final matrix = Matrix4.identity()
                    ..setEntry(3, 2, 0.0010)
                    ..translateByDouble(0.0, widget.hoverLiftY * hover, 0.0, 1.0)
                    ..rotateX(-tilt.dy * widget.maxTilt)
                    ..rotateY(tilt.dx * widget.maxTilt)
                    ..scaleByDouble(scale, scale, 1.0, 1.0);
                  // While tilted, draw the card as a filtered texture: drawn
                  // straight through the perspective its rounded edges came
                  // out jagged, like unfiltered textures in a game.
                  return Transform(
                    alignment: Alignment.center,
                    transform: matrix,
                    filterQuality: hover > 0.001 ? FilterQuality.medium : null,
                    child: _focused
                        ? DecoratedBox(
                            position: DecorationPosition.foreground,
                            decoration: tvFocusRing(widget.borderRadius),
                            child: staticChild,
                          )
                        : staticChild,
                  );
                },
              ),
            ),
          );
        },
      ),
    );
  }
}

/// Crisp, editorial primary button (`Watch Now`) — pure matte white `#F5F5F7`
/// with obsidian ink (or disabled muted slate), like Apple TV+ / Linear.
class PhoenixGoldButton extends StatefulWidget {
  const PhoenixGoldButton({
    super.key,
    required this.label,
    this.icon,
    required this.onPressed,
    this.compact = false,
    this.height,
    this.expand = false,
  });

  final String label;
  final IconData? icon;
  final VoidCallback? onPressed;
  final bool compact;
  final double? height;

  /// Fill the available width (label stays centred).
  final bool expand;

  @override
  State<PhoenixGoldButton> createState() => _PhoenixGoldButtonState();
}

class _PhoenixGoldButtonState extends State<PhoenixGoldButton> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final enabled = widget.onPressed != null;
    final h = widget.height ??
        (widget.compact ? PhoenixMetrics.controlHeight : PhoenixMetrics.heroButtonHeight);
    final bg = !enabled
        ? const Color(0xFF23252C)
        : _hovered
            ? PhoenixColors.ctaPrimaryHover
            : PhoenixColors.ctaPrimary;
    final radius = widget.compact ? PhoenixMetrics.controlRadius : 9.0;
    return TvFocusable(
      onActivate: widget.onPressed,
      radius: radius,
      onFocusChange: (f) => setState(() => _hovered = f),
      child: _buildButton(enabled, h, bg),
    );
  }

  Widget _buildButton(bool enabled, double h, Color bg) {
    return MouseRegion(
      cursor: enabled ? SystemMouseCursors.click : SystemMouseCursors.basic,
      onEnter: (_) => setState(() => _hovered = true),
      onExit: (_) => setState(() => _hovered = false),
      child: GestureDetector(
        onTap: widget.onPressed,
        child: AnimatedContainer(
          duration: const Duration(milliseconds: 120),
          height: h,
          padding: EdgeInsets.symmetric(horizontal: widget.compact ? 15 : 20),
          decoration: BoxDecoration(
            color: bg,
            borderRadius: BorderRadius.circular(
              widget.compact ? PhoenixMetrics.controlRadius : 9,
            ),
            boxShadow: enabled && _hovered
                ? [
                    BoxShadow(
                      color: Colors.white.withValues(alpha: 0.14),
                      blurRadius: 18,
                      offset: const Offset(0, 4),
                    ),
                  ]
                : null,
          ),
          child: Row(
            mainAxisSize: widget.expand ? MainAxisSize.max : MainAxisSize.min,
            mainAxisAlignment: MainAxisAlignment.center,
            children: [
              if (widget.icon != null) ...[
                Icon(
                  widget.icon,
                  size: widget.compact ? 16 : 17,
                  color: enabled ? PhoenixColors.ctaPrimaryOn : Colors.white30,
                ),
                const SizedBox(width: 6),
              ],
              // Large text on a narrow phone: smaller rather than over the edge.
              Flexible(
                child: FittedBox(
                  fit: BoxFit.scaleDown,
                  child: Text(
                    widget.label,
                    maxLines: 1,
                    style: TextStyle(
                      color: enabled ? PhoenixColors.ctaPrimaryOn : Colors.white30,
                      fontWeight: FontWeight.w600,
                      fontSize: widget.compact ? 12.5 : 13.5,
                      letterSpacing: -0.1,
                    ),
                  ),
                ),
              ),
            ],
          ),
        ),
      ),
    );
  }
}

/// Maps seed counts to subtle health indicator color.
Color torrentHealthColor(int seeds) {
  if (seeds >= 100) return PhoenixColors.healthyGreen;
  if (seeds >= 20) return PhoenixColors.mediumYellow;
  if (seeds > 0) return const Color(0xFFE07A48);
  return PhoenixColors.badRed;
}
