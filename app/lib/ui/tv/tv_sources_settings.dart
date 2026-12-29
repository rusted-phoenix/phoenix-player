import 'dart:async';

import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../app/close_own_route.dart';
import '../../features/browse/application/library_providers.dart';
import '../../features/browse/application/metadata_source.dart';
import '../../features/diagnostics/application/error_report.dart';
import '../../features/sources/application/addons.dart';
import '../../features/sources/presentation/metadata_source_panel.dart';
import '../../l10n/l10n.dart';
import '../../src/rust/api/phone_setup.dart' show PhoneSetupCard;
import '../../src/rust/api/types.dart';
import '../theme/phoenix_theme.dart';
import 'tv_phone_setup.dart';
import 'tv_settings_rows.dart';
import 'tv_theme.dart';
import 'tv_widgets.dart';

/// Settings → Sources & addons on a TV: add an addon, the installed ones (OK
/// removes one) and the metadata source, each as one row. Lists of addons are
/// imported on the phone page: a TV has no clipboard.
class TvSourcesSettings extends ConsumerStatefulWidget {
  const TvSourcesSettings({super.key});

  @override
  ConsumerState<TvSourcesSettings> createState() => _TvSourcesSettingsState();
}

class _TvSourcesSettingsState extends ConsumerState<TvSourcesSettings> {
  final _addRow = FocusNode(debugLabel: 'tv-add-addon');

  /// What the last change did, on the row that made it.
  String? _addonNotice;
  String? _tokenNotice;

  @override
  void dispose() {
    _addRow.dispose();
    super.dispose();
  }

  Future<void> _add() async {
    final added = await showTvSidePanel<String>(context, width: 480, builder: (_) => const _AddAddonPanel());
    if (added != null && mounted) setState(() => _addonNotice = added);
  }

  Future<void> _remove(String url, void Function(String) remove) async {
    final l = context.l10n;
    if (!await confirmTv(context, title: l.tvRemoveAddonTitle, body: url, confirm: l.removeSource)) return;
    if (!mounted) return;
    remove(url);
    setState(() => _addonNotice = null);
    // The row that had the focus is gone.
    _addRow.requestFocus();
  }

  Future<void> _ownToken() async {
    final notice = await showTvSidePanel<String>(context, width: 480, builder: (_) => const _OwnTokenPanel());
    if (notice != null && mounted) setState(() => _tokenNotice = notice);
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    final settings = ref.watch(settingsProvider);
    final notifier = ref.read(settingsProvider.notifier);
    final problem = metadataSourceProblem(ref, l);
    final hasOwnToken = ref.watch(ownTmdbTokenProvider);
    final streams = settings.streamAddons.length;

    Widget addon(String url, String kind, void Function(String) remove) => TvPanelRow(
      height: tvSettingsRowHeight,
      title: addonName(url),
      icon: Icons.extension_rounded,
      iconColor: TvColors.railLabel,
      subtitle: Text('$kind  ·  $url', maxLines: 1, overflow: TextOverflow.ellipsis),
      onPressed: () => unawaited(_remove(url, remove)),
    );

    final rows = [
      TvActionRow(
        focusNode: _addRow,
        title: l.tvAddAddon,
        subtitle: _addonNotice ?? (streams > 0 ? l.streamAddonsActive(streams) : l.tvNoAddons),
        icon: Icons.add_rounded,
        onPressed: () => unawaited(_add()),
      ),
      for (final url in settings.streamAddons) addon(url, l.badgeStremioStream, notifier.removeStreamAddon),
      for (final url in settings.subtitleAddons) addon(url, l.sourceKindSubtitles, notifier.removeSubtitleAddon),
      TvChoiceRow<MetadataSourceChoice>(
        title: l.metadataSourceTitle,
        subtitle: problem ?? l.metadataSourceHint,
        value: settings.metadataSource,
        options: MetadataSourceChoice.values,
        label: (c) => metadataSourceLabel(l, c),
        onChanged: (c) {
          setState(() => _tokenNotice = null);
          notifier.setMetadataSource(c);
        },
      ),
      if (settings.metadataSource == MetadataSourceChoice.tmdbOwnToken) ...[
        // Far too long for a remote: the phone pastes it.
        TvActionRow(
          title: l.tvOwnTokenTitle,
          subtitle: _tokenNotice ?? (hasOwnToken ? l.tmdbOwnTokenSaved : l.tmdbOwnTokenMissing),
          icon: Icons.qr_code_2_rounded,
          onPressed: () {
            setState(() => _tokenNotice = null);
            unawaited(showTvPhoneSetup(context, ref, card: PhoneSetupCard.tmdb));
          },
        ),
        // For networks where a phone can't reach the TV.
        TvActionRow(title: l.tvOwnTokenType, icon: Icons.key_rounded, onPressed: () => unawaited(_ownToken())),
      ],
    ];
    return Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        for (final (i, row) in rows.indexed) ...[if (i > 0) const SizedBox(height: 10), row],
      ],
    );
  }
}

