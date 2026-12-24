import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../features/diagnostics/application/error_report.dart';
import '../../features/update/application/update_providers.dart';
import '../../l10n/l10n.dart';
import '../../src/rust/api/diagnostics.dart' as diagnostics;
import '../../src/rust/api/types.dart' show ErrorLogStatusItem;
import '../desktop/desktop_settings_screen.dart' show TmdbAttribution, aboutCredits, projectUrl;
import '../theme/phoenix_theme.dart';
import 'tv_settings_rows.dart';
import 'tv_widgets.dart';

/// Settings → About on a TV: the app's card with the project's address to
/// read (a TV has no browser to open it in), the error log and the licenses
/// as rows, then the credits.
class TvAboutSettings extends ConsumerStatefulWidget {
  const TvAboutSettings({super.key});

  @override
  ConsumerState<TvAboutSettings> createState() => _TvAboutSettingsState();
}

class _TvAboutSettingsState extends ConsumerState<TvAboutSettings> {
  ErrorLogStatusItem? _log;
  String? _logNotice;

  @override
  void initState() {
    super.initState();
    errorLogRevision.addListener(_recount);
    _recount();
  }

  @override
  void dispose() {
    errorLogRevision.removeListener(_recount);
    super.dispose();
  }

  void _recount() {
    ErrorLogStatusItem? status;
    try {
      status = diagnostics.errorLogStatus();
    } catch (_) {
      status = null; // Not started: show no count.
    }
    if (mounted) setState(() => _log = status);
  }

  Future<void> _openLog() async {
    final l = context.l10n;
    // Clear also covers the app's own warnings, which aren't counted.
    final canClear = (_log?.entries ?? 0) > 0;
    final clear = await showTvSidePanel<bool>(
      context,
      width: 400,
      builder: (panelContext) => TvPanelBody(
        title: l.errorLogTitle,
        body: l.errorLogSubtitleTv,
        rows: [
          TvPanelRow(
            title: l.close,
            icon: Icons.close_rounded,
            autofocus: true,
            onPressed: () => Navigator.of(panelContext).pop(),
          ),
          if (canClear)
            TvPanelRow(
              title: l.errorLogClear,
              icon: Icons.delete_outline_rounded,
              iconColor: PhoenixColors.badRed,
              onPressed: () => Navigator.of(panelContext).pop(true),
            ),
        ],
      ),
    );
    if (clear != true || !mounted) return;
    try {
      diagnostics.clearErrorLog();
      _recount();
      setState(() => _logNotice = l.errorLogCleared);
    } catch (e) {
      setState(() => _logNotice = reportError('settings.log_clear', e, notify: false));
    }
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final version = ref.watch(appVersionProvider).value;
    final log = _log;
    const muted = TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body, height: 1.5);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Row(
          children: [
            ClipRRect(borderRadius: BorderRadius.circular(PhoenixRadius.xl), child: const PhoenixMark(size: 72)),
            const SizedBox(width: 20),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    ['Phoenix Player', ?version].join(' '),
                    style: const TextStyle(
                      color: PhoenixColors.textPrimary,
                      fontSize: PhoenixType.heading,
                      fontWeight: FontWeight.w700,
                    ),
                  ),
                  const SizedBox(height: 4),
                  Text(l.aboutTagline, style: muted),
                  Text(Uri.parse(projectUrl).replace(scheme: '').toString().substring(2), style: muted),
                ],
              ),
            ),
          ],
        ),
        const SizedBox(height: 18),
        TvActionRow(
          title: l.errorLogTitle,
          subtitle: _logNotice ?? (log == null ? null : l.errorLogCount(log.errors)),
          icon: Icons.receipt_long_rounded,
          onPressed: () => unawaited(_openLog()),
        ),
        const SizedBox(height: 10),
        TvActionRow(
          title: l.aboutLicenses,
          subtitle: l.aboutLicense,
          icon: Icons.description_outlined,
          onPressed: () => unawaited(showTvLicenses(context)),
        ),
        const SizedBox(height: 24),
        Text(
          l.aboutCreditsTitle,
          style: const TextStyle(
            color: PhoenixColors.textPrimary,
            fontSize: PhoenixType.lead,
            fontWeight: FontWeight.w700,
          ),
        ),
        const SizedBox(height: 8),
        for (final (name, role) in aboutCredits(l))
          Padding(
            padding: const EdgeInsets.symmetric(vertical: 4),
            child: Row(
              children: [
                SizedBox(
                  width: 180,
                  child: Text(
                    name,
                    style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.body),
                  ),
                ),
                Expanded(child: Text(role, style: muted)),
              ],
            ),
          ),
        const SizedBox(height: 16),
        const TmdbAttribution(),
        const SizedBox(height: 14),
        Text(l.aboutCopyright('2026'), style: muted),
      ],
    );
  }
}

