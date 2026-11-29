import 'dart:ui';

import 'package:material_ui/material_ui.dart';

import 'phoenix_image.dart';
import 'phoenix_theme.dart';

/// How a [PhoenixGlass] surface is tinted.
enum GlassTone {
  /// Light frosted panel (cards, lists, settings groups) over the wallpaper.
  panel,

  /// Dark smoked glass for anything sitting on top of artwork (captions, chips).
  smoke,

  /// The top-bar islands and other floating chrome.
  island,
}

/// Frosted-glass surface of the redesign.
///
/// The frost is mostly an illusion: every screen paints one blurred
/// [PhoenixWallpaper] behind it, so a translucent fill with a light rim already
/// reads as glass. A real [BackdropFilter] costs a full re-blur of what is
/// behind the surface on every frame it repaints, which is expensive in
/// Flutter on Windows; set [blur] only for small surfaces over sharp artwork
/// (ADR 0015).
class PhoenixGlass extends StatelessWidget {
  const PhoenixGlass({
    super.key,
    required this.child,
    this.tone = GlassTone.panel,
    this.radius = PhoenixRadius.xl,
    this.padding,
    this.blur = false,
    this.shadow = true,
    this.borderColor,
  });

  final Widget child;
  final GlassTone tone;
  final double radius;
  final EdgeInsetsGeometry? padding;

  /// Real backdrop blur (expensive; small surfaces only).
  final bool blur;

  /// Soft drop shadow under the surface.
  final bool shadow;

  /// Overrides the rim colour (e.g. an accent rim for a selected item).
  final Color? borderColor;

  static const _panelGradient = LinearGradient(
    begin: Alignment.topCenter,
    end: Alignment.bottomCenter,
    colors: [Color(0x14FFFFFF), Color(0x08FFFFFF)],
  );

  @override
  Widget build(BuildContext context) {
    final r = BorderRadius.circular(radius);
    final decoration = BoxDecoration(
      gradient: tone == GlassTone.panel ? _panelGradient : null,
      color: switch (tone) {
        GlassTone.panel => null,
        GlassTone.smoke => PhoenixColors.glassSmoke,
        GlassTone.island => PhoenixColors.glassIsland,
      },
      borderRadius: r,
      border: Border.all(color: borderColor ?? PhoenixColors.glassRim),
      boxShadow: shadow
          ? const [BoxShadow(color: Color(0x47000000), blurRadius: 36, offset: Offset(0, 12))]
          : null,
    );
    // Faint top highlight: light catching the upper edge of the glass.
    final highlight = BoxDecoration(
      borderRadius: r,
      gradient: const LinearGradient(
        begin: Alignment.topCenter,
        end: Alignment.bottomCenter,
        stops: [0.0, 0.06],
        colors: [Color(0x12FFFFFF), Color(0x00FFFFFF)],
      ),
    );
    Widget body = DecoratedBox(
      decoration: decoration,
      position: DecorationPosition.background,
      child: DecoratedBox(
        decoration: highlight,
        position: DecorationPosition.foreground,
        child: padding == null ? child : Padding(padding: padding!, child: child),
      ),
    );
    if (blur) {
      body = ClipRRect(
        borderRadius: r,
        child: BackdropFilter(filter: ImageFilter.blur(sigmaX: 20, sigmaY: 20), child: body),
      );
    }
    return body;
  }
}

/// [PhoenixGlass] panel look as a plain [BoxDecoration], for containers that
/// already own their decoration (lists, cards).
BoxDecoration phoenixPanelDecoration({double radius = PhoenixRadius.xl, bool shadow = true}) =>
    BoxDecoration(
      gradient: PhoenixGlass._panelGradient,
      borderRadius: BorderRadius.circular(radius),
      border: Border.all(color: PhoenixColors.glassRim),
      boxShadow: shadow
          ? const [BoxShadow(color: Color(0x47000000), blurRadius: 36, offset: Offset(0, 12))]
          : null,
    );

