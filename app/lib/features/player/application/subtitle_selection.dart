/// Pure subtitle priority selection helpers:
/// **Embedded → keyless Stremio v3 → OpenSubtitles.com (last resort)**.
library;

import 'package:media_kit/media_kit.dart' show SubtitleTrack;

import '../../../src/rust/api/types.dart';
import 'track_labels.dart';

/// `SubtitleItem.source` tag for official OpenSubtitles.com tracks.
const String kOpenSubtitlesComSource = 'opensubtitles-com';

/// `SubtitleItem.url` prefix for tracks downloaded via OpenSubtitles.com `/download`.
const String kOpenSubtitlesComUrlPrefix = 'opensubtitles-com://file/';

/// True when [item] comes from the quota-limited official OpenSubtitles.com API.
bool isOpenSubtitlesComItem(SubtitleItem item) =>
    item.source == kOpenSubtitlesComSource || item.url.startsWith(kOpenSubtitlesComUrlPrefix);

/// True when [track] is an actual embedded subtitle muxed into the video file
/// (neither mpv's sentinel `auto`/`no` nor an externally loaded file).
bool isEmbeddedSubtitleTrack(SubtitleTrack track, Set<String> externalSubIds) =>
    track.id != 'auto' && track.id != 'no' && !externalSubIds.contains(track.id);

/// True when a track title marks it as a forced-only subtitle stream.
bool isForcedSubtitleTrack(SubtitleTrack track) =>
    (track.title ?? '').toLowerCase().contains('forced');

/// True when an embedded track's ISO language tag or human title matches
/// [preferredCode] (e.g. `en`, `ka`, `pob`).
bool embeddedSubtitleMatchesLang(SubtitleTrack track, String preferredCode) {
  if (subtitleLangMatches(track.language, preferredCode)) return true;
  final title = track.title?.trim();
  if (title == null || title.isEmpty) return false;
  if (subtitleLangMatches(title, preferredCode)) return true;
  final target = languageName(preferredCode)?.toLowerCase();
  if (target == null || target.isEmpty) return false;
  if (target == 'portuguese (br)') {
    final lower = title.toLowerCase();
    return lower.contains('portuguese') &&
        (lower.contains('brazil') || RegExp(r'\bbr\b').hasMatch(lower));
  }
  return RegExp('\\b${RegExp.escape(target)}\\b', caseSensitive: false).hasMatch(title);
}

/// Picks the best embedded subtitle matching [preferredCode], preferring full
/// tracks over forced-only tracks. Returns `null` when none match.
SubtitleTrack? pickEmbeddedSubtitle(
  List<SubtitleTrack> allSubtitleTracks,
  Set<String> externalSubIds,
  String preferredCode,
) {
  SubtitleTrack? forcedFallback;
  for (final t in allSubtitleTracks) {
    if (!isEmbeddedSubtitleTrack(t, externalSubIds)) continue;
    if (!embeddedSubtitleMatchesLang(t, preferredCode)) continue;
    if (!isForcedSubtitleTrack(t)) return t;
    forcedFallback ??= t;
  }
  return forcedFallback;
}

/// Returns matching online subtitle candidates ordered strictly by priority:
/// 1. Keyless Stremio v3 (`opensubtitles-v3`, no daily quota)
/// 2. Official OpenSubtitles.com (`opensubtitles-com`, last resort)
List<SubtitleItem> pickOnlineSubtitleCandidates(
  List<SubtitleItem> onlineSubs,
  String preferredCode,
) {
  final stremio = <SubtitleItem>[];
  final oscom = <SubtitleItem>[];
  for (final sub in onlineSubs) {
    if (!subtitleLangMatches(sub.langCode, preferredCode)) continue;
    if (isOpenSubtitlesComItem(sub)) {
      oscom.add(sub);
    } else {
      stremio.add(sub);
    }
  }
  return [...stremio, ...oscom];
}

