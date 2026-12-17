import 'dart:async';
import 'dart:io' show Platform;

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../src/rust/api/accounts.dart' as accounts;
import '../../../ui/mobile/mobile_platform.dart' show isMobileHost, openExternalLink;
import '../../../ui/theme/phoenix_focus.dart';
import '../../../ui/theme/phoenix_glass.dart';
import '../../../ui/theme/phoenix_theme.dart';
import '../application/accounts_providers.dart';
import '../../../l10n/l10n.dart';
import '../../diagnostics/application/error_report.dart';
import '../../diagnostics/presentation/phoenix_error_text.dart';

const _traktAppsUrl = 'https://trakt.tv/oauth/applications';
const _traktDesktopRedirectUri = 'http://127.0.0.1:43821/trakt/callback';
const _traktMobileRedirectUri = 'phoenix://trakt/callback';
const _traktMobileScheme = 'phoenix';
const _authChannel = MethodChannel('app.phoenix.player/auth');
const _osConsumersUrl = 'https://www.opensubtitles.com/consumers';
const _osSignUpUrl = 'https://www.opensubtitles.com/users/sign_up';

String get _traktRedirectUri => isMobileHost ? _traktMobileRedirectUri : _traktDesktopRedirectUri;

/// Settings → Accounts: Trakt.tv and OpenSubtitles.com cards.
class AccountsSettingsSection extends StatelessWidget {
  const AccountsSettingsSection({super.key});

  @override
  Widget build(BuildContext context) {
    return const Column(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        _TraktCard(),
        SizedBox(height: 12),
        _OpenSubtitlesCard(),
      ],
    );
  }
}

BoxDecoration _card() => phoenixPanelDecoration();

const _titleStyle = TextStyle(
  color: PhoenixColors.textPrimary,
  fontSize: PhoenixType.bodyLarge,
  fontWeight: FontWeight.w600,
);
const _bodyStyle = TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small, height: 1.45);

Widget _visibilityToggle({
  required bool visible,
  required String showTooltip,
  required String hideTooltip,
  required VoidCallback onPressed,
}) =>
    IconButton(
      tooltip: visible ? hideTooltip : showTooltip,
      padding: EdgeInsets.zero,
      constraints: const BoxConstraints.tightFor(width: 32, height: 32),
      visualDensity: VisualDensity.compact,
      icon: Icon(
        visible ? Icons.visibility_off_outlined : Icons.visibility_outlined,
        size: 16,
        color: PhoenixColors.textMuted,
      ),
      onPressed: onPressed,
    );

void _openUrl(String url) => unawaited(openExternalLink(url));

/// Where account secrets are kept (see `phoenix-secrets`): Android has no
/// keychain API we can reach from Rust and macOS would ask for keychain access
/// after every update (ADR 0031), so both use the app's private storage.
String _secretStoreName(AppLocalizations l) => !kIsWeb && (Platform.isAndroid || Platform.isMacOS)
    ? l.secretStoreAndroid
    : l.secretStoreKeychain;

class _AccountHeader extends StatelessWidget {
  const _AccountHeader({required this.icon, required this.title, required this.status, this.ok});

  final IconData icon;
  final String title;
  final String status;
  final bool? ok;

  @override
  Widget build(BuildContext context) {
    final color = ok == null
        ? PhoenixColors.textMuted
        : ok!
            ? PhoenixColors.healthyGreen
            : PhoenixColors.textMuted;
    return Row(
      children: [
        Container(
          width: 34,
          height: 34,
          decoration: BoxDecoration(
            color: PhoenixColors.accentTint,
            borderRadius: BorderRadius.circular(PhoenixRadius.md),
            border: Border.all(color: PhoenixColors.borderAccent),
          ),
          child: Icon(icon, size: 18, color: PhoenixColors.accent),
        ),
        const SizedBox(width: 12),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            children: [
              Text(title, style: _titleStyle),
              const SizedBox(height: 2),
              Row(
                children: [
                  Container(
                    width: 6,
                    height: 6,
                    decoration: BoxDecoration(shape: BoxShape.circle, color: color),
                  ),
                  const SizedBox(width: 6),
                  Flexible(
                    child: Text(
                      status,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: PhoenixType.small),
                    ),
                  ),
                ],
              ),
            ],
          ),
        ),
      ],
    );
  }
}

