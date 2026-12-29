import 'package:material_ui/material_ui.dart';

import '../../../app/close_own_route.dart';
import '../../../l10n/l10n.dart';
import '../../../src/rust/api/stream.dart' as stream;
import '../../../ui/theme/phoenix_glass.dart';
import '../application/stream_ids.dart';

/// Whether [error] says a season pack has no file named for the wanted episode
/// (the engine then needs the user to pick the file).
bool needsEpisodeFileChoice(Object error) =>
    '$error'.contains('episode_file_required');

/// Lists the video files of [magnet] and asks which one is the episode.
/// `null` when the user cancels, the dialog can no longer show, or there is
/// no video file to offer. [stillWanted] is checked once the list is in.
Future<int?> chooseEpisodeFile(
  BuildContext context,
  String magnet, {
  bool Function()? stillWanted,
}) async {
  final listing = await stream.listTorrentFiles(magnetOrPath: magnet);
  if (!context.mounted || !(stillWanted?.call() ?? true)) return null;
  final videos = listing.files
      .where((file) => isEpisodeVideo(file.path))
      .toList();
  if (videos.isEmpty) return null;
  return showDialog<int>(
    context: context,
    builder: (context) => PhoenixGlassAlert(
      title: Text(context.l10n.chooseEpisodeFile),
      content: SizedBox(
        width: 480,
        height: 320,
        // The rows need a Material of their own: the glass panel's colored box
        // would hide their hover and tap highlights.
        child: Material(
          type: MaterialType.transparency,
          child: ListView.builder(
            itemCount: videos.length,
            itemBuilder: (context, i) => ListTile(
              autofocus: i == 0,
              title: Text(videos[i].path),
              onTap: () => closeOwnRoute(context, videos[i].index),
            ),
          ),
        ),
      ),
      actions: [
        TextButton(
          onPressed: () => closeOwnRoute(context),
          child: Text(context.l10n.cancel),
        ),
      ],
    ),
  );
}