/// The open-source licenses in a side panel: the packages, and OK opens one's
/// text. Flutter's own license page has text a remote can't scroll.
Future<void> showTvLicenses(BuildContext context) =>
    showTvSidePanel<void>(context, width: 480, builder: (_) => const _LicensePackages());

class _LicensePackages extends StatefulWidget {
  const _LicensePackages();

  @override
  State<_LicensePackages> createState() => _LicensePackagesState();
}

class _LicensePackagesState extends State<_LicensePackages> {
  late final Future<List<MapEntry<String, List<LicenseEntry>>>> _packages = _load();

  static Future<List<MapEntry<String, List<LicenseEntry>>>> _load() async {
    final byPackage = <String, List<LicenseEntry>>{};
    await for (final entry in LicenseRegistry.licenses) {
      for (final package in entry.packages) {
        byPackage.putIfAbsent(package, () => []).add(entry);
      }
    }
    return byPackage.entries.toList()..sort((a, b) => a.key.toLowerCase().compareTo(b.key.toLowerCase()));
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _PanelTitle(l.aboutLicenses),
        const SizedBox(height: 14),
        Expanded(
          child: FutureBuilder(
            future: _packages,
            builder: (context, snapshot) {
              final packages = snapshot.data;
              if (packages == null) {
                return const Center(child: CircularProgressIndicator(color: PhoenixColors.accent));
              }
              return TvListClip(
                child: ListView.separated(
                  clipBehavior: Clip.none,
                  padding: const EdgeInsets.symmetric(vertical: 4),
                  itemCount: packages.length,
                  separatorBuilder: (_, _) => const SizedBox(height: 8),
                  itemBuilder: (context, i) => TvPanelRow(
                    title: packages[i].key,
                    autofocus: i == 0,
                    onPressed: () => unawaited(
                      showTvSidePanel<void>(
                        context,
                        width: 640,
                        builder: (_) => _LicenseText(package: packages[i].key, entries: packages[i].value),
                      ),
                    ),
                  ),
                ),
              );
            },
          ),
        ),
        const SizedBox(height: 12),
        TvKeyHints(hints: [TvKeyHint(l.tvKeyOk, l.tvSettingsOpen), TvKeyHint(l.back, l.close)]),
      ],
    );
  }
}

/// One package's license text; Up and Down scroll it.
class _LicenseText extends StatefulWidget {
  const _LicenseText({required this.package, required this.entries});

  final String package;
  final List<LicenseEntry> entries;

  @override
  State<_LicenseText> createState() => _LicenseTextState();
}

class _LicenseTextState extends State<_LicenseText> {
  final _scroll = ScrollController();
  late final List<LicenseParagraph> _paragraphs = [for (final e in widget.entries) ...e.paragraphs];

  @override
  void dispose() {
    _scroll.dispose();
    super.dispose();
  }

  KeyEventResult _onKey(FocusNode _, KeyEvent event) {
    final by = switch (event.logicalKey) {
      LogicalKeyboardKey.arrowDown => 1,
      LogicalKeyboardKey.arrowUp => -1,
      _ => 0,
    };
    if (event is KeyUpEvent || by == 0) return KeyEventResult.ignored;
    tvScrollBy(_scroll, by * 180);
    return KeyEventResult.handled;
  }

  @override
  Widget build(BuildContext context) => Focus(
    autofocus: true,
    onKeyEvent: _onKey,
    child: Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _PanelTitle(widget.package),
        const SizedBox(height: 14),
        Expanded(
          child: ListView.builder(
            controller: _scroll,
            itemCount: _paragraphs.length,
            itemBuilder: (context, i) => Padding(
              padding: EdgeInsets.only(left: 16.0 * _paragraphs[i].indent.clamp(0, 6), bottom: 10),
              child: Text(
                _paragraphs[i].text,
                style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.body, height: 1.45),
              ),
            ),
          ),
        ),
        const SizedBox(height: 12),
        TvKeyHints(hints: [TvKeyHint(context.l10n.back, context.l10n.close)]),
      ],
    ),
  );
}

class _PanelTitle extends StatelessWidget {
  const _PanelTitle(this.text);

  final String text;

  @override
  Widget build(BuildContext context) => Text(
    text,
    maxLines: 2,
    overflow: TextOverflow.ellipsis,
    style: const TextStyle(color: PhoenixColors.textPrimary, fontSize: PhoenixType.heading, fontWeight: FontWeight.w700),
  );
}
