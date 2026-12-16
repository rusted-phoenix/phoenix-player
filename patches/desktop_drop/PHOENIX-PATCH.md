# desktop_drop 0.8.4, patched for Phoenix Player

Upstream: pub.dev `desktop_drop` 0.8.4 (Apache-2.0, see `LICENSE`), copied without its
`example/` and `test/` folders. Used by `app/pubspec.yaml` as a path dependency. Every
change is marked `PHOENIX PATCH` in the source.

Problem: on Windows the plugin read only dropped files (`CF_HDROP`), so a magnet link
dragged out of a browser reached the app as an empty drop and nothing happened. macOS
registered only file types. desktop_drop 0.9 receives text and links, but needs
`cross_file` 0.4 while `file_selector` still needs 0.3, so it can't be used yet.

Changes:

- `windows/desktop_drop_plugin.cpp`: a drop with no files reads the link
  (`UniformResourceLocatorW`) and plain text (`CF_UNICODETEXT`) and sends them, one per
  line, as `performOperation_text`. Drags are accepted as a copy (else a link); upstream
  left the source's allowed set in place, which may include "move", and a browser then
  deletes text dragged out of an editable field.
- `macos/.../DesktopDropPlugin.swift`: also registers `public.url` and plain text; a drop
  with no file URLs sends the link and text the same way (a link wins over a file
  promise). Untested on a Mac at runtime.
- `lib/src/channel.dart`: `performOperation_text` becomes a `DropDoneEvent` with empty
  `files` and the text in `rawText`. `pubspec.yaml`: `resolution: workspace` (upstream's
  monorepo) replaced with `publish_to: none`.

On an upgrade: once `file_selector` accepts `cross_file` 0.4, move to desktop_drop 0.9+
(it has typed text/URL drop items), drop this folder and port `desktop_drop_host.dart`
to its `onDrop` API. Otherwise redo the changes above on the new copy.