/// An addon's row title: the host of its address, which is all a TV has room
/// for from across the room.
String addonName(String url) {
  final host = Uri.tryParse(url)?.host ?? '';
  return host.isEmpty ? url : host;
}

/// Asks for an addon's address; closes with what was added.
class _AddAddonPanel extends ConsumerStatefulWidget {
  const _AddAddonPanel();

  @override
  ConsumerState<_AddAddonPanel> createState() => _AddAddonPanelState();
}

class _AddAddonPanelState extends ConsumerState<_AddAddonPanel> {
  final _address = TextEditingController();
  AddonKind _kind = AddonKind.stremio;
  bool _busy = false;
  String? _error;

  @override
  void dispose() {
    _address.dispose();
    super.dispose();
  }

  Future<void> _add() async {
    if (_busy) return;
    setState(() {
      _busy = true;
      _error = null;
    });
    final result = await addAddon(
      ref.read(settingsProvider.notifier),
      context.l10n,
      kind: _kind,
      address: _address.text,
    );
    if (!mounted) return;
    if (result.added) {
      closeOwnRoute(context, result.message);
    } else {
      setState(() {
        _busy = false;
        _error = result.message;
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return TvPanelBody(
      title: l.tvAddAddon,
      body: l.noBuiltInSourcesNotice,
      rows: [
        Wrap(
          spacing: 8,
          runSpacing: 8,
          children: [
            for (final kind in AddonKind.values)
              TvChip(
                label: kind.label(l),
                active: kind == _kind,
                autofocus: kind == AddonKind.stremio,
                onPressed: () => setState(() => _kind = kind),
              ),
          ],
        ),
        PhoenixTextField(
          controller: _address,
          hintText: _kind.hint(l),
          height: 46,
          onSubmitted: (_) => unawaited(_add()),
        ),
        TvPanelRow(
          title: _busy ? l.checkingForUpdates : l.add,
          icon: Icons.add_rounded,
          onPressed: () => unawaited(_add()),
        ),
        if (_error != null) _PanelError(_error!),
      ],
    );
  }
}

/// The user's own TMDB token: enter, save, remove. Closes with the result.
class _OwnTokenPanel extends ConsumerStatefulWidget {
  const _OwnTokenPanel();

  @override
  ConsumerState<_OwnTokenPanel> createState() => _OwnTokenPanelState();
}

class _OwnTokenPanelState extends ConsumerState<_OwnTokenPanel> {
  final _token = TextEditingController();
  bool _busy = false;
  String? _error;

  @override
  void dispose() {
    _token.dispose();
    super.dispose();
  }

  Future<void> _save() async {
    if (_busy) return;
    setState(() {
      _busy = true;
      _error = null;
    });
    final result = await saveOwnTmdbToken(ref, context.l10n, _token.text);
    if (!mounted) return;
    if (result.saved) {
      closeOwnRoute(context, result.message);
    } else {
      setState(() {
        _busy = false;
        _error = result.message;
      });
    }
  }

  Future<void> _remove() async {
    final l = context.l10n;
    try {
      await ref.read(ownTmdbTokenProvider.notifier).clear();
      if (mounted) closeOwnRoute(context, l.tmdbOwnTokenMissing);
    } catch (e) {
      if (mounted) setState(() => _error = reportError('catalog.tmdb', e, notify: false));
    }
  }

  @override
  Widget build(BuildContext context) {
    final l = context.l10n;
    return TvPanelBody(
      title: l.tvOwnTokenTitle,
      body: l.tmdbOwnTokenHint,
      rows: [
        PhoenixTextField(
          controller: _token,
          hintText: l.tmdbOwnTokenPlaceholder,
          height: 46,
          obscureText: true,
          onSubmitted: (_) => unawaited(_save()),
        ),
        TvPanelRow(
          title: _busy ? l.checkingForUpdates : l.save,
          icon: Icons.check_rounded,
          autofocus: true,
          onPressed: () => unawaited(_save()),
        ),
        if (ref.watch(ownTmdbTokenProvider))
          TvPanelRow(
            title: l.tmdbOwnTokenRemove,
            icon: Icons.delete_outline_rounded,
            iconColor: PhoenixColors.badRed,
            onPressed: () => unawaited(_remove()),
          ),
        if (_error != null) _PanelError(_error!),
      ],
    );
  }
}

class _PanelError extends StatelessWidget {
  const _PanelError(this.text);

  final String text;

  @override
  Widget build(BuildContext context) => Text(
    text,
    style: const TextStyle(color: PhoenixColors.badRed, fontSize: PhoenixType.body, height: 1.45),
  );
}
