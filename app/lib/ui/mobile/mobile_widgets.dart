import 'dart:math' as math;

import 'package:flutter/foundation.dart' show TargetPlatform, defaultTargetPlatform;
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/stray_clicks.dart';
import '../theme/phoenix_frost_backdrop.dart';
import '../theme/phoenix_glass.dart';
import '../theme/phoenix_image.dart';
import '../theme/phoenix_melting_art.dart';
import '../theme/phoenix_theme.dart';
import '../../l10n/l10n.dart';
import '../../features/diagnostics/application/error_report.dart';

/// Shared building blocks for the phone UI, so every screen uses the same
/// chips, pills, round buttons, section titles and empty / error states.

/// Horizontal page margin used by every phone screen.
const double kMobilePagePadding = 20;

/// Section title (rails, "Sources", "Episodes") on every phone screen. With large text it takes
/// a second line instead of being cut; [maxLines] is for a title with the user's own words.
class MobileSectionTitle extends StatelessWidget {
  const MobileSectionTitle(this.text, {super.key, this.trailing, this.maxLines});

  final String text;
  final Widget? trailing;
  final int? maxLines;

  @override
  Widget build(BuildContext context) {
    return Row(
      children: [
        Flexible(
          child: Text(
            text,
            maxLines: maxLines,
            overflow: maxLines == null ? null : TextOverflow.ellipsis,
            style: const TextStyle(
              color: PhoenixColors.textPrimary,
              fontSize: PhoenixType.title,
              fontWeight: FontWeight.w700,
              letterSpacing: -0.3,
              height: 1.2,
            ),
          ),
        ),
        if (trailing != null) ...[const SizedBox(width: 8), trailing!],
      ],
    );
  }
}

/// Large page title ("Movies", "Library", "Settings").
class MobilePageTitle extends StatelessWidget {
  const MobilePageTitle(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) {
    // With large text beside a button: smaller rather than cut to "Mov…".
    return FittedBox(
      fit: BoxFit.scaleDown,
      alignment: Alignment.centerLeft,
      child: Text(
        text,
        maxLines: 1,
        style: const TextStyle(
          color: PhoenixColors.textPrimary,
          fontSize: PhoenixType.display,
          fontWeight: FontWeight.w800,
          letterSpacing: -0.6,
          // A fixed line box (36), lower than the 42 px Settings button, so
          // every tab's header row is the button's height and the button sits
          // in the same spot on Home, Movies, Series and Library.
          height: 1.2,
        ),
      ),
    );
  }
}

/// Selectable glass capsule (genres, seasons, quality filters); the accent
/// marks only the selected one.
class MobileChip extends StatelessWidget {
  const MobileChip({super.key, required this.label, required this.active, required this.onTap, this.trailingIcon});

  final String label;
  final bool active;
  final VoidCallback onTap;

  /// After the label, e.g. a chevron on a chip that opens a picker.
  final IconData? trailingIcon;