class _SmallButton extends StatelessWidget {
  const _SmallButton({
    required this.label,
    required this.onPressed,
    this.primary = false,
    this.busy = false,
  });

  final String label;
  final VoidCallback? onPressed;
  final bool primary;
  final bool busy;

  @override
  Widget build(BuildContext context) {
    final style = primary ? phoenixAccentButtonStyle() : phoenixOutlinedButtonStyle();
    final child = busy
        ? const SizedBox(
            width: 14,
            height: 14,
            child: CircularProgressIndicator(strokeWidth: 2, color: PhoenixColors.textPrimary),
          )
        : Text(label);
    final onTap = busy ? null : onPressed;
    return primary
        ? FilledButton(onPressed: onTap, style: style, child: child)
        : OutlinedButton(onPressed: onTap, style: style, child: child);
  }
}

class _HelperLink extends StatelessWidget {
  const _HelperLink({required this.label, required this.onTap, this.icon});

  final String label;
  final VoidCallback onTap;
  final IconData? icon;

  @override
  Widget build(BuildContext context) {
    return TvFocusable(
      onActivate: onTap,
      radius: PhoenixRadius.xs,
      child: MouseRegion(
        cursor: SystemMouseCursors.click,
        child: GestureDetector(
          onTap: onTap,
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                label,
                style: const TextStyle(
                  color: PhoenixColors.accent,
                  fontSize: PhoenixType.small,
                  fontWeight: FontWeight.w500,
                ),
              ),
              if (icon != null) ...[
                const SizedBox(width: 3),
                Icon(icon, size: 12.5, color: PhoenixColors.accent),
              ],
            ],
          ),
        ),
      ),
    );
  }
}

// ------------------------------------------------------------------------- Trakt

class _TraktCard extends ConsumerStatefulWidget {
  const _TraktCard();

  @override
  ConsumerState<_TraktCard> createState() => _TraktCardState();
}

class _TraktCardState extends ConsumerState<_TraktCard> {
  final _clientId = TextEditingController();
  bool _editingKeys = false;
  bool _busy = false;
  String? _notice;

  @override
  void dispose() {
    _clientId.dispose();
    super.dispose();
  }

