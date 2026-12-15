/// Human-readable labels for audio / subtitle tracks reported by libmpv.
///
/// Files from torrents are often badly tagged (no language, no title), so the
/// label falls back to "Track N" plus codec and channel layout instead of
/// showing mpv's bare track id.
library;

import 'package:flutter/foundation.dart' show immutable, mapEquals, setEquals;
import '../../../l10n/l10n.dart';

/// Track facts read straight from mpv's `track-list` (media_kit's model lacks
/// them): external subtitle ids, and the audio/subtitle ids mpv selected.
@immutable
class MpvTrackFacts {
  const MpvTrackFacts({
    this.externalSubIds = const {},
    this.externalSubFiles = const {},
    this.selectedAudioId,
    this.selectedSubId,
  });

  /// Subtitle tracks loaded from files (OpenSubtitles downloads, files the user
  /// loaded or dropped, files mpv found next to the video), not muxed in.
  final Set<String> externalSubIds;

  /// The file each external subtitle track was loaded from, by track id (mpv's
  /// `external-filename`), where mpv reports it.
  final Map<String, String> externalSubFiles;

  /// Audio track id mpv is playing, or null if unknown / none.
  final String? selectedAudioId;

  /// Subtitle track id mpv is showing, or null when subtitles are off.
  final String? selectedSubId;

  @override
  bool operator ==(Object other) =>
      other is MpvTrackFacts &&
      setEquals(other.externalSubIds, externalSubIds) &&
      mapEquals(other.externalSubFiles, externalSubFiles) &&
      other.selectedAudioId == selectedAudioId &&
      other.selectedSubId == selectedSubId;

  @override
  int get hashCode => Object.hash(
    Object.hashAllUnordered(externalSubIds),
    Object.hashAllUnordered(externalSubFiles.entries.map((e) => Object.hash(e.key, e.value))),
    selectedAudioId,
    selectedSubId,
  );
}

const Map<String, String> _languageNames = {
  'en': 'English',
  'eng': 'English',
  'fr': 'French',
  'fre': 'French',
  'fra': 'French',
  'es': 'Spanish',
  'spa': 'Spanish',
  'de': 'German',
  'ger': 'German',
  'deu': 'German',
  'it': 'Italian',
  'ita': 'Italian',
  'pt': 'Portuguese',
  'por': 'Portuguese',
  'pob': 'Portuguese (BR)',
  'pt-br': 'Portuguese (BR)',
  'pb': 'Portuguese (BR)',
  'ru': 'Russian',
  'rus': 'Russian',
  'uk': 'Ukrainian',
  'ukr': 'Ukrainian',
  'ka': 'Georgian',
  'geo': 'Georgian',
  'kat': 'Georgian',
  'ja': 'Japanese',
  'jpn': 'Japanese',
  'ko': 'Korean',
  'kor': 'Korean',
  'zh': 'Chinese',
  'chi': 'Chinese',
  'zho': 'Chinese',
  'ar': 'Arabic',
  'ara': 'Arabic',
  'hi': 'Hindi',
  'hin': 'Hindi',
  'nl': 'Dutch',
  'dut': 'Dutch',
  'nld': 'Dutch',
  'sv': 'Swedish',
  'swe': 'Swedish',
  'no': 'Norwegian',
  'nor': 'Norwegian',
  'nob': 'Norwegian',
  'da': 'Danish',
  'dan': 'Danish',
  'fi': 'Finnish',
  'fin': 'Finnish',
  'pl': 'Polish',
  'pol': 'Polish',
  'tr': 'Turkish',
  'tur': 'Turkish',
  'el': 'Greek',
  'gre': 'Greek',
  'ell': 'Greek',
  'he': 'Hebrew',
  'heb': 'Hebrew',
  'cs': 'Czech',
  'cze': 'Czech',
  'ces': 'Czech',
  'sk': 'Slovak',
  'slo': 'Slovak',
  'slk': 'Slovak',
  'hu': 'Hungarian',
  'hun': 'Hungarian',
  'ro': 'Romanian',
  'rum': 'Romanian',
  'ron': 'Romanian',
  'bg': 'Bulgarian',
  'bul': 'Bulgarian',
  'hr': 'Croatian',
  'hrv': 'Croatian',
  'sr': 'Serbian',
  'srp': 'Serbian',
  'sl': 'Slovenian',
  'slv': 'Slovenian',
  'et': 'Estonian',
  'est': 'Estonian',
  'lv': 'Latvian',
  'lav': 'Latvian',
  'lt': 'Lithuanian',
  'lit': 'Lithuanian',
  'fa': 'Persian',
  'per': 'Persian',
  'fas': 'Persian',
  'th': 'Thai',
  'tha': 'Thai',
  'vi': 'Vietnamese',
  'vie': 'Vietnamese',
  'id': 'Indonesian',
  'ind': 'Indonesian',
  'ms': 'Malay',
  'may': 'Malay',
  'msa': 'Malay',
};

