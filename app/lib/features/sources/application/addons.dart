import '../../../l10n/l10n.dart';
import '../../../src/rust/api/sources.dart' as sources_api;
import '../../browse/application/library_providers.dart';
import '../../diagnostics/application/error_report.dart';

/// An addon error as shown in Sources: a 404 means the address has no
/// Stremio manifest (only here; elsewhere a 404 is just a 404).
String addonErrorText(String reason) => reason.contains('404 Not Found')
    ? currentL10n.errorNoManifest
    // Nobody could be reached: the address may be wrong, too.
    : reason == currentL10n.loadErrorMessage
        ? currentL10n.errorAddonNoAnswer
        : reason;

/// What an address is added as in Settings → Sources & addons.
enum AddonKind {
  /// The addon's manifest says what it offers.
  stremio,

  /// Subtitles only, taken without asking the addon.
  subtitle;

  String label(AppLocalizations l) => switch (this) {
        stremio => l.sourceKindStremio,
        subtitle => l.sourceKindSubtitles,
      };

  /// Example of an address.
  String hint(AppLocalizations l) => switch (this) {
        stremio => l.sourceKindStremioHint('https://addon.example/manifest.json', 'stremio://…'),
        subtitle => 'https://subtitles-addon.example/manifest.json',
      };
}

/// What came of [addAddon], in the user's language.
typedef AddonResult = ({String message, bool added});

/// Checks the addon at [address] and adds it to the settings.
Future<AddonResult> addAddon(
  SettingsNotifier settings,
  AppLocalizations l, {
  required AddonKind kind,
  required String address,
}) async {
  final raw = address.trim();
  if (raw.isEmpty) return (message: l.enterProviderUrl, added: false);
  try {
    switch (kind) {
      case AddonKind.stremio:
        final info = await sources_api.inspectStremioAddon(url: raw);
        if (info.hasCatalog && !info.hasStream && !info.hasSubtitles) {
          // The catalog is chosen under Metadata source now.
          return (message: l.catalogAddonNotUsed, added: false);
        }
        final roles = <String>[];
        // A manifest that names nothing it offers is taken as a stream addon.
        if (info.hasStream || !info.hasSubtitles) {
          settings.addStreamAddon(info.baseUrl);
          roles.add(l.addonRoleStream);
        }
        if (info.hasSubtitles) {
          settings.addSubtitleAddon(info.baseUrl);
          roles.add(l.addonRoleSubtitles);
        }
        return (message: l.addedAddon(info.name, roles.join(', ')), added: true);
      case AddonKind.subtitle:
        settings.addSubtitleAddon(sources_api.normalizeCustomSourceUrl(kind: 'subtitle', url: raw));
        return (message: l.addedSubtitleAddon, added: true);
    }
  } catch (e) {
    final source = kind == AddonKind.stremio ? 'sources.manifest' : 'sources.validate';
    return (message: reportError(source, e, describe: addonErrorText, notify: false), added: false);
  }
}