  Future<bool> _saveClientId() async {
    final id = _clientId.text.trim();
    if (id.isEmpty) {
      setState(() => _notice = context.l10n.enterTraktClientId);
      return false;
    }
    setState(() {
      _busy = true;
      _notice = null;
    });
    try {
      await accounts.traktSaveClientId(clientId: id);
      _clientId.clear();
      ref.invalidate(traktStatusProvider);
      if (mounted) {
        setState(() {
          _editingKeys = false;
          _notice = context.l10n.traktClientIdSaved(_secretStoreName(context.l10n));
        });
      }
      return true;
    } catch (e) {
      if (mounted) setState(() => _notice = context.l10n.couldNotSaveClientId(friendlyAccountError(e, operation: 'accounts.save')));
      return false;
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _saveAndConnect() async {
    final ok = await _saveClientId();
    if (ok && mounted) {
      await _connect();
    }
  }

  Future<void> _clearClientId() async {
    setState(() {
      _busy = true;
      _notice = null;
    });
    try {
      await accounts.traktClearClientId();
      ref.invalidate(traktStatusProvider);
      if (mounted) {
        setState(() {
          _editingKeys = false;
          _notice = context.l10n.traktClientIdRemoved;
        });
      }
    } catch (e) {
      if (mounted) setState(() => _notice = context.l10n.couldNotClearClientId(friendlyAccountError(e, operation: 'accounts.clear')));
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _connect() async {
    final connected = await showDialog<bool>(
      context: context,
      barrierDismissible: false,
      builder: (_) => const _TraktConnectDialog(),
    );
    ref.invalidate(traktStatusProvider);
    if (connected == true) await _sync();
  }

  Future<void> _sync() async {
    setState(() {
      _busy = true;
      _notice = null;
    });
    try {
      final report = await runTraktSync(ref);
      if (mounted) setState(() => _notice = describeTraktSync(report));
    } catch (e) {
      if (mounted) setState(() => _notice = context.l10n.syncFailed(friendlyAccountError(e, operation: 'accounts.sync')));
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _disconnect() async {
    setState(() => _busy = true);
    try {
      await accounts.traktDisconnect();
      if (mounted) setState(() => _notice = context.l10n.traktDisconnected);
    } catch (e) {
      if (mounted) setState(() => _notice = context.l10n.disconnectFailed(friendlyAccountError(e, operation: 'accounts.sign_out')));
    } finally {
      ref.invalidate(traktStatusProvider);
      if (mounted) setState(() => _busy = false);
    }
  }

  void _copyRedirectUri() {
    final uri = _traktRedirectUri;
    unawaited(Clipboard.setData(ClipboardData(text: uri)));
    setState(() => _notice = context.l10n.copiedRedirectUri(uri));
  }

  @override
  Widget build(BuildContext context) {
    final status = ref.watch(traktStatusProvider);
    final s = status.value;
    final configured = s?.configured ?? false;
    final connected = s?.connected ?? false;
    final customKeys = s?.customKeys ?? false;
    final showKeySetup = !status.isLoading && !connected && (!configured || _editingKeys);

    final l = context.l10n;
    final statusText = status.isLoading
        ? l.statusChecking
        : status.hasError
            ? l.statusUnavailable
            : connected
                ? l.connectedAs(s!.username ?? l.traktUser)
                : configured
                    ? l.readyToConnect
                    : l.notSetUp;

    return Container(
      padding: const EdgeInsets.all(18),
      decoration: _card(),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _AccountHeader(
            icon: Icons.sync_rounded,
            title: 'Trakt.tv',
            status: statusText,
            ok: connected ? true : (configured ? false : null),
          ),
          const SizedBox(height: 12),
          Text(
            l.traktDescription,
            style: _bodyStyle,
          ),
          if (connected) ...[
            const SizedBox(height: 14),
            Row(
              children: [
                _SmallButton(label: l.syncNow, primary: true, busy: _busy, onPressed: _sync),
                const SizedBox(width: 8),
                _SmallButton(label: l.disconnect, onPressed: _busy ? null : _disconnect),
                const SizedBox(width: 12),
                if (_notice != null)
                  Expanded(
                    child: Text(
                      _notice!,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                    ),
                  ),
              ],
            ),
          ] else if (configured && !showKeySetup) ...[
            const SizedBox(height: 14),
            Row(
              children: [
                _SmallButton(label: l.connectTrakt, primary: true, busy: _busy, onPressed: _connect),
                const SizedBox(width: 8),
                _SmallButton(
                  label: l.editClientId,
                  onPressed: _busy ? null : () => setState(() => _editingKeys = true),
                ),
                const SizedBox(width: 12),
                if (_notice != null)
                  Expanded(
                    child: Text(
                      _notice!,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                    ),
                  ),
              ],
            ),
          ] else if (showKeySetup) ...[
            const SizedBox(height: 14),
            Container(
              padding: const EdgeInsets.all(14),
              decoration: BoxDecoration(
                color: const Color(0x0AFFFFFF),
                borderRadius: BorderRadius.circular(PhoenixRadius.md),
                border: Border.all(color: PhoenixColors.borderSubtle),
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Text(
                    l.traktSetupHint(_traktRedirectUri, _secretStoreName(l)),
                    style: _bodyStyle,
                  ),
                  const SizedBox(height: 8),
                  Wrap(
                    spacing: 14,
                    runSpacing: 6,
                    children: [
                      _HelperLink(
                        label: l.createTraktApp,
                        icon: Icons.open_in_new_rounded,
                        onTap: () => _openUrl(_traktAppsUrl),
                      ),
                      _HelperLink(
                        label: l.copyRedirectUri,
                        icon: Icons.content_copy_rounded,
                        onTap: _copyRedirectUri,
                      ),
                    ],
                  ),
                  const SizedBox(height: 12),
                  PhoenixTextField(
                    controller: _clientId,
                    hintText: l.clientId,
                    onSubmitted: (_) => _saveAndConnect(),
                  ),
                  const SizedBox(height: 12),
                  Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    children: [
                      _SmallButton(
                        label: l.saveAndConnect,
                        primary: true,
                        busy: _busy,
                        onPressed: _saveAndConnect,
                      ),
                      _SmallButton(
                        label: l.saveClientId,
                        onPressed: _busy ? null : _saveClientId,
                      ),
                      if (configured)
                        TextButton(
                          style: phoenixTextButtonStyle(foregroundColor: PhoenixColors.textMuted),
                          onPressed: _busy
                              ? null
                              : () => setState(() {
                                    _editingKeys = false;
                                    _notice = null;
                                  }),
                          child: Text(l.cancel),
                        ),
                      if (customKeys)
                        TextButton(
                          style: phoenixTextButtonStyle(foregroundColor: PhoenixColors.textMuted),
                          onPressed: _busy ? null : _clearClientId,
                          child: Text(l.clearSavedId),
                        ),
                    ],
                  ),
                ],
              ),
            ),
            if (_notice != null) ...[
              const SizedBox(height: 8),
              Text(_notice!, style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small)),
            ],
          ],
        ],
      ),
    );
  }
}

/// PKCE browser sign-in dialog:
/// - Desktop (Windows/macOS): binds `127.0.0.1:43821`, opens `auth.trakt.tv`,
///   and awaits the loopback callback automatically.
/// - iOS: opens Apple's `ASWebAuthenticationSession` with scheme `phoenix`.
/// - Android: opens the browser and listens for the `phoenix://trakt/callback`
///   intent forwarded from `MainActivity`.
/// Pops `true` when connected.
class _TraktConnectDialog extends StatefulWidget {
  const _TraktConnectDialog();

