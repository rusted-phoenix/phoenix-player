import 'package:material_ui/material_ui.dart';

import '../../../ui/theme/phoenix_theme.dart';
import '../application/error_report.dart';

/// Error text shown in place, next to what failed (a form field, a panel that
/// could not load): an error icon and the message, in one style everywhere.
/// Errors that aren't tied to one place go to the app-wide notice instead
/// ([reportError]).
class PhoenixErrorText extends StatelessWidget {
  /// Shows [message] as it is (already short and translated).
  const PhoenixErrorText(this.message, {super.key, this.center = false})
      : error = null,
        source = null,
        describe = null;

  /// Shows [error]'s short text ([friendlyError], passed through [describe])
  /// and writes it to the error log under [source] (once per error object).
  const PhoenixErrorText.error(
    Object this.error, {
    super.key,
    required String this.source,
    this.describe,
    this.center = false,
  }) : message = null;

  /// Text to show, for the plain constructor.
  final String? message;

  /// Error to show and log, for [PhoenixErrorText.error].
  final Object? error;

  /// Where the error happened, for the log (`home`, `browse`, `downloads`).
  final String? source;

  /// Wraps the short text, e.g. `l.couldNotLoadSubtitles`.
  final String Function(String reason)? describe;

  /// Centred (page placeholders) instead of left-aligned (under a field).
  final bool center;

  @override
  Widget build(BuildContext context) {
    final err = error;
    final String text;
    if (err != null) {
      text = reportError(source ?? 'app', err, describe: describe, notify: false);
    } else {
      text = message ?? '';
    }
    return Row(
      mainAxisSize: center ? MainAxisSize.min : MainAxisSize.max,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        const Padding(
          padding: EdgeInsets.only(top: 1),
          child: Icon(Icons.error_outline_rounded, size: 16, color: PhoenixColors.badRed),
        ),
        const SizedBox(width: 8),
        Flexible(
          // A huge error (a server's whole HTML page) is cut; only a category is logged.
          child: Text(
            text,
            maxLines: 6,
            overflow: TextOverflow.ellipsis,
            textAlign: center ? TextAlign.center : TextAlign.start,
            style: const TextStyle(
              color: PhoenixColors.textSecondary,
              fontSize: PhoenixType.small,
              height: 1.4,
            ),
          ),
        ),
      ],
    );
  }
}