/// Picks a subtitle when the user quick-toggles subtitles ON (`C` key) with no
/// previously active track, strictly preferring:
/// 1. Embedded track (preferred language first, else first full embedded track)
/// 2. Keyless Stremio v3 (preferred language first, else first v3 track)
/// 3. Official OpenSubtitles.com (preferred language first, else first track)
({SubtitleTrack? embedded, SubtitleItem? online}) pickQuickToggleSubtitle({
  required List<SubtitleTrack> allSubtitleTracks,
  required Set<String> externalSubIds,
  required List<SubtitleItem> onlineSubs,
  String? preferredCode,
}) {
  final pref = preferredCode?.trim();
  final hasPref = pref != null && pref.isNotEmpty;

  final embedded = [
    for (final t in allSubtitleTracks)
      if (isEmbeddedSubtitleTrack(t, externalSubIds)) t,
  ];
  if (embedded.isNotEmpty) {
    if (hasPref) {
      final matched = pickEmbeddedSubtitle(allSubtitleTracks, externalSubIds, pref);
      if (matched != null) return (embedded: matched, online: null);
    }
    final nonForced = embedded.where((t) => !isForcedSubtitleTrack(t));
    return (embedded: nonForced.isNotEmpty ? nonForced.first : embedded.first, online: null);
  }

  if (onlineSubs.isEmpty) return (embedded: null, online: null);

  final stremio = [for (final s in onlineSubs) if (!isOpenSubtitlesComItem(s)) s];
  final oscom = [for (final s in onlineSubs) if (isOpenSubtitlesComItem(s)) s];

  if (hasPref) {
    for (final s in stremio) {
      if (subtitleLangMatches(s.langCode, pref)) return (embedded: null, online: s);
    }
  }
  if (stremio.isNotEmpty) return (embedded: null, online: stremio.first);

  if (hasPref) {
    for (final s in oscom) {
      if (subtitleLangMatches(s.langCode, pref)) return (embedded: null, online: s);
    }
  }
  return (embedded: null, online: oscom.first);
}

/// What a TV or Chromecast should show for the subtitle on screen now: a subtitle
/// [path] (a downloaded or dropped file, with its [language]), an [embedded] track
/// (casting can't pull it out of the video, so the caller sends an online subtitle in
/// its language instead), or nothing (all `null`).
///
/// An external track's file comes from [externalSubFiles] (mpv's own record) when
/// known, else from [externalPath], the file the player loaded last.
({String? path, String? language, SubtitleTrack? embedded}) castSubtitleSource({
  required SubtitleTrack current,
  required List<SubtitleTrack> allSubtitleTracks,
  required Set<String> externalSubIds,
  Map<String, String> externalSubFiles = const {},
  String? selectedSubId,
  String? externalPath,
  String? externalLanguage,
}) {
  const none = (path: null, language: null, embedded: null);
  // A file loaded by path: media_kit keeps the path as the id until mpv renumbers it.
  if (current.uri) return (path: current.id, language: current.language ?? externalLanguage, embedded: null);
  // media_kit says 'auto' until a manual pick; mpv knows what it chose.
  final id = current.id == 'auto' ? (selectedSubId ?? 'no') : current.id;
  if (id == 'no' || id == 'auto') return none;
  if (externalSubIds.contains(id)) {
    final file = externalSubFiles[id];
    if (file != null && (externalPath == null || subtitlePathKey(file) != subtitlePathKey(externalPath))) {
      String? language;
      for (final t in allSubtitleTracks) {
        if (t.id == id) language = t.language;
      }
      return (path: file, language: language, embedded: null);
    }
    return externalPath == null ? none : (path: externalPath, language: externalLanguage, embedded: null);
  }
  for (final t in allSubtitleTracks) {
    if (t.id == id) return (path: null, language: t.language, embedded: t);
  }
  return none;
}

/// [path] in a form that compares equal for the same file however it was written
/// (`file://` URL or plain path, `\` or `/`, letter case).
String subtitlePathKey(String path) {
  var p = path.trim();
  if (p.toLowerCase().startsWith('file://')) {
    try {
      p = Uri.decodeComponent(Uri.parse(p).path);
    } catch (_) {
      p = p.substring('file://'.length);
    }
  }
  p = p.replaceAll('\\', '/');
  // `/C:/x` from a Windows file URL is the same file as `C:/x`.
  if (RegExp(r'^/[A-Za-z]:/').hasMatch(p)) p = p.substring(1);
  return p.toLowerCase();
}