  @override
  State<_TraktConnectDialog> createState() => _TraktConnectDialogState();
}

class _TraktConnectDialogState extends State<_TraktConnectDialog> with WidgetsBindingObserver {
  String? _authorizeUrl;
  String? _error;
  bool _finishing = false;
  bool _succeeded = false;

  bool get _isIos => !kIsWeb && Platform.isIOS;
  bool get _isAndroid => !kIsWeb && Platform.isAndroid;

  @override
  void initState() {
    super.initState();
    if (_isAndroid) {
      WidgetsBinding.instance.addObserver(this);
      _authChannel.setMethodCallHandler(_onNativeAuthCall);
    }
    unawaited(_begin());
  }

  @override
  void dispose() {
    if (_isAndroid) {
      WidgetsBinding.instance.removeObserver(this);
      _authChannel.setMethodCallHandler(null);
    }
    if (!_succeeded) {
      if (_isIos) {
        unawaited(_authChannel.invokeMethod<void>('cancelWebAuth').catchError((_) {}));
      }
      try {
        accounts.traktCancelAuth();
      } catch (_) {}
    }
    super.dispose();
  }

  @override
  void didChangeAppLifecycleState(AppLifecycleState state) {
    if (_isAndroid && state == AppLifecycleState.resumed && !_finishing && !_succeeded) {
      unawaited(_checkPendingAndroidCallback());
    }
  }

  Future<dynamic> _onNativeAuthCall(MethodCall call) async {
    if (call.method == 'onAuthCallback' && call.arguments is String) {
      await _finishMobileCallback(call.arguments as String);
    }
  }

  Future<void> _checkPendingAndroidCallback() async {
    try {
      final url = await _authChannel.invokeMethod<String>('consumePendingAuthCallback');
      if (url != null && url.isNotEmpty) {
        await _finishMobileCallback(url);
      }
    } catch (_) {}
  }

  Future<void> _finishMobileCallback(String callbackUrl) async {
    if (_finishing || _succeeded || !mounted) return;
    setState(() {
      _finishing = true;
      _error = null;
    });
    try {
      await accounts.traktFinishMobileAuth(callbackUrl: callbackUrl);
      _succeeded = true;
      if (mounted) Navigator.of(context).pop(true);
    } catch (e) {
      if (mounted) {
        setState(() {
          _finishing = false;
          _error = friendlyAccountError(e, operation: 'accounts.sign_in');
        });
      }
    }
  }

