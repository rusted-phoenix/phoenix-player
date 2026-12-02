import 'dart:ui';

import 'package:flutter/foundation.dart' show TargetPlatform, defaultTargetPlatform;
import 'package:go_router/go_router.dart';
import 'package:material_ui/material_ui.dart';

import '../theme/phoenix_glass.dart';
import '../theme/phoenix_image.dart';
import '../theme/phoenix_theme.dart';
import '../../l10n/l10n.dart';

/// Shared building blocks for the phone UI, so every screen uses the same
/// chips, pills, round buttons, section titles and empty / error states.

/// Horizontal page margin used by every phone screen.
const double kMobilePagePadding = 20;

/// Section title (rails, "Sources", "Episodes") on every phone screen.
class MobileSectionTitle extends StatelessWidget {
  const MobileSectionTitle(this.text, {super.key, this.trailing, this.maxLines = 1});

  final String text;
  final Widget? trailing;
  final int maxLines;

  @override
  Widget build(BuildContext context) {
    return Row(
      crossAxisAlignment: CrossAxisAlignment.center,
      children: [
        Flexible(
          child: Text(
            text,
            maxLines: maxLines,
            overflow: TextOverflow.ellipsis,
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
    return Text(
      text,
      maxLines: 1,
      overflow: TextOverflow.ellipsis,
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
    );
  }
}

/// Selectable glass capsule (genres, seasons, quality filters); the accent
/// marks only the selected one.
class MobileChip extends StatelessWidget {
  const MobileChip({super.key, required this.label, required this.active, required this.onTap});

  final String label;
  final bool active;
  final VoidCallback onTap;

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
              child: Text(
                label,
                style: TextStyle(
                  color: active ? PhoenixColors.accent : PhoenixColors.textSecondary,
                  fontWeight: active ? FontWeight.w600 : FontWeight.w500,
                  fontSize: PhoenixType.small,
                ),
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
      height: 36,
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
                Text(
                  label,
                  style: const TextStyle(
                    color: Colors.white,
                    fontWeight: FontWeight.w600,
                    fontSize: PhoenixType.body,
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
  const MobileBackButton({super.key});

  @override
  Widget build(BuildContext context) {
    return MobileRoundButton(
      icon: Icons.chevron_left_rounded,
      tooltip: context.l10n.back,
      onTap: () => popOrGoHome(context),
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
    // Own layer: scrolling moves the masked art instead of re-masking it.
    return RepaintBoundary(
      child: ShaderMask(
        blendMode: BlendMode.dstIn,
        shaderCallback: (rect) => const LinearGradient(
          begin: Alignment.topCenter,
          end: Alignment.bottomCenter,
          stops: [0.0, 0.6, 0.86, 1.0],
          colors: [Color(0xFF000000), Color(0xFF000000), Color(0x8C000000), Color(0x00000000)],
        ).createShader(rect),
        child: Stack(
          fit: StackFit.expand,
          children: [
            PhoenixNetworkImage(
              imageUrl: url,
              fit: BoxFit.cover,
              memCacheWidth: memCacheWidth,
              errorWidget: (_, _, _) => const SizedBox.shrink(),
            ),
            const DecoratedBox(
              decoration: BoxDecoration(
                gradient: LinearGradient(
                  begin: Alignment.topCenter,
                  end: Alignment.bottomCenter,
                  stops: [0.0, 0.35, 0.75, 1.0],
                  colors: [
                    Color(0x80070709),
                    Color(0x00070709),
                    Color(0x99070709),
                    Color(0xCC070709),
                  ],
                ),
              ),
            ),
          ],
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
    return ClipRRect(
      borderRadius: _radius,
      child: BackdropFilter(
        filter: ImageFilter.compose(
          outer: const ColorFilter.matrix(PhoenixFrost.saturate),
          inner: ImageFilter.blur(sigmaX: 36, sigmaY: 36, tileMode: TileMode.clamp),
        ),
        child: DecoratedBox(
          decoration: const BoxDecoration(
            color: Color(0xB8100E13),
            borderRadius: _radius,
            border: Border(top: BorderSide(color: PhoenixGlass.rim)),
          ),
          child: child,
        ),
      ),
    );
  }
}

/// A load failure as a [MobileStateMessage] with Retry. The raw error goes to
/// the debug log only (it can contain backtraces or URLs).
class MobileLoadError extends StatelessWidget {
  const MobileLoadError({super.key, required this.error, required this.onRetry});

  final Object error;
  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) {
    debugPrint('Load failed: $error');
    return MobileStateMessage(
      icon: Icons.cloud_off_rounded,
      title: context.l10n.loadErrorTitle,
      message: context.l10n.loadErrorMessage,
      actionLabel: context.l10n.retry,
      onAction: onRetry,
    );
  }
}

/// Dark fade behind the status bar that appears only once page content has
/// scrolled up under it (phones draw edge-to-edge). At the top of the page the
/// hero art runs under the status bar untouched.
///
/// [revealAfter] is the vertical scroll offset (logical px) where the fade
/// starts: about where the hero's bottom edge reaches the status bar.
class MobileStatusBarScrim extends StatefulWidget {
  const MobileStatusBarScrim({
    super.key,
    required this.child,
    this.revealAfter = 0,
    this.extent = 12,
  });

  final Widget child;
  final double revealAfter;

  /// How far the shade reaches below the status bar: a little past it, or
  /// past a top bar pinned under it (Home), so the bar stays readable.
  final double extent;

  @override
  State<MobileStatusBarScrim> createState() => _MobileStatusBarScrimState();
}

class _MobileStatusBarScrimState extends State<MobileStatusBarScrim> {
  /// Distance over which the scrim fades in.
  static const _fadeDistance = 60.0;

  // A notifier, so scrolling only repaints the scrim, never the page.
  final _opacity = ValueNotifier<double>(0);

  @override
  void dispose() {
    _opacity.dispose();
    super.dispose();
  }

  bool _onScroll(ScrollNotification n) {
    // Only the page's own vertical scroll, not horizontal rails inside it.
    if (n.depth == 0 && n.metrics.axis == Axis.vertical) {
      _opacity.value = ((n.metrics.pixels - widget.revealAfter) / _fadeDistance).clamp(0.0, 1.0);
    }
    return false;
  }

  @override
  Widget build(BuildContext context) {
    final top = MediaQuery.viewPaddingOf(context).top;
    final height = top + widget.extent;
    // Dense behind the status bar (and a pinned bar), then a soft fade out.
    final fade = widget.extent <= 12 ? widget.extent : 36.0;
    final solidEnd = ((height - fade) / height).clamp(0.0, 1.0);
    return Stack(
      fit: StackFit.expand,
      children: [
        NotificationListener<ScrollNotification>(onNotification: _onScroll, child: widget.child),
        Positioned(
          top: 0,
          left: 0,
          right: 0,
          height: height,
          child: IgnorePointer(
            child: ValueListenableBuilder<double>(
              valueListenable: _opacity,
              builder: (_, opacity, child) =>
                  opacity <= 0 ? const SizedBox.shrink() : Opacity(opacity: opacity, child: child),
              child: DecoratedBox(
                decoration: BoxDecoration(
                  gradient: LinearGradient(
                    begin: Alignment.topCenter,
                    end: Alignment.bottomCenter,
                    colors: const [Color(0xF0070709), Color(0xE0070709), Color(0x00070709)],
                    stops: [0.0, solidEnd, 1.0],
                  ),
                ),
              ),
            ),
          ),
        ),
      ],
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
