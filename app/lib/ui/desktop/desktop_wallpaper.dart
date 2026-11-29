import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

/// Invisible widget a tab screen puts in its tree to choose its wallpaper
/// artwork (updated after the frame, never during build).
class SetShellWallpaper extends ConsumerStatefulWidget {
  const SetShellWallpaper({super.key, required this.tab, required this.url});

  /// The tab key, see [wallpaperKeyFor].
  final String tab;

  /// Artwork URL (null = the default glow).
  final String? url;

  @override
  ConsumerState<SetShellWallpaper> createState() => _SetShellWallpaperState();
}

class _SetShellWallpaperState extends ConsumerState<SetShellWallpaper> {
  void _push() {
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) ref.read(shellWallpaperProvider(widget.tab).notifier).show(widget.url);
    });
  }

  @override
  void initState() {
    super.initState();
    _push();
  }

  @override
  void didUpdateWidget(SetShellWallpaper old) {
    super.didUpdateWidget(old);
    if (old.url != widget.url || old.tab != widget.tab) _push();
  }

  @override
  Widget build(BuildContext context) => const SizedBox.shrink();
}

/// Artwork URL each top-level tab wants as its blurred wallpaper.
///
/// Keyed by [wallpaperKeyFor] so the tabs (kept alive side by side in the
/// shell's indexed stack) never overwrite each other's wallpaper.
class WallpaperNotifier extends Notifier<String?> {
  WallpaperNotifier(this.key);

  /// The tab this wallpaper belongs to (e.g. `/home`).
  final String key;

  @override
  String? build() => null;

  /// Sets the artwork (no-op when unchanged, so screens can call it from build).
  void show(String? url) {
    if (state != url) state = url;
  }
}

/// Wallpaper artwork per tab, see [WallpaperNotifier].
final shellWallpaperProvider =
    NotifierProvider.family<WallpaperNotifier, String?, String>(WallpaperNotifier.new);

/// Wallpaper key for a shell location: the top-level tab (`/home`, `/movies`…),
/// with the search results page kept apart from Home.
String wallpaperKeyFor(String location) {
  if (location.startsWith('/home/search')) return '/home/search';
  final parts = location.split('/').where((p) => p.isNotEmpty);
  return parts.isEmpty ? '/home' : '/${parts.first}';
}