  Future<void> _begin() async {
    try {
      if (_isIos) {
        final start = await accounts.traktStartMobileAuth();
        if (!mounted) return;
        setState(() => _authorizeUrl = start.authorizeUrl);
        final callbackUrl = await _authChannel.invokeMethod<String>('webAuth', {
          'url': start.authorizeUrl,
          'scheme': _traktMobileScheme,
        });
        if (!mounted) return;
        if (callbackUrl == null || callbackUrl.isEmpty) {
          Navigator.of(context).pop(false);
          return;
        }
        await _finishMobileCallback(callbackUrl);
        return;
      }

      if (_isAndroid) {
        final start = await accounts.traktStartMobileAuth();
        if (!mounted) return;
        setState(() => _authorizeUrl = start.authorizeUrl);
        _openUrl(start.authorizeUrl);
        return;
      }

      // Desktop (Windows / macOS): one-shot loopback listener on 127.0.0.1:43821.
      final start = await accounts.traktStartDesktopAuth();
      if (!mounted) return;
      setState(() => _authorizeUrl = start.authorizeUrl);
      _openUrl(start.authorizeUrl);

      await accounts.traktWaitDesktopAuth();
      _succeeded = true;
      if (mounted) Navigator.of(context).pop(true);
    } on PlatformException catch (e) {
      if (!mounted) return;
      if (e.code == 'CANCELLED') {
        Navigator.of(context).pop(false);
        return;
      }
      final shown = e.message ?? context.l10n.traktSignInFailed;
      logError('accounts.sign_in', e);
      setState(() => _error = shown);
    } catch (e) {
      if (!mounted) return;
      final msg = friendlyAccountError(e, operation: 'accounts.sign_in');
      if (msg.contains('was cancelled')) {
        Navigator.of(context).pop(false);
        return;
      }
      setState(() => _error = msg);
    }
  }

  void _openAgain() {
    final url = _authorizeUrl;
    if (url != null) _openUrl(url);
  }

  void _cancel() {
    if (_isIos) {
      unawaited(_authChannel.invokeMethod<void>('cancelWebAuth').catchError((_) {}));
    }
    try {
      accounts.traktCancelAuth();
    } catch (_) {}
    if (mounted) Navigator.of(context).pop(false);
  }

  @override
  Widget build(BuildContext context) {
    final url = _authorizeUrl;
    return PhoenixGlassAlert(
      title: Text(context.l10n.connectTrakt, style: _titleStyle),
      content: SizedBox(
        width: 380,
        child: _error != null
            ? PhoenixErrorText(_error!)
            : Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    _finishing
                        ? context.l10n.traktCompleting
                        : context.l10n.traktApproveInBrowser,
                    style: _bodyStyle,
                  ),
                  const SizedBox(height: 16),
                  Row(
                    children: [
                      const SizedBox(
                        width: 14,
                        height: 14,
                        child: CircularProgressIndicator(
                          strokeWidth: 1.8,
                          color: PhoenixColors.accent,
                        ),
                      ),
                      const SizedBox(width: 10),
                      Expanded(
                        child: Text(
                          _finishing
                              ? context.l10n.traktExchangingToken
                              : context.l10n.traktWaitingForBrowser,
                          style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                        ),
                      ),
                    ],
                  ),
                ],
              ),
      ),
      actions: [
        TextButton(
          style: phoenixTextButtonStyle(height: 34),
          onPressed: _cancel,
          child: Text(_error != null ? context.l10n.close : context.l10n.cancel),
        ),
        if (url != null && _error == null && !_isIos && !_finishing)
          FilledButton(
            style: phoenixAccentButtonStyle(height: 34),
            onPressed: _openAgain,
            child: Text(context.l10n.openBrowserAgain),
          ),
      ],
    );
  }
}

// ---------------------------------------------------------------- OpenSubtitles

class _OpenSubtitlesCard extends ConsumerStatefulWidget {
  const _OpenSubtitlesCard();

