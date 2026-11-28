import 'dart:async';
import 'dart:io' show Platform;

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:flutter/services.dart';
import 'package:flutter_riverpod/flutter_riverpod.dart';
import 'package:material_ui/material_ui.dart';

import '../../../src/rust/api/accounts.dart' as accounts;
import '../../../ui/mobile/mobile_platform.dart' show isMobileHost, openExternalLink;
import '../../../ui/theme/phoenix_theme.dart';
import '../application/accounts_providers.dart';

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

BoxDecoration _card() => BoxDecoration(
      color: PhoenixColors.bgElevated,
      borderRadius: BorderRadius.circular(11),
      border: Border.all(color: PhoenixColors.borderSubtle),
    );

const _titleStyle = TextStyle(
  color: PhoenixColors.textPrimary,
  fontSize: 14,
  fontWeight: FontWeight.w600,
);
const _bodyStyle = TextStyle(color: PhoenixColors.textSecondary, fontSize: 12.5, height: 1.45);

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
/// keychain API we can reach from Rust, so it uses the app's private storage.
String get _secretStoreName => !kIsWeb && Platform.isAndroid
    ? "Phoenix's private app storage"
    : 'your OS keychain';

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
            color: const Color(0x1FEF4A3C),
            borderRadius: BorderRadius.circular(9),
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
                      style: const TextStyle(color: PhoenixColors.textSecondary, fontSize: 12),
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
    return MouseRegion(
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
                fontSize: 12,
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
      setState(() => _notice = 'Enter your Trakt Client ID.');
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
          _notice = 'Trakt Client ID saved to $_secretStoreName';
        });
      }
      return true;
    } catch (e) {
      if (mounted) setState(() => _notice = 'Could not save Client ID: ${friendlyAccountError(e)}');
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
          _notice = 'Removed saved Trakt Client ID';
        });
      }
    } catch (e) {
      if (mounted) setState(() => _notice = 'Could not clear Client ID: ${friendlyAccountError(e)}');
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
      if (mounted) setState(() => _notice = 'Sync failed: ${friendlyAccountError(e)}');
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _disconnect() async {
    setState(() => _busy = true);
    try {
      await accounts.traktDisconnect();
      if (mounted) setState(() => _notice = 'Disconnected from Trakt');
    } catch (e) {
      if (mounted) setState(() => _notice = 'Disconnect failed: ${friendlyAccountError(e)}');
    } finally {
      ref.invalidate(traktStatusProvider);
      if (mounted) setState(() => _busy = false);
    }
  }

  void _copyRedirectUri() {
    final uri = _traktRedirectUri;
    unawaited(Clipboard.setData(ClipboardData(text: uri)));
    setState(() => _notice = 'Copied redirect URI: $uri');
  }

  @override
  Widget build(BuildContext context) {
    final status = ref.watch(traktStatusProvider);
    final s = status.value;
    final configured = s?.configured ?? false;
    final connected = s?.connected ?? false;
    final customKeys = s?.customKeys ?? false;
    final showKeySetup = !status.isLoading && !connected && (!configured || _editingKeys);

    final statusText = status.isLoading
        ? 'Checking…'
        : status.hasError
            ? 'Unavailable'
            : connected
                ? 'Connected as ${s!.username ?? 'Trakt user'}'
                : configured
                    ? 'Ready to connect'
                    : 'Not set up';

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
          const Text(
            'Scrobbles what you watch, and keeps Favorites ↔ your Trakt watchlist and '
            'Watched movies & episodes ↔ your Trakt history in sync (additive, nothing is deleted).',
            style: _bodyStyle,
          ),
          if (connected) ...[
            const SizedBox(height: 14),
            Row(
              children: [
                _SmallButton(label: 'Sync now', primary: true, busy: _busy, onPressed: _sync),
                const SizedBox(width: 8),
                _SmallButton(label: 'Disconnect', onPressed: _busy ? null : _disconnect),
                const SizedBox(width: 12),
                if (_notice != null)
                  Expanded(
                    child: Text(
                      _notice!,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(color: PhoenixColors.textMuted, fontSize: 12),
                    ),
                  ),
              ],
            ),
          ] else if (configured && !showKeySetup) ...[
            const SizedBox(height: 14),
            Row(
              children: [
                _SmallButton(label: 'Connect Trakt', primary: true, busy: _busy, onPressed: _connect),
                const SizedBox(width: 8),
                _SmallButton(
                  label: 'Edit Client ID',
                  onPressed: _busy ? null : () => setState(() => _editingKeys = true),
                ),
                const SizedBox(width: 12),
                if (_notice != null)
                  Expanded(
                    child: Text(
                      _notice!,
                      overflow: TextOverflow.ellipsis,
                      style: const TextStyle(color: PhoenixColors.textMuted, fontSize: 12),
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
                borderRadius: BorderRadius.circular(9),
                border: Border.all(color: PhoenixColors.borderSubtle),
              ),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  Text(
                    'Create a free Trakt OAuth app (PKCE — no Client Secret needed) and paste '
                    'your Client ID below. Redirect URI: $_traktRedirectUri. '
                    'Stored securely in $_secretStoreName.',
                    style: _bodyStyle,
                  ),
                  const SizedBox(height: 8),
                  Wrap(
                    spacing: 14,
                    runSpacing: 6,
                    children: [
                      _HelperLink(
                        label: 'Create Trakt app',
                        icon: Icons.open_in_new_rounded,
                        onTap: () => _openUrl(_traktAppsUrl),
                      ),
                      _HelperLink(
                        label: 'Copy Redirect URI',
                        icon: Icons.content_copy_rounded,
                        onTap: _copyRedirectUri,
                      ),
                    ],
                  ),
                  const SizedBox(height: 12),
                  PhoenixTextField(
                    controller: _clientId,
                    hintText: 'Client ID',
                    onSubmitted: (_) => _saveAndConnect(),
                  ),
                  const SizedBox(height: 12),
                  Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    crossAxisAlignment: WrapCrossAlignment.center,
                    children: [
                      _SmallButton(
                        label: 'Save & Connect',
                        primary: true,
                        busy: _busy,
                        onPressed: _saveAndConnect,
                      ),
                      _SmallButton(
                        label: 'Save Client ID',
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
                          child: const Text('Cancel'),
                        ),
                      if (customKeys)
                        TextButton(
                          style: phoenixTextButtonStyle(foregroundColor: PhoenixColors.textMuted),
                          onPressed: _busy ? null : _clearClientId,
                          child: const Text('Clear saved ID'),
                        ),
                    ],
                  ),
                ],
              ),
            ),
            if (_notice != null) ...[
              const SizedBox(height: 8),
              Text(_notice!, style: const TextStyle(color: PhoenixColors.textMuted, fontSize: 12)),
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
          _error = friendlyAccountError(e);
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
      setState(() => _error = e.message ?? 'Trakt sign-in failed.');
    } catch (e) {
      if (!mounted) return;
      final msg = friendlyAccountError(e);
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
    return AlertDialog(
      backgroundColor: const Color(0xFF101116),
      surfaceTintColor: Colors.transparent,
      shape: RoundedRectangleBorder(
        borderRadius: BorderRadius.circular(14),
        side: const BorderSide(color: PhoenixColors.borderMedium),
      ),
      title: const Text('Connect Trakt', style: _titleStyle),
      content: SizedBox(
        width: 380,
        child: _error != null
            ? Text(_error!, style: const TextStyle(color: PhoenixColors.badRed, fontSize: 13))
            : Column(
                mainAxisSize: MainAxisSize.min,
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(
                    _finishing
                        ? 'Completing Trakt sign-in…'
                        : 'Approve Phoenix Player in your browser to finish signing in.',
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
                              ? 'Exchanging PKCE token with Trakt…'
                              : 'Waiting for browser approval…',
                          style: const TextStyle(color: PhoenixColors.textMuted, fontSize: 12),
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
          child: Text(_error != null ? 'Close' : 'Cancel'),
        ),
        if (url != null && _error == null && !_isIos && !_finishing)
          FilledButton(
            style: phoenixAccentButtonStyle(height: 34),
            onPressed: _openAgain,
            child: const Text('Open browser again'),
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
        () => _notice = 'Enter your OpenSubtitles.com API key (free at opensubtitles.com/consumers).',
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
        setState(() => _notice = 'Saved API key — guest fallback active (~5/day, last resort)');
      }
    } catch (e) {
      if (mounted) setState(() => _notice = 'Could not save API key: ${friendlyAccountError(e)}');
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _login(accounts.OpenSubtitlesStatusItem? current) async {
    final user = _user.text.trim();
    final pass = _pass.text;
    final enteredKey = _apiKey.text.trim();
    if (user.isEmpty || pass.isEmpty) {
      setState(() => _notice = 'Enter your OpenSubtitles.com username and password.');
      return;
    }
    final hasKeyAlready = current?.configured ?? false;
    if (enteredKey.isEmpty && !hasKeyAlready) {
      setState(
        () => _notice = 'Enter your OpenSubtitles.com API key (free at opensubtitles.com/consumers).',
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
      if (mounted) setState(() => _notice = 'Sign-in failed: ${friendlyAccountError(e)}');
    } finally {
      if (mounted) setState(() => _busy = false);
    }
  }

  Future<void> _logout() async {
    setState(() => _busy = true);
    try {
      await accounts.opensubtitlesLogout();
    } catch (e) {
      if (mounted) setState(() => _notice = 'Sign-out failed: ${friendlyAccountError(e)}');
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
      if (mounted) setState(() => _notice = 'Removed saved OpenSubtitles.com API key');
    } catch (e) {
      if (mounted) setState(() => _notice = 'Could not clear key: ${friendlyAccountError(e)}');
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
    final quota = s == null
        ? ''
        : s.remainingDownloads != null
            ? ' · ${s.remainingDownloads} of ${s.allowedDownloads} downloads left today'
            : s.allowedDownloads > 0
                ? ' · ${s.allowedDownloads} downloads/day'
                : '';
    final guestStatus = s == null
        ? 'API key active (guest)'
        : s.remainingDownloads != null
            ? 'API key active (guest) · ${s.remainingDownloads} of ${s.allowedDownloads} downloads left today'
            : s.allowedDownloads > 0
                ? 'API key active (guest · ~${s.allowedDownloads}/day)'
                : 'API key active (guest)';
    final statusText = initialLoading
        ? 'Checking…'
        : status.hasError && !status.hasValue
            ? 'Unavailable'
            : signedIn
                ? 'Signed in as ${s!.username}${s.vip ? ' (VIP)' : ''}$quota'
                : configured
                    ? guestStatus
                    : 'Optional · keyless subtitles active';
    final apiKeyHint = customApiKey
        ? 'API Key (saved — leave blank to keep)'
        : hasBuildKey
            ? 'API Key (optional — using build default)'
            : 'API Key (from opensubtitles.com/consumers)';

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
            'Optional last resort — embedded subtitles and the keyless Stremio mirror '
            '(no daily limit) are always used first. Save an API key alone for guest fallback '
            '(~5/day), or sign in for ~20/day free (more with VIP). Stored securely in $_secretStoreName.',
            style: _bodyStyle,
          ),
          if (!initialLoading) ...[
            const SizedBox(height: 14),
            if (!signedIn) ...[
              Row(
                crossAxisAlignment: CrossAxisAlignment.center,
                children: [
                  Expanded(
                    child: PhoenixTextField(
                      controller: _user,
                      hintText: 'Username',
                    ),
                  ),
                  const SizedBox(width: 8),
                  Expanded(
                    child: PhoenixTextField(
                      controller: _pass,
                      hintText: 'Password',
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
                  showTooltip: 'Show API key',
                  hideTooltip: 'Hide API key',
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
                    label: 'Sign in',
                    primary: true,
                    busy: _busy,
                    onPressed: () => _login(s),
                  ),
                  _SmallButton(
                    label: 'Save key',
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
                    label: 'Get free API key',
                    icon: Icons.open_in_new_rounded,
                    onTap: () => _openUrl(_osConsumersUrl),
                  ),
                  _HelperLink(
                    label: 'Create an account',
                    icon: Icons.open_in_new_rounded,
                    onTap: () => _openUrl(_osSignUpUrl),
                  ),
                  if (customApiKey)
                    MouseRegion(
                      cursor: SystemMouseCursors.click,
                      child: GestureDetector(
                        onTap: _busy ? null : _clearApiKey,
                        child: const Text(
                          'Forget saved API key',
                          style: TextStyle(color: PhoenixColors.textMuted, fontSize: 12),
                        ),
                      ),
                    ),
                ],
              ),
            ] else
              Row(
                children: [
                  _SmallButton(label: 'Sign out', busy: _busy, onPressed: _logout),
                ],
              ),
            if (_notice != null) ...[
              const SizedBox(height: 8),
              Text(_notice!, style: const TextStyle(color: PhoenixColors.textMuted, fontSize: 12)),
            ],
          ],
        ],
      ),
    );
  }
}
