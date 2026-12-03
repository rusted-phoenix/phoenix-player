import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../theme/phoenix_glass.dart';
import '../theme/phoenix_theme.dart';

/// One Settings category for [MobileSettingsSections].
typedef MobileSettingsSection = ({
  IconData icon,
  String title,
  String? description,
  List<Widget> children,
});

/// Phone Settings: the same categories desktop shows as a list beside one pane,
/// here as collapsible rows (icon tile, title, one line on what is inside).
///
/// One category is open at a time, so the page stays a short overview instead
/// of one long scroll through every setting. The opened category scrolls up to
/// the top of the page once it has unfolded.
class MobileSettingsSections extends StatefulWidget {
  const MobileSettingsSections({
    super.key,
    required this.sections,
    this.initiallyOpen,
    this.topInset = 0,
  });

  final List<MobileSettingsSection> sections;

  /// Category open when the page is shown (null = all closed).
  final int? initiallyOpen;

  /// Height of the top bar the page scrolls under: an opened category is
  /// brought up to just below it, not behind it.
  final double topInset;

  @override
  State<MobileSettingsSections> createState() => _MobileSettingsSectionsState();
}

class _MobileSettingsSectionsState extends State<MobileSettingsSections> {
  static const _unfold = Duration(milliseconds: 260);

  late int? _open = widget.initiallyOpen;
  final _keys = <int, GlobalKey>{};

  GlobalKey _keyFor(int i) => _keys.putIfAbsent(i, GlobalKey.new);

  void _toggle(int i) {
    final opening = _open != i;
    setState(() => _open = opening ? i : null);
    if (!opening) return;
    // After the old category has folded away and this one has unfolded: if
    // its settings run past the bottom of the screen, bring its header to the
    // top so they start on screen. A category that already fits stays put.
    Future<void>.delayed(_unfold + const Duration(milliseconds: 20), () {
      final ctx = _keys[i]?.currentContext;
      if (!mounted || _open != i || ctx == null || !ctx.mounted) return;
      final box = ctx.findRenderObject();
      final viewport = Scrollable.maybeOf(ctx)?.context.findRenderObject();
      if (box is! RenderBox || viewport is! RenderBox) return;
      final top = box.localToGlobal(Offset.zero, ancestor: viewport).dy;
      if (top + box.size.height <= viewport.size.height) return;
      final position = Scrollable.of(ctx).position;
      final target = (position.pixels + top - widget.topInset - 8).clamp(
        position.minScrollExtent,
        position.maxScrollExtent,
      );
      unawaited(
        position.animateTo(
          target,
          duration: const Duration(milliseconds: 280),
          curve: Curves.easeOutCubic,
        ),
      );
    });
  }

  @override
  Widget build(BuildContext context) {
    final sections = widget.sections;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        for (var i = 0; i < sections.length; i++)
          Padding(
            key: _keyFor(i),
            padding: EdgeInsets.only(bottom: i == sections.length - 1 ? 0 : 10),
            child: _CollapsibleCategory(
              section: sections[i],
              open: _open == i,
              duration: _unfold,
              onToggle: () => _toggle(i),
            ),
          ),
      ],
    );
  }
}

class _CollapsibleCategory extends StatelessWidget {
  const _CollapsibleCategory({
    required this.section,
    required this.open,
    required this.duration,
    required this.onToggle,
  });

  final MobileSettingsSection section;
  final bool open;
  final Duration duration;
  final VoidCallback onToggle;

  @override
  Widget build(BuildContext context) {
    final description = section.description;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Semantics(
          button: true,
          expanded: open,
          child: Material(
            // Open = lit like an active control; the accent stays for selections.
            color: open ? const Color(0x1FFFFFFF) : PhoenixGlass.panelFill,
            shape: RoundedRectangleBorder(
              borderRadius: BorderRadius.circular(PhoenixRadius.xl),
              side: BorderSide(color: open ? PhoenixColors.glassRimStrong : PhoenixGlass.rim),
            ),
            clipBehavior: Clip.antiAlias,
            child: InkWell(
              onTap: onToggle,
              child: Padding(
                padding: const EdgeInsets.fromLTRB(12, 12, 10, 12),
                child: Row(
                  children: [
                    AnimatedContainer(
                      duration: duration,
                      width: 40,
                      height: 40,
                      decoration: BoxDecoration(
                        color: open ? const Color(0x24FFFFFF) : const Color(0x0FFFFFFF),
                        borderRadius: BorderRadius.circular(PhoenixRadius.md),
                      ),
                      child: Icon(
                        section.icon,
                        size: 20,
                        color: open ? PhoenixColors.textPrimary : PhoenixColors.textSecondary,
                      ),
                    ),
                    const SizedBox(width: 14),
                    Expanded(
                      child: Column(
                        crossAxisAlignment: CrossAxisAlignment.start,
                        children: [
                          Text(
                            section.title,
                            maxLines: 1,
                            overflow: TextOverflow.ellipsis,
                            style: const TextStyle(
                              color: PhoenixColors.textPrimary,
                              fontSize: PhoenixType.bodyLarge,
                              fontWeight: FontWeight.w600,
                            ),
                          ),
                          if (description != null && description.isNotEmpty) ...[
                            const SizedBox(height: 2),
                            Text(
                              description,
                              maxLines: 2,
                              overflow: TextOverflow.ellipsis,
                              style: const TextStyle(
                                color: PhoenixColors.textMuted,
                                fontSize: PhoenixType.small,
                                height: 1.3,
                              ),
                            ),
                          ],
                        ],
                      ),
                    ),
                    const SizedBox(width: 6),
                    AnimatedRotation(
                      turns: open ? 0.5 : 0,
                      duration: duration,
                      curve: Curves.easeOutCubic,
                      child: const Icon(
                        Icons.keyboard_arrow_down_rounded,
                        color: PhoenixColors.textMuted,
                      ),
                    ),
                  ],
                ),
              ),
            ),
          ),
        ),
        // Only the open category builds its settings (folded ones cost nothing).
        AnimatedSize(
          duration: duration,
          curve: Curves.easeOutCubic,
          alignment: Alignment.topCenter,
          child: open
              ? Padding(
                  padding: const EdgeInsets.only(top: 10, bottom: 8),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.stretch,
                    children: section.children,
                  ),
                )
              : const SizedBox(width: double.infinity),
        ),
      ],
    );
  }
}
