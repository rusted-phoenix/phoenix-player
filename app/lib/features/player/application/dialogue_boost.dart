/// Stored by index. Leave unrecognized settings off.
enum DialogueBoost {
  off,
  low,
  medium,
  high;

  static DialogueBoost fromStored(int value) =>
      value >= 0 && value < values.length ? values[value] : off;

  DialogueBoost step(int delta) => values[(index + delta).clamp(0, values.length - 1)];

  /// mpv's decoder layout, before any output-device downmix. Wait for a
  /// decoder before installing a filter, including when starting on a cast.
  String filter(String? channels) {
    if (this == off || channels == null || channels.isEmpty) return '';

    // The bundled lavfi only has equalizer. mpv must convert packed audio
    // itself first because lavfi has no aresample. A very wide EQ cut acts
    // like an attenuator across the speech band without touching mpv volume.
    const input = 'format=format=floatp,lavfi=[';
    const wide = 'equalizer=f=1000:t=q:w=0.01';
    if (const {'5.1', '5.1(side)', '7.1'}.contains(channels)) {
      // Preserve more of the dialogue (FC) than the fronts and surrounds.
      // Allow for the native stereo mix adding the center and surrounds
      // into both outputs. Each side stays below unity in the passband.
      final (center, front, rear) = const [(5, 9, 12), (3, 10, 16), (1, 12, 20)][index - 1];
      // 7.1 has two surround pairs feeding the same outputs. Halve each.
      final surround = rear + (channels == '7.1' ? 6 : 0);
      return '$input$wide:g=-$center:c=FC,'
          '$wide:g=-$front:c=FL+FR,'
          '$wide:g=-$surround:c=BL+BR+SL+SR],format=channels=stereo';
    }

    // Stereo, mono and unfamiliar layouts: favor consonants over low
    // frequencies. Reserve headroom for the presence lift before applying it.
    final presence = index * 1.5;
    return '$input$wide:g=-$presence,'
        'equalizer=f=180:t=q:w=0.8:g=-$index,'
        'equalizer=f=2500:t=q:w=0.9:g=$presence]';
  }
}

/// Read the decoder layout directly. mpv can skip change notifications when
/// a track switch leaves the output device in stereo. A new selection or
/// track refresh supersedes any pending read.
class DialogueFilter {
  DialogueFilter(this._readChannels, this._write);

  final Future<String> Function() _readChannels;
  final void Function(String) _write;
  int _revision = 0;
  String _applied = '';

  Future<void> refresh(DialogueBoost level) async {
    final revision = ++_revision;
    String filter = '';
    if (level != DialogueBoost.off) {
      final layout = await _readChannels();
      if (revision != _revision || layout.isEmpty) return;
      filter = level.filter(layout);
    }
    if (_applied == filter) return;
    _applied = filter;
    _write(filter);
  }
}
