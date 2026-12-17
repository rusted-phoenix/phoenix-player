// The preview is self-contained. No peer connections, torrent data or system player.
(() => {
  'use strict';

  // The illustrated connection moves 1 Mbit pieces. Keep a contiguous lead before
  // collecting the remaining pieces in swarm order. A seek immediately changes priority.
  class PieceWindow {
    constructor() {
      this.count = 96;
      this.lead = 12;
      this.reset();
    }
    reset() {
      this.have = new Uint8Array(this.count);
      this.total = 0;
      this.credit = 0;
      this.cursor = 0;
      this.active = -1;
    }
    at(fraction) {
      const first = Math.min(this.count - 1, Math.floor(fraction * this.count));
      let end = first;
      while (this.have[end]) end++;
      return { first, end, limit: Math.min(this.count, first + this.lead) };
    }
    // Draw one hard-edged stop per contiguous run, including gaps after a seek.
    downloadedRail() {
      if (!this.total) return 'none';
      if (this.total === this.count) return 'var(--m-downloaded)';
      const stops = [];
      for (let i = 0; i < this.count; ) {
        const start = i;
        const color = this.have[i] ? 'var(--m-downloaded)' : 'transparent';
        while (i < this.count && this.have[i] === this.have[start]) i++;
        stops.push(`${color} ${(start * 100) / this.count}% ${(i * 100) / this.count}%`);
      }
      return `linear-gradient(90deg, ${stops.join(', ')})`;
    }
    // Refill three pieces after a stall. Resuming on a single piece makes
    // playback flicker at low speeds. The last scene may be shorter.
    buffering(fraction, stalled) {
      const { first, end } = this.at(fraction);
      const need = Math.min(this.count, first + (stalled ? 3 : 1));
      return fraction < 1 && end < need;
    }
    next(fraction) {
      const { end, limit } = this.at(fraction);
      if (end < limit) return end;
      if (this.total === this.count) return -1;
      // Stable order makes the same sequence replayable after Restart.
      while (this.have[this.cursor]) this.cursor = (this.cursor + 37) % this.count;
      return this.cursor;
    }
    advance(fraction, seconds, mbps) {
      this.credit += seconds * mbps;
      this.active = this.next(fraction);
      while (this.active >= 0 && this.credit >= 1) {
        this.credit--;
        this.have[this.active] = 1;
        this.total++;
        this.active = this.next(fraction);
      }
      if (this.active < 0) this.credit = 0;
      return this.at(fraction);
    }
  }

  // Some static servers ignore byte ranges. A single page-owned blob makes
  // this short soundtrack seekable there, and loads only after unmuting.
  let soundtrack;
  function audioUrl() {
    if (!soundtrack) {
      soundtrack = fetch('img/clip/sound.mp3')
        .then((response) => {
          if (!response.ok) throw new Error('Audio clip unavailable');
          return response.blob();
        })
        .then((blob) => URL.createObjectURL(blob))
        .catch((error) => {
          soundtrack = null;
          throw error;
        });
    }
    return soundtrack;
  }

  // One 4 × 6 sheet per second, at 24 fps. Keep only a small sliding window
  // of decoded frames. Seeking never requires decoding the intervening clip.
  class Clip {
    constructor() {
      this.frames = new Map();
      this.canvas = document.createElement('canvas');
      this.canvas.width = 640;
      this.canvas.height = 272;
      this.ctx = this.canvas.getContext('2d');
      this.last = -1;
    }
    sheet(sec) {
      if (!this.frames.has(sec)) {
        const img = new Image();
        img.decoding = 'async';
        img.src = 'img/clip/' + String(sec).padStart(2, '0') + '.webp';
        this.frames.set(sec, img);
      }
      return this.frames.get(sec);
    }
    draw(host, time) {
      const frame = Math.min(575, Math.floor(time * 24));
      const sec = Math.floor(frame / 24);
      if (this.canvas.parentElement !== host) host.prepend(this.canvas);
      const img = this.sheet(sec);
      if (sec < 23) this.sheet(sec + 1);
      for (const n of this.frames.keys()) {
        if (n < sec - 1 || n > sec + 1) this.frames.delete(n);
      }
      if (!img.complete || !img.naturalWidth) return img.complete ? 'error' : 'loading';
      if (frame !== this.last) {
        this.ctx.drawImage(img, (frame % 4) * 640, (Math.floor(frame / 4) % 6) * 272, 640, 272, 0, 0, 640, 272);
        this.last = frame;
      }
      return 'ready';
    }
    enableAudio() {
      if (!this.audio) {
        const audio = (this.audio = new Audio());
        if (window.AudioContext) {
          const ctx = (this.audioCtx = new AudioContext());
          this.eq = ctx.createBiquadFilter();
          this.eq.type = 'peaking';
          this.eq.frequency.value = 2100;
          this.eq.Q.value = 0.8;
          this.gain = ctx.createGain();
          ctx.createMediaElementSource(audio).connect(this.eq).connect(this.gain).connect(ctx.destination);
        }
      }
      this.audioCtx?.resume();
      if (!this.audio.src && !this.request) {
        this.request = audioUrl()
          .then((url) => {
            this.audio.src = url;
          })
          .finally(() => {
            this.request = null;
          });
      }
      return this.request;
    }
    sound(player, running) {
      const a = this.audio;
      if (!a?.src) return;
      const t = player.t - player.adelay;
      if (!running || player.muted || t < 0 || t >= 24) {
        if (!a.paused) a.pause();
        return;
      }
      if (this.gain) {
        this.eq.gain.value = { Off: 0, Low: 3, Medium: 6, High: 9 }[player.boost];
        this.gain.gain.value = player.vol / 100;
      } else a.volume = Math.min(1, player.vol / 100);
      if (a.playbackRate !== player.speed) a.playbackRate = player.speed;
      if (!a.seeking && a.seekable.length && Math.abs(a.currentTime - t) > 0.12) a.currentTime = t;
      if (a.paused && !this.starting && !a.error) {
        this.starting = true;
        a.play()
          .catch((e) => {
            if (e.name !== 'AbortError') player.muted = true;
          })
          .finally(() => {
            this.starting = false;
          });
      }
    }
    stop() {
      this.audio?.pause();
      this.frames.clear();
    }
  }

  // The example only ranks the included sample titles and lives for one page load.
  function rank(titles, votes) {
    const signals = titles.filter((t) => votes.has(t.id));
    const genres = (t) => t.genres.split(' · ');
    return titles
      .filter((t) => !votes.has(t.id))
      .map((t) => {
        let score = t.rating / 10;
        const reasons = [];
        for (const source of signals) {
          const overlap = genres(source).filter((g) => genres(t).includes(g));
          score += overlap.length * votes.get(source.id);
          if (overlap.length && votes.get(source.id) > 0) reasons.push(overlap[0] + ' like ' + source.title);
        }
        return {
          ...t,
          score,
          reason: reasons[0] || genres(t)[0] + (signals.length ? ' · Explore more' : ' · Top rated'),
        };
      })
      .sort((a, b) => b.score - a.score);
  }

  if (typeof module !== 'undefined') module.exports = { PieceWindow, rank };
  else window.PhoenixPreview = { PieceWindow, Clip, rank };
})();