  @override
  ConsumerState<_OpenSubtitlesCard> createState() => _OpenSubtitlesCardState();
}

class _OpenSubtitlesCardState extends ConsumerState<_OpenSubtitlesCard> {
  final _user = TextEditingController();
  final _pass = TextEditingController();
  final _apiKey = TextEditingController();
  bool _showApiKey = false;
  bool _busy = false;
  String? _notice;

  @override
  void initState() {
    super.initState();
    // Always fetch the latest daily download quota when Settings → Accounts opens.
    Future.microtask(() {
      if (mounted) ref.invalidate(openSubtitlesStatusProvider);
    });
  }

  @override
  void dispose() {
    _user.dispose();
    _pass.dispose();
    _apiKey.dispose();
    super.dispose();
  }

  Future<void> _saveApiKeyOnly() async {
    final enteredKey = _apiKey.text.trim();
    if (enteredKey.isEmpty) {
      setState(
        () => _notice = context.l10n.enterOsApiKey,
      );
      return;
    }
    setState(() {
      _busy = true;
      _notice = null;
    });
    try {
      await accounts.opensubtitlesSaveApiKey(apiKey: enteredKey);
      _apiKey.clear();
      ref.invalidate(openSubtitlesStatusProvider);
      if (mounted) {
        setState(() => _notice = context.l10n.osApiKeySaved);
      }
    } catch (e) {
      if (mounted) setState(() => _notice = context.l10n.couldNotSaveApiKey(friendlyAccountError(e, operation: 'accounts.save')));
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _login(accounts.OpenSubtitlesStatusItem? current) async {
    final user = _user.text.trim();
    final pass = _pass.text;
    final enteredKey = _apiKey.text.trim();
    if (user.isEmpty || pass.isEmpty) {
      setState(() => _notice = context.l10n.enterOsLogin);
      return;
    }
    final hasKeyAlready = current?.configured ?? false;
    if (enteredKey.isEmpty && !hasKeyAlready) {
      setState(
        () => _notice = context.l10n.enterOsApiKey,
      );
      return;
    }
    setState(() {
      _busy = true;
      _notice = null;
    });
    try {
      await accounts.opensubtitlesLogin(
        username: user,
        password: pass,
        apiKey: enteredKey.isEmpty ? null : enteredKey,
      );
      _pass.clear();
      _apiKey.clear();
      ref.invalidate(openSubtitlesStatusProvider);
    } catch (e) {
      if (mounted) setState(() => _notice = context.l10n.signInFailed(friendlyAccountError(e, operation: 'accounts.sign_in')));
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _logout() async {
    setState(() => _busy = true);
    try {
      await accounts.opensubtitlesLogout();
    } catch (e) {
      if (mounted) setState(() => _notice = context.l10n.signOutFailed(friendlyAccountError(e, operation: 'accounts.sign_out')));
    } finally {
      ref.invalidate(openSubtitlesStatusProvider);
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _clearApiKey() async {
    setState(() {
      _busy = true;
      _notice = null;
    });
    try {
      await accounts.opensubtitlesClearApiKey();
      if (mounted) setState(() => _notice = context.l10n.osApiKeyRemoved);
    } catch (e) {
      if (mounted) setState(() => _notice = context.l10n.couldNotClearKey(friendlyAccountError(e, operation: 'accounts.clear')));
    } finally {
      ref.invalidate(openSubtitlesStatusProvider);
      if (mounted) setState(() => _busy = false);
    }
  }

  @override
  Widget build(BuildContext context) {
    final status = ref.watch(openSubtitlesStatusProvider);
    final s = status.value;
    final initialLoading = status.isLoading && !status.hasValue;
    final configured = s?.configured ?? false;
    final signedIn = s?.signedIn ?? false;
    final customApiKey = s?.customApiKey ?? false;
    final hasBuildKey = s?.hasBuildKey ?? false;
    final l = context.l10n;
    final quota = s == null
        ? ''
        : s.remainingDownloads != null
            ? ' · ${l.osDownloadsLeft(s.remainingDownloads!, s.allowedDownloads)}'
            : s.allowedDownloads > 0
                ? ' · ${l.osDownloadsPerDay(s.allowedDownloads)}'
                : '';
    final guestStatus = s == null
        ? l.osGuestActive
        : s.remainingDownloads != null
            ? '${l.osGuestActive} · ${l.osDownloadsLeft(s.remainingDownloads!, s.allowedDownloads)}'
            : s.allowedDownloads > 0
                ? l.osGuestActivePerDay(s.allowedDownloads)
                : l.osGuestActive;
    final statusText = initialLoading
        ? l.statusChecking
        : status.hasError && !status.hasValue
            ? l.statusUnavailable
            : signedIn
                ? '${l.signedInAs(s!.username ?? '')}${s.vip ? ' (VIP)' : ''}$quota'
                : configured
                    ? guestStatus
                    : l.osOptionalKeyless;
    final apiKeyHint = customApiKey
        ? l.osApiKeyHintSaved
        : hasBuildKey
            ? l.osApiKeyHintBuildDefault
            : l.osApiKeyHintGet;

    return Container(
      padding: const EdgeInsets.all(18),
      decoration: _card(),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          _AccountHeader(
            icon: Icons.closed_caption_outlined,
            title: 'OpenSubtitles.com',
            status: statusText,
            ok: (signedIn || configured) ? true : null,
          ),
          const SizedBox(height: 12),
          Text(
            l.osDescription(_secretStoreName(l)),
            style: _bodyStyle,
          ),
          if (!initialLoading) ...[
            const SizedBox(height: 14),
            if (!signedIn) ...[
              Row(
                children: [
                  Expanded(
                    child: PhoenixTextField(
                      controller: _user,
                      hintText: l.username,
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: PhoenixTextField(
                      controller: _pass,
                      hintText: l.password,
                      obscureText: true,
                      onSubmitted: (_) => _login(s),
                    ),
                  ),
                ],
              ),
              const SizedBox(height: 8),
              PhoenixTextField(
                controller: _apiKey,
                hintText: apiKeyHint,
                obscureText: !_showApiKey,
                onSubmitted: (_) => _login(s),
                suffixIcon: _visibilityToggle(
                  visible: _showApiKey,
                  showTooltip: l.showApiKey,
                  hideTooltip: l.hideApiKey,
                  onPressed: () => setState(() => _showApiKey = !_showApiKey),
                ),
              ),
              const SizedBox(height: 10),
              Wrap(
                spacing: 8,
                runSpacing: 8,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  _SmallButton(
                    label: l.signIn,
                    primary: true,
                    busy: _busy,
                    onPressed: () => _login(s),
                  ),
                  _SmallButton(
                    label: l.saveKey,
                    busy: _busy,
                    onPressed: _saveApiKeyOnly,
                  ),
                ],
              ),
              const SizedBox(height: 10),
              Wrap(
                spacing: 14,
                runSpacing: 6,
                crossAxisAlignment: WrapCrossAlignment.center,
                children: [
                  _HelperLink(
                    label: l.getFreeApiKey,
                    icon: Icons.open_in_new_rounded,
                    onTap: () => _openUrl(_osConsumersUrl),
                  ),
                  _HelperLink(
                    label: l.createAccount,
                    icon: Icons.open_in_new_rounded,
                    onTap: () => _openUrl(_osSignUpUrl),
                  ),
                  if (customApiKey)
                    TvFocusable(
                      onActivate: _busy ? null : _clearApiKey,
                      radius: PhoenixRadius.xs,
                      child: MouseRegion(
                        cursor: SystemMouseCursors.click,
                        child: GestureDetector(
                          onTap: _busy ? null : _clearApiKey,
                          child: Text(
                            l.forgetApiKey,
                            style: TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small),
                          ),
                        ),
                      ),
                    ),
                ],
              ),
            ] else
              Row(
                children: [
                  _SmallButton(label: l.signOut, busy: _busy, onPressed: _logout),
                ],
              ),
            if (_notice != null) ...[
              const SizedBox(height: 8),
              Text(_notice!, style: const TextStyle(color: PhoenixColors.textMuted, fontSize: PhoenixType.small)),
            ],
          ],
        ],
      ),
    );
  }
}
