import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../../l10n/l10n.dart';
import '../theme/phoenix_theme.dart';
import 'tv_theme.dart';
import 'tv_widgets.dart';

/// Height of a TV Settings row.
const double tvSettingsRowHeight = 62;

/// A TV Settings switch: OK flips it.
class TvToggleRow extends StatelessWidget {
  const TvToggleRow({super.key, required this.title, required this.value, required this.onChanged, this.subtitle});

  final String title;
  final String? subtitle;
  final bool value;
  final ValueChanged<bool> onChanged;

  @override
  Widget build(BuildContext context) => Semantics(
    toggled: value,
    child: TvPanelRow(
      height: tvSettingsRowHeight,
      title: title,
      subtitle: subtitle == null ? null : Text(subtitle!),
      trailing: (focused) => _TvSwitch(value: value, focused: focused),
      onPressed: () => onChanged(!value),
    ),
  );
}

/// A TV Settings choice: shows the current value; OK lists the choices in a
/// side panel with the current one focused and ticked.
class TvChoiceRow<T> extends StatelessWidget {
  const TvChoiceRow({
    super.key,
    required this.title,
    required this.value,
    required this.options,
    required this.label,
    required this.onChanged,
    this.subtitle,
    this.autofocus = false,
    this.panelWidth = 380,
  });

  final String title;
  final String? subtitle;
  final bool autofocus;

  /// Width of the panel with the choices.
  final double panelWidth;
  final T value;
  final List<T> options;
  final String Function(T) label;
  final ValueChanged<T> onChanged;

  Future<void> _pick(BuildContext context) async {
    final picked = await showTvSidePanel<T>(
      context,
      width: panelWidth,
      builder: (panelContext) => Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Text(
            title,
            maxLines: 2,
            overflow: TextOverflow.ellipsis,
            style: const TextStyle(
              color: PhoenixColors.textPrimary,
              fontSize: PhoenixType.heading,
              fontWeight: FontWeight.w700,
            ),
          ),
          const SizedBox(height: 18),
          Expanded(
            child: TvListClip(
              child: SingleChildScrollView(
                clipBehavior: Clip.none,
                padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 4),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    for (final (i, o) in options.indexed) ...[
                      if (i > 0) const SizedBox(height: 8),
                      TvPanelRow(
                        title: label(o),
                        autofocus: o == value,
                        trailing: o == value
                            ? (focused) => Icon(
                                Icons.check_rounded,
                                size: 20,
                                color: focused ? PhoenixColors.ctaPrimaryOn : PhoenixColors.accent,
                              )
                            : null,
                        onPressed: () => Navigator.of(panelContext).pop(o),
                      ),
                    ],
                  ],
                ),
              ),
            ),
          ),
        ],
      ),
    );
    if (picked != null && picked != value) onChanged(picked as T);
  }

  @override
  Widget build(BuildContext context) => TvPanelRow(
    height: tvSettingsRowHeight,
    title: title,
    autofocus: autofocus,
    subtitle: subtitle == null ? null : Text(subtitle!),
    trailing: (focused) => _Value(text: label(value), focused: focused),
    onPressed: () => unawaited(_pick(context)),
  );
}

/// A TV Settings action: OK runs it.
class TvActionRow extends StatelessWidget {
  const TvActionRow({
    super.key,
    required this.title,
    required this.onPressed,
    this.subtitle,
    this.icon,
    this.destructive = false,
    this.focusNode,
  });

  final String title;
  final String? subtitle;
  final IconData? icon;

  /// Deletes or resets something: the icon is red.
  final bool destructive;
  final FocusNode? focusNode;

  /// Null while the action runs.
  final VoidCallback? onPressed;

  @override
  Widget build(BuildContext context) => TvPanelRow(
    height: tvSettingsRowHeight,
    title: title,
    icon: icon,
    iconColor: destructive ? PhoenixColors.badRed : TvColors.railLabel,
    subtitle: subtitle == null ? null : Text(subtitle!, maxLines: 1, overflow: TextOverflow.ellipsis),
    focusNode: focusNode,
    onPressed: onPressed,
  );
}

class _Value extends StatelessWidget {
  const _Value({required this.text, required this.focused});

  final String text;
  final bool focused;

  @override
  Widget build(BuildContext context) {
    final color = focused ? TvColors.textOnLight : PhoenixColors.textSecondary;
    return ConstrainedBox(
      constraints: const BoxConstraints(maxWidth: 200),
      child: Row(
        mainAxisSize: MainAxisSize.min,
        children: [
          Flexible(
            child: Text(
              text,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: TextStyle(color: color, fontSize: PhoenixType.body, fontWeight: FontWeight.w500),
            ),
          ),
          const SizedBox(width: 4),
          Icon(Icons.chevron_right_rounded, size: 20, color: color),
        ],
      ),
    );
  }
}

/// The on/off pill of a [TvToggleRow].
class _TvSwitch extends StatelessWidget {
  const _TvSwitch({required this.value, required this.focused});

  final bool value;
  final bool focused;

  @override
  Widget build(BuildContext context) {
    final track = value
        ? PhoenixColors.accent
        : focused
        ? TvColors.switchOffOnLight
        : TvColors.switchOff;
    return AnimatedContainer(
      duration: const Duration(milliseconds: 160),
      width: 36,
      height: 20,
      padding: const EdgeInsets.all(2),
      decoration: BoxDecoration(color: track, borderRadius: BorderRadius.circular(PhoenixRadius.pill)),
      child: AnimatedAlign(
        duration: const Duration(milliseconds: 160),
        curve: Curves.easeOutCubic,
        alignment: value ? Alignment.centerRight : Alignment.centerLeft,
        child: Container(
          width: 16,
          height: 16,
          decoration: const BoxDecoration(color: Colors.white, shape: BoxShape.circle),
        ),
      ),
    );
  }
}

/// A side panel's title, text and rows (10 px apart).
class TvPanelBody extends StatelessWidget {
  const TvPanelBody({super.key, required this.title, required this.body, required this.rows});

  final String title;
  final String body;
  final List<Widget> rows;

  @override
  Widget build(BuildContext context) => Column(
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      Text(
        title,
        style: const TextStyle(
          color: PhoenixColors.textPrimary,
          fontSize: PhoenixType.heading,
          fontWeight: FontWeight.w700,
        ),
      ),
      const SizedBox(height: 10),
      // A text too long for the screen gives way: the rows must stay in reach.
      Flexible(
        child: ClipRect(
          child: SingleChildScrollView(
            physics: const NeverScrollableScrollPhysics(),
            child: Text(
              body,
              style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body, height: 1.45),
            ),
          ),
        ),
      ),
      const SizedBox(height: 22),
      for (final (i, row) in rows.indexed) ...[if (i > 0) const SizedBox(height: 10), row],
    ],
  );
}

/// Asks in a side panel before something that cannot be undone; Cancel has
/// the focus.
Future<bool> confirmTv(
  BuildContext context, {
  required String title,
  required String body,
  required String confirm,
}) async {
  final ok = await showTvSidePanel<bool>(
    context,
    width: 400,
    builder: (panelContext) => TvPanelBody(
      title: title,
      body: body,
      rows: [
        TvPanelRow(
          title: context.l10n.cancel,
          icon: Icons.close_rounded,
          autofocus: true,
          onPressed: () => Navigator.of(panelContext).pop(false),
        ),
        TvPanelRow(
          title: confirm,
          icon: Icons.delete_outline_rounded,
          iconColor: PhoenixColors.badRed,
          onPressed: () => Navigator.of(panelContext).pop(true),
        ),
      ],
    ),
  );
  return ok ?? false;
}