const Map<String, String> _codecNames = {
  'aac': 'AAC',
  'ac3': 'Dolby Digital',
  'eac3': 'Dolby Digital Plus',
  'truehd': 'Dolby TrueHD',
  'dts': 'DTS',
  'dca': 'DTS',
  'mp3': 'MP3',
  'mp2': 'MP2',
  'opus': 'Opus',
  'flac': 'FLAC',
  'vorbis': 'Vorbis',
  'alac': 'ALAC',
  'subrip': 'SRT',
  'srt': 'SRT',
  'ass': 'ASS',
  'ssa': 'SSA',
  'webvtt': 'WebVTT',
  'mov_text': 'Text',
  'hdmv_pgs_subtitle': 'PGS',
  'dvd_subtitle': 'VobSub',
  'dvb_subtitle': 'DVB',
};

/// Full language name for an ISO 639-1/2 code (`eng` → `English`). Unknown
/// codes are returned upper-cased; empty/`und` (undetermined) → null.
String? languageName(String? code) {
  final c = code?.trim().toLowerCase();
  if (c == null || c.isEmpty || c == 'und') return null;
  return _languageNames[c] ?? c.toUpperCase();
}

/// True when [trackCode] (e.g. `eng`, `kat`, `pt-br`) represents the same
/// language as a user preference [preferredCode] (e.g. `en`, `ka`, `pob`, or
/// `"English"`).
bool subtitleLangMatches(String? trackCode, String preferredCode) {
  final a = trackCode?.trim().toLowerCase();
  final b = preferredCode.trim().toLowerCase();
  if (a == null || a.isEmpty || a == 'und' || b.isEmpty) return false;
  if (a == b) return true;
  final nameA = _languageNames[a]?.toLowerCase() ?? a;
  final nameB = _languageNames[b]?.toLowerCase() ?? b;
  return nameA == nameB;
}

String? _codecName(String? codec) {
  final c = codec?.trim().toLowerCase();
  if (c == null || c.isEmpty) return null;
  if (c.startsWith('pcm_')) return 'PCM';
  return _codecNames[c] ?? c.toUpperCase();
}

String? _channelLayout(AppLocalizations l, String? channels, int? count) {
  final c = channels?.trim().toLowerCase() ?? '';
  final m = RegExp(r'^(\d\.\d)').firstMatch(c);
  if (m != null) return m.group(1);
  if (c == 'stereo') return l.audioStereo;
  if (c == 'mono') return l.audioMono;
  return switch (count) {
    null || <= 0 => null,
    1 => l.audioMono,
    2 => l.audioStereo,
    6 => '5.1',
    8 => '7.1',
    _ => l.audioChannels(count),
  };
}

/// Label for an audio (`isAudio`) or subtitle track, e.g.
/// `English · AAC · 5.1`, `French · Canadian · SRT`, or `Track 1 · AAC · 5.1`
/// when the file carries no language or title. [number] is 1-based within its type.
String describeTrack({
  required int number,
  String? title,
  String? language,
  String? codec,
  String? channels,
  int? channelCount,
  bool isAudio = true,
}) {
  final l = currentL10n;
  final english = languageName(language);
  final lang = english == null ? null : languageLabel(l, english);
  final t = title?.trim();
  final parts = <String>[
    ?lang,
    if (t != null &&
        t.isNotEmpty &&
        t.toLowerCase() != lang?.toLowerCase() &&
        t.toLowerCase() != english?.toLowerCase())
      t,
  ];
  if (parts.isEmpty) parts.add(l.trackNumber(number));
  final codecName = _codecName(codec);
  if (codecName != null) parts.add(codecName);
  if (isAudio) {
    final layout = _channelLayout(l, channels, channelCount);
    if (layout != null) parts.add(layout);
  }
  return parts.join(' · ');
}

/// Playback speed for the OSD and the speed menu: `1×`, `1.5×`, `1.25×`.
String formatPlaybackRate(double rate) {
  if (rate == rate.roundToDouble()) return '${rate.toInt()}×';
  final fixed = rate.toStringAsFixed(2);
  return '${fixed.endsWith('0') ? fixed.substring(0, fixed.length - 1) : fixed}×';
}