/// The last part of [path], for naming a subtitle file.
String subtitleFileName(String path) {
  final parts = path.trim().split(RegExp(r'[/\\]'));
  return parts.lastWhere((s) => s.isNotEmpty, orElse: () => path.trim());
}

/// A subtitle file on this device the player has loaded: dropped or opened by
/// the user, or found next to the video by mpv.
typedef LocalSubtitle = ({SubtitleTrack track, String? path, String label});

/// The player's subtitle tracks that come from files on this device, one per
/// file, in the order they were loaded. OpenSubtitles downloads (files whose
/// [subtitlePathKey] is in [onlinePathKeys]) have their own list and stay out.
List<LocalSubtitle> localSubtitleTracks(
  List<SubtitleTrack> allSubtitleTracks,
  MpvTrackFacts facts,
  Set<String> onlinePathKeys,
) {
  final seen = <String>{};
  final out = <LocalSubtitle>[];
  for (final t in allSubtitleTracks) {
    if (t.id == 'auto' || t.id == 'no' || !facts.externalSubIds.contains(t.id)) continue;
    final path = facts.externalSubFiles[t.id];
    final key = path == null ? 'track:${t.id}' : subtitlePathKey(path);
    if (onlinePathKeys.contains(key) || !seen.add(key)) continue;
    final title = t.title?.trim();
    out.add((
      track: t,
      path: path,
      label: title != null && title.isNotEmpty && title != 'external'
          ? title
          : (path != null ? subtitleFileName(path) : (t.language ?? t.id)),
    ));
  }
  return out;
}

/// The file of the subtitle the player shows now, as a [subtitlePathKey], or null
/// when it isn't a file (off, or embedded in the video).
String? activeSubtitleFileKey(SubtitleTrack current, MpvTrackFacts facts) {
  final selected = facts.selectedSubId;
  if (selected != null) {
    final file = facts.externalSubFiles[selected];
    if (file != null) return subtitlePathKey(file);
  }
  // Just loaded by path: media_kit still names it by the path.
  if (current.uri) return subtitlePathKey(current.id);
  return null;
}

/// The file on this device of the subtitle the player shows now, or null when it is
/// off, embedded in the video, or not a local file (automatic sync reads it).
String? activeSubtitleFile(SubtitleTrack current, MpvTrackFacts facts) {
  final selected = facts.selectedSubId;
  final file = (selected == null ? null : facts.externalSubFiles[selected]) ?? (current.uri ? current.id : null);
  if (file == null) return null;
  final lower = file.trim().toLowerCase();
  if (lower.startsWith('file://')) {
    try {
      return Uri.parse(file.trim()).toFilePath();
    } catch (_) {
      return null;
    }
  }
  // A web address (another app's subtitle URL), not a file here.
  if (RegExp(r'^[a-z][a-z0-9+.-]+://').hasMatch(lower)) return null;
  return file;
}

/// The id of an external subtitle track already loaded from [path], or null, so
/// loading the same file again selects it instead of adding a duplicate.
String? loadedSubtitleTrackId(MpvTrackFacts facts, String path) {
  final key = subtitlePathKey(path);
  for (final e in facts.externalSubFiles.entries) {
    if (subtitlePathKey(e.value) == key) return e.key;
  }
  return null;
}

/// Hands out a ticket per subtitle pick so only the latest one takes effect: an
/// online subtitle that finishes downloading after the user picked another one
/// (or turned subtitles off) must not replace it.
class SubtitlePickGate {
  int _latest = 0;

  /// Starts a new pick, which supersedes every earlier one; returns its ticket.
  int begin() => ++_latest;

  /// The ticket of the latest pick, for work that must yield to any new pick.
  int get current => _latest;

  /// True while no pick started after the one holding [ticket].
  bool isLatest(int ticket) => ticket == _latest;
}

/// True when [local] is the subtitle on screen: its file is [activeFileKey] (see
/// [activeSubtitleFileKey]), or, for a track mpv names no file for, its id is
/// [activeSubId].
bool isActiveLocalSubtitle(LocalSubtitle local, String? activeFileKey, String activeSubId) {
  final path = local.path;
  if (path != null) return activeFileKey != null && subtitlePathKey(path) == activeFileKey;
  return activeSubId == local.track.id;
}