/// Inset panel inside a glass surface (grouped rows in dialogs, sub-lists).
BoxDecoration phoenixInsetDecoration({double radius = PhoenixRadius.lg}) => BoxDecoration(
      color: PhoenixColors.glassFill,
      borderRadius: BorderRadius.circular(radius),
      border: Border.all(color: const Color(0x14FFFFFF)),
    );

/// Frosted glass dialog: blurred backdrop, rounded rim, icon tile + title
/// header with optional [actions] and a close button, then [child].
///
/// The page behind a dialog is still while it is open, so the one backdrop
/// blur costs little (ADR 0015).
class PhoenixGlassDialog extends StatelessWidget {
  const PhoenixGlassDialog({
    super.key,
    required this.icon,
    required this.title,
    required this.closeTooltip,
    required this.child,
    this.actions = const [],
    this.maxWidth = 520,
    this.maxHeight = 640,
  });

  final IconData icon;
  final String title;
  final String closeTooltip;
  final Widget child;

  /// Extra header buttons, left of the close button.
  final List<Widget> actions;
  final double maxWidth;
  final double maxHeight;

  /// Light dimming for `showDialog(barrierColor: …)`: the page must stay
  /// visible behind the glass, or the frost has nothing to show.
  static const barrier = Color(0x52000000);