  @override
  Widget build(BuildContext context) {
    return Semantics(
      button: true,
      selected: active,
      child: Material(
        color: active ? PhoenixColors.accentTint : PhoenixColors.surfaceControl,
        shape: StadiumBorder(
          side: BorderSide(color: active ? PhoenixColors.borderAccent : PhoenixGlass.rim),
        ),
        clipBehavior: Clip.antiAlias,
        child: InkWell(
          onTap: onTap,
          child: ConstrainedBox(
            constraints: const BoxConstraints(minHeight: 36),
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 8),
              child: Row(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Text(
                    label,
                    style: TextStyle(
                      color: active ? PhoenixColors.accent : PhoenixColors.textSecondary,
                      fontWeight: active ? FontWeight.w600 : FontWeight.w500,
                      fontSize: PhoenixType.small,
                    ),
                  ),
                  if (trailingIcon != null) ...[
                    const SizedBox(width: 4),
                    Icon(
                      trailingIcon,
                      size: 16,
                      color: active ? PhoenixColors.accent : PhoenixColors.textSecondary,
                    ),
                  ],
                ],
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Horizontal strip of [MobileChip]s with the page margin.
class MobileChipStrip extends StatelessWidget {
  const MobileChipStrip({super.key, required this.children, this.padding});

  final List<Widget> children;
  final EdgeInsetsGeometry? padding;

  @override
  Widget build(BuildContext context) {
    return SizedBox(
      // Higher for large text: a chip's line and its padding.
      height: math.max(36, MediaQuery.textScalerOf(context).scale(PhoenixType.small) * 1.5 + 16),
      child: ListView.separated(
        scrollDirection: Axis.horizontal,
        padding: padding,
        itemCount: children.length,
        separatorBuilder: (_, _) => const SizedBox(width: 8),
        itemBuilder: (_, i) => children[i],
      ),
    );
  }
}

/// Secondary action pill in dark island glass (Start over, Trailer, Sort).
class MobilePillButton extends StatelessWidget {
  const MobilePillButton({
    super.key,
    required this.icon,
    required this.label,
    required this.onTap,
    this.iconColor = Colors.white,
  });

  final IconData icon;
  final String label;
  final VoidCallback onTap;
  final Color iconColor;

  @override
  Widget build(BuildContext context) {
    return Material(
      color: PhoenixColors.glassIsland,
      shape: const StadiumBorder(side: BorderSide(color: PhoenixGlass.rim)),
      clipBehavior: Clip.antiAlias,
      child: InkWell(
        onTap: onTap,
        child: ConstrainedBox(
          constraints: const BoxConstraints(minHeight: 40),
          child: Padding(
            padding: const EdgeInsets.symmetric(horizontal: 14, vertical: 9),
            child: Row(
              mainAxisSize: MainAxisSize.min,
              children: [
                Icon(icon, size: 17, color: iconColor),
                const SizedBox(width: 6),
                Flexible(
                  // Like the page's title beside it: smaller rather than cut.
                  child: FittedBox(
                    fit: BoxFit.scaleDown,
                    child: Text(
                      label,
                      maxLines: 1,
                      style: const TextStyle(
                        color: Colors.white,
                        fontWeight: FontWeight.w600,
                        fontSize: PhoenixType.body,
                      ),
                    ),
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

/// Round frosted-glass icon button (back, favorite, watched, settings): small,
/// over sharp artwork, so it gets a real blur (ADR 0015).
class MobileRoundButton extends StatelessWidget {
  const MobileRoundButton({
    super.key,
    required this.icon,
    required this.tooltip,
    required this.onTap,
    this.color = Colors.white,
  });

  final IconData icon;
  final String tooltip;
  final VoidCallback onTap;
  final Color color;

  @override
  Widget build(BuildContext context) {
    return Tooltip(
      message: tooltip,
      child: Semantics(
        button: true,
        label: tooltip,
        excludeSemantics: true,
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: onTap,
          child: PhoenixGlass(
            tone: GlassTone.island,
            radius: PhoenixRadius.pill,
            blur: true,
            shadow: false,
            padding: const EdgeInsets.all(10),
            child: Icon(icon, size: 22, color: color),
          ),
        ),
      ),
    );
  }
}

/// Height of a phone page's top bar row (under the status bar).
const double kMobileTopBarHeight = 58;

/// Opens Settings. Sits at the top right of every tab page (Home, Movies,
/// Series, Library), so Settings never needs a detour through Home.
class MobileSettingsButton extends StatelessWidget {
  const MobileSettingsButton({super.key});

  @override
  Widget build(BuildContext context) {
    return MobileRoundButton(
      icon: Icons.settings_rounded,
      tooltip: context.l10n.settings,
      onTap: () => context.push('/settings'),
    );
  }
}

/// Back button for pushed phone screens: pops, or goes Home when there is
/// nothing to pop (never throws on an empty stack).
class MobileBackButton extends StatelessWidget {
  const MobileBackButton({super.key, this.onTap});

  /// What to do instead.
  final VoidCallback? onTap;

  @override
  Widget build(BuildContext context) {
    return ClickTarget.back(
      child: MobileRoundButton(
        icon: Icons.chevron_left_rounded,
        tooltip: context.l10n.back,
        onTap: onTap ?? () => popOrGoHome(context),
      ),
    );
  }
}

/// Pops the current route, or navigates Home when it is the only one.
void popOrGoHome(BuildContext context) {
  if (context.canPop()) {
    context.pop();
  } else {
    context.go('/home');
  }
}

/// Centered icon + title + message, with an optional action (empty lists,
/// load errors).
class MobileStateMessage extends StatelessWidget {
  const MobileStateMessage({
    super.key,
    required this.icon,
    required this.title,
    this.message,
    this.actionLabel,
    this.onAction,
  });

  final IconData icon;
  final String title;
  final String? message;
  final String? actionLabel;
  final VoidCallback? onAction;

  @override
  Widget build(BuildContext context) {
    return Center(
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 32, vertical: 24),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(icon, size: 44, color: PhoenixColors.textMuted),
            const SizedBox(height: 14),
            Text(
              title,
              textAlign: TextAlign.center,
              style: const TextStyle(
                color: PhoenixColors.textPrimary,
                fontSize: PhoenixType.lead,
                fontWeight: FontWeight.w700,
              ),
            ),
            if (message != null) ...[
              const SizedBox(height: 6),
              Text(
                message!,
                textAlign: TextAlign.center,
                style: const TextStyle(
                  color: PhoenixColors.textMuted,
                  fontSize: PhoenixType.body,
                  height: 1.45,
                ),
              ),
            ],
            if (actionLabel != null && onAction != null) ...[
              const SizedBox(height: 18),
              PhoenixGoldButton(
                label: actionLabel!,
                icon: Icons.refresh_rounded,
                onPressed: onAction,
              ),
            ],
          ],
        ),
      ),
    );
  }
}

/// Full-bleed hero art (Home Spotlight, details) that fades out at the bottom
/// together with the shade that keeps the title over it readable, so the
/// page's blurred wallpaper shows below it instead of a hard black edge.
class MobileHeroArt extends StatelessWidget {
  const MobileHeroArt({super.key, required this.url, this.memCacheWidth = 1080});

  final String url;
  final int memCacheWidth;

  @override
  Widget build(BuildContext context) {
    const nothing = PhoenixMeltingArt(image: null, shown: 0);
    // Own layer: scrolling moves the art instead of painting it again. It loads
    // and fades in like a [PhoenixNetworkImage].
    return RepaintBoundary(
      child: Semantics(
        image: true,
        child: Image(
          key: ValueKey((url, memCacheWidth)),
          image: PhoenixNetworkImage.provider(url, memCacheWidth),
          excludeFromSemantics: true,
          errorBuilder: (_, _, _) => nothing,
          frameBuilder: (_, art, frame, atOnce) {
            if (frame == null || art is! RawImage) return nothing;
            if (atOnce) return PhoenixMeltingArt(image: art.image, shown: 1);
            return TweenAnimationBuilder<double>(
              tween: Tween(begin: 0, end: 1),
              duration: phoenixImageFadeIn,
              curve: Curves.easeIn,
              builder: (_, shown, _) => PhoenixMeltingArt(image: art.image, shown: shown),
            );
          },
        ),
      ),
    );
  }
}

/// Frosted body of a phone bottom sheet (top corners rounded). The page behind
/// a sheet is still while it is open, so the live blur costs little. Darker
/// than dialog frost: sheets hold long lists of small text.
class MobileGlassSheet extends StatelessWidget {
  const MobileGlassSheet({super.key, required this.child});

  final Widget child;

  static const _radius = BorderRadius.vertical(top: Radius.circular(PhoenixRadius.xxl));

  @override
  Widget build(BuildContext context) {
    return PhoenixFrostBackdrop(
      sigma: 36,
      colorMatrix: PhoenixFrost.saturate,
      borderRadius: _radius,
      decoration: const BoxDecoration(
        color: Color(0xB8100E13),
        borderRadius: _radius,
        border: Border(top: BorderSide(color: PhoenixGlass.rim)),
      ),
      child: child,
    );
  }
}

/// The small bar at the top of a phone sheet that can be swiped down.
class MobileSheetHandle extends StatelessWidget {
  const MobileSheetHandle({super.key});

  static const double height = 4;

  @override
  Widget build(BuildContext context) {
    return Center(
      child: Container(
        width: 40,
        height: height,
        decoration: BoxDecoration(
          color: Colors.white24,
          borderRadius: BorderRadius.circular(PhoenixRadius.pill),
        ),
      ),
    );
  }
}

/// A phone bottom sheet around a list, for `showModalBottomSheet` with
/// `isScrollControlled`. It always leaves part of the page above it free to tap,
/// and a downward swipe closes it from anywhere: a plain scroll view in a sheet
/// keeps every swipe to itself, so a long list could not be closed.
///
/// [builder] gets the scroll controller its list must use.
class MobileListSheet extends StatelessWidget {
  const MobileListSheet({super.key, this.contentHeight = double.infinity, required this.builder});

  /// How tall [builder]'s content is, without the home indicator's space below
  /// it. A taller one than the sheet may be scrolls.
  final double contentHeight;

  final Widget Function(BuildContext context, ScrollController controller) builder;

  static const double _maxFraction = 0.8;
  static const double _handleTop = 10;

  @override
  Widget build(BuildContext context) {
    final wanted =
        _handleTop + MobileSheetHandle.height + contentHeight + MediaQuery.paddingOf(context).bottom;
    return LayoutBuilder(
      builder: (context, box) {
        final height = math.min(wanted, box.maxHeight * _maxFraction);
        final fraction = height / box.maxHeight;
        return DraggableScrollableSheet(
          expand: false,
          snap: true,
          initialChildSize: fraction,
          maxChildSize: fraction,
          minChildSize: fraction / 2,
          // Swiped down, the sheet slides off the screen in one piece instead of
          // squeezing its content.
          builder: (context, controller) => OverflowBox(
            alignment: Alignment.topCenter,
            minHeight: height,
            maxHeight: height,
            child: MobileGlassSheet(
              // The rows' ink needs a Material above the glass, or it hides under it.
              child: Material(
                type: MaterialType.transparency,
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    const SizedBox(height: _handleTop),
                    const MobileSheetHandle(),
                    Expanded(child: builder(context, controller)),
                  ],
                ),
              ),
            ),
          ),
        );
      },
    );
  }
}

/// A load failure as a [MobileStateMessage] with Retry. The raw error goes to
/// the on-device error log only (it can contain backtraces or URLs).
class MobileLoadError extends StatelessWidget {
  const MobileLoadError({super.key, required this.error, required this.onRetry});

  final Object error;
  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) {
    logError('load', error);
    return MobileStateMessage(
      icon: Icons.cloud_off_rounded,
      title: context.l10n.loadErrorTitle,
      message: context.l10n.loadErrorMessage,
      actionLabel: context.l10n.retry,
      onAction: onRetry,
    );
  }
}

/// Soft dark shadow fade behind Android's transparent edge-to-edge system
/// navigation bar (three-button bar or gesture pill), so its icons never blend
/// awkwardly into scrolling posters or page content.
///
/// Place inside a [Stack] wrapped in
/// `const Positioned(left: 0, right: 0, bottom: 0, child: MobileAndroidNavScrim())`.
/// Hidden off Android, when there is no bottom system inset, and while the soft
/// keyboard covers the bottom edge.
class MobileAndroidNavScrim extends StatelessWidget {
  const MobileAndroidNavScrim({super.key, this.extraHeight = 36});

  /// Fade height above the Android system navigation bar inset.
  final double extraHeight;

  @override
  Widget build(BuildContext context) {
    if (defaultTargetPlatform != TargetPlatform.android) {
      return const SizedBox.shrink();
    }
    final navInset = MediaQuery.viewPaddingOf(context).bottom;
    final keyboardInset = MediaQuery.viewInsetsOf(context).bottom;
    if (navInset <= 0 || keyboardInset > 0) {
      return const SizedBox.shrink();
    }
    return IgnorePointer(
      child: SizedBox(
        key: const ValueKey('mobile-android-nav-scrim'),
        height: navInset + extraHeight,
        width: double.infinity,
        child: const DecoratedBox(
          decoration: BoxDecoration(
            gradient: LinearGradient(
              begin: Alignment.topCenter,
              end: Alignment.bottomCenter,
              stops: [0.0, 0.45, 1.0],
              colors: [Color(0x00070709), Color(0xBD070709), Color(0xF5070709)],
            ),
          ),
        ),
      ),
    );
  }
}