  @override
  Widget build(BuildContext context) {
    final r = BorderRadius.circular(PhoenixRadius.xxl);
    return Dialog(
      backgroundColor: Colors.transparent,
      surfaceTintColor: Colors.transparent,
      shadowColor: Colors.transparent,
      elevation: 0,
      insetPadding: const EdgeInsets.all(40),
      child: ConstrainedBox(
        constraints: BoxConstraints(maxWidth: maxWidth, maxHeight: maxHeight),
        child: DecoratedBox(
          decoration: BoxDecoration(
            borderRadius: r,
            boxShadow: const [BoxShadow(color: Color(0x8C000000), blurRadius: 60, offset: Offset(0, 24))],
          ),
          child: ClipRRect(
            borderRadius: r,
            child: BackdropFilter(
              // Blur, then lift saturation, so the page's colours glow through
              // the frost instead of turning to grey mud.
              filter: ImageFilter.compose(
                outer: const ColorFilter.matrix(_WallpaperArt._saturate),
                inner: ImageFilter.blur(sigmaX: 36, sigmaY: 36, tileMode: TileMode.clamp),
              ),
              child: DecoratedBox(
                // Translucent smoke over the blurred page, a bright rim and a
                // highlight along the top edge: reads as a pane of glass.
                decoration: BoxDecoration(
                  borderRadius: r,
                  border: Border.all(color: const Color(0x33FFFFFF)),
                  gradient: const LinearGradient(
                    begin: Alignment.topCenter,
                    end: Alignment.bottomCenter,
                    colors: [Color(0x40FFFFFF), Color(0x14FFFFFF)],
                  ),
                ),
                child: DecoratedBox(
                  position: DecorationPosition.foreground,
                  decoration: BoxDecoration(
                    borderRadius: r,
                    gradient: const LinearGradient(
                      begin: Alignment.topCenter,
                      end: Alignment.bottomCenter,
                      stops: [0.0, 0.12],
                      colors: [Color(0x1FFFFFFF), Color(0x00FFFFFF)],
                    ),
                  ),
                  child: Column(
                  mainAxisSize: MainAxisSize.min,
                  crossAxisAlignment: CrossAxisAlignment.stretch,
                  children: [
                    Padding(
                      padding: const EdgeInsets.fromLTRB(22, 20, 16, 10),
                      child: Row(
                        children: [
                          Container(
                            width: 34,
                            height: 34,
                            decoration: BoxDecoration(
                              color: PhoenixColors.accentTint,
                              borderRadius: BorderRadius.circular(PhoenixRadius.md),
                            ),
                            child: Icon(icon, size: 18, color: const Color(0xFFFF8A6E)),
                          ),
                          const SizedBox(width: 12),
                          Expanded(
                            child: Text(
                              title,
                              style: const TextStyle(
                                color: PhoenixColors.textPrimary,
                                fontSize: PhoenixType.lead,
                                fontWeight: FontWeight.w700,
                                letterSpacing: -0.2,
                              ),
                            ),
                          ),
                          ...actions,
                          PhoenixGlassIconButton(
                            icon: Icons.close_rounded,
                            tooltip: closeTooltip,
                            onTap: () => Navigator.of(context).pop(),
                          ),
                        ],
                      ),
                    ),
                    Flexible(child: child),
                  ],
                ),
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }
}

/// Small round icon button for glass headers (close, refresh).
class PhoenixGlassIconButton extends StatefulWidget {
  const PhoenixGlassIconButton({super.key, required this.icon, required this.tooltip, this.onTap, this.child});

  final IconData icon;
  final String tooltip;

  /// Null = disabled.
  final VoidCallback? onTap;

  /// Replaces the icon (e.g. a progress spinner).
  final Widget? child;

  @override
  State<PhoenixGlassIconButton> createState() => _PhoenixGlassIconButtonState();
}

class _PhoenixGlassIconButtonState extends State<PhoenixGlassIconButton> {
  bool _hover = false;

  @override
  Widget build(BuildContext context) {
    final enabled = widget.onTap != null;
    return Tooltip(
      message: widget.tooltip,
      child: MouseRegion(
        cursor: enabled ? SystemMouseCursors.click : MouseCursor.defer,
        onEnter: (_) => setState(() => _hover = true),
        onExit: (_) => setState(() => _hover = false),
        child: GestureDetector(
          behavior: HitTestBehavior.opaque,
          onTap: widget.onTap,
          child: AnimatedContainer(
            duration: const Duration(milliseconds: 110),
            width: 34,
            height: 34,
            alignment: Alignment.center,
            decoration: BoxDecoration(
              borderRadius: BorderRadius.circular(PhoenixRadius.md),
              color: _hover && enabled ? const Color(0x14FFFFFF) : const Color(0x00FFFFFF),
            ),
            child: widget.child ??
                Icon(
                  widget.icon,
                  size: 18,
                  color: !enabled
                      ? PhoenixColors.textDim
                      : _hover
                          ? PhoenixColors.textPrimary
                          : PhoenixColors.textSecondary,
                ),
          ),
        ),
      ),
    );
  }
}

/// A screen's background: its artwork, heavily blurred and darkened, under the
/// whole page. Frosted [PhoenixGlass] surfaces take their colour from it, so
/// every screen is tinted by what it shows.
///
/// The art is decoded tiny (it is blurred anyway), blurred once and kept in a
/// [RepaintBoundary], so scrolling the page above never re-blurs it. A new
/// [imageUrl] cross-fades in.
class PhoenixWallpaper extends StatelessWidget {
  const PhoenixWallpaper({
    super.key,
    required this.child,
    this.imageUrl,
    this.tint = PhoenixColors.wallpaperEmber,
    this.embers = false,
  });

  final Widget child;

  /// Artwork to blur; null = a soft [tint] glow.
  final String? imageUrl;

  /// Glow colour when there is no artwork yet.
  final Color tint;

  /// A few static ember sparks near the top (Home only).
  final bool embers;

  @override
  Widget build(BuildContext context) {
    return ColoredBox(
      color: PhoenixColors.bg,
      child: Stack(
        fit: StackFit.expand,
        children: [
          RepaintBoundary(
            child: IgnorePointer(
              child: AnimatedSwitcher(
                duration: const Duration(milliseconds: 700),
                child: _WallpaperArt(key: ValueKey(imageUrl ?? tint.toARGB32()), url: imageUrl, tint: tint),
              ),
            ),
          ),
          const IgnorePointer(
            child: DecoratedBox(
              decoration: BoxDecoration(
                gradient: LinearGradient(
                  begin: Alignment.topCenter,
                  end: Alignment.bottomCenter,
                  // Bright art (snow, sky) must still end up a dark, tinted room.
                  stops: [0.0, 0.45, 1.0],
                  colors: [Color(0x80070709), Color(0xB8070709), Color(0xE0070709)],
                ),
              ),
            ),
          ),
          if (embers) const RepaintBoundary(child: IgnorePointer(child: PhoenixEmbers())),
          child,
        ],
      ),
    );
  }
}

class _WallpaperArt extends StatelessWidget {
  const _WallpaperArt({super.key, required this.url, required this.tint});

  /// 1.6x saturation (luma-preserving) colour matrix.
  static const _saturate = <double>[
    1.4721, -0.4290, -0.0430, 0, 0, //
    -0.1279, 1.1710, -0.0430, 0, 0, //
    -0.1279, -0.4290, 1.5570, 0, 0, //
    0, 0, 0, 1, 0,
  ];

  final String? url;
  final Color tint;

  @override
  Widget build(BuildContext context) {
    final glow = DecoratedBox(
      decoration: BoxDecoration(
        gradient: RadialGradient(
          center: const Alignment(-0.5, -0.9),
          radius: 1.1,
          colors: [tint.withValues(alpha: 0.55), tint.withValues(alpha: 0.0)],
        ),
      ),
    );
    final u = url;
    if (u == null) return SizedBox.expand(child: glow);
    return SizedBox.expand(
      child: Opacity(
        opacity: 0.85,
        child: ImageFiltered(
          // Blur, then push saturation so a pale image still yields its colour.
          imageFilter: ImageFilter.compose(
            outer: const ColorFilter.matrix(_saturate),
            inner: ImageFilter.blur(sigmaX: 60, sigmaY: 60, tileMode: TileMode.clamp),
          ),
          child: PhoenixNetworkImage(
            imageUrl: u,
            // Tiny decode: it is blurred to a colour field anyway.
            memCacheWidth: 96,
            fit: BoxFit.cover,
            errorWidget: (_, _, _) => glow,
          ),
        ),
      ),
    );
  }
}

/// A handful of tiny glowing ember sparks (static) behind the top of a screen.
class PhoenixEmbers extends StatelessWidget {
  const PhoenixEmbers({super.key});

  static const _sparks = [
    (0.12, 118.0, 4.0, 0.8),
    (0.31, 72.0, 3.0, 0.6),
    (0.47, 140.0, 2.0, 0.7),
    (0.63, 96.0, 3.0, 0.5),
    (0.79, 150.0, 4.0, 0.55),
    (0.88, 64.0, 2.0, 0.7),
  ];

  @override
  Widget build(BuildContext context) {
    return LayoutBuilder(
      builder: (context, c) => Stack(
        children: [
          for (final (x, y, size, opacity) in _sparks)
            Positioned(
              left: c.maxWidth * x,
              top: y,
              child: Opacity(
                opacity: opacity,
                child: Container(
                  width: size,
                  height: size,
                  decoration: const BoxDecoration(
                    shape: BoxShape.circle,
                    color: Color(0xFFFFB070),
                    boxShadow: [BoxShadow(color: Color(0xB3FF8A6E), blurRadius: 12, spreadRadius: 2)],
                  ),
                ),
              ),
            ),
        ],
      ),
    );
  }
}

/// Section label: a glowing ember dot + spaced capitals ("● FOR YOU").
class PhoenixEyebrow extends StatelessWidget {
  const PhoenixEyebrow(this.text, {super.key});

  final String text;

  @override
  Widget build(BuildContext context) {
    return Row(
      mainAxisSize: MainAxisSize.min,
      children: [
        Container(
          width: 6,
          height: 6,
          decoration: const BoxDecoration(
            shape: BoxShape.circle,
            color: PhoenixColors.accent,
            boxShadow: [BoxShadow(color: Color(0xE6EF4A3C), blurRadius: 10)],
          ),
        ),
        const SizedBox(width: 7),
        Text(
          text.toUpperCase(),
          style: const TextStyle(
            color: PhoenixColors.accent,
            fontSize: PhoenixType.micro,
            fontWeight: FontWeight.w700,
            letterSpacing: 1.6,
          ),
        ),
      ],
    );
  }
}
