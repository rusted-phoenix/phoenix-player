// The player in "Skip ahead": a short local clip, simulated pieces and the app's controls.
(() => {
  'use strict';
  const { PieceWindow, Clip } = window.PhoenixPreview;
  const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
  const STILL = 'img/clip/still.jpg';
  const DURATION = 24;
  const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const narrow = matchMedia('(max-width: 760px)');

  // Subset of the same Material Icons face used by the Flutter controls.
  const glyphs = {
    backArrow: 62834,
    left: 0xf63a,
    play: 0xf00a0,
    pause: 0xf0056,
    back10: 0xf00f8,
    fwd10: 0xf79e,
    vol: 0xf029a,
    volLow: 0xf0297,
    mute: 0xf0299,
    crop: 0xf581,
    subs: 0xf3fd,
    cast: 0xf622,
    pip: 0xf0097,
    full: 0xf7a6,
    expand: 0xf0032,
    check: 0xf636,
    close: 0xf647,
    refresh: 0xf00e9,
  };
  const ic = (name) => {
    const glyph =
      name === 'min'
        ? '<path d="M6 12h12"/>'
        : name === 'max'
          ? '<rect x="6" y="6" width="12" height="12" rx="1.5"/>'
          : `<text y="24" font-family="Phoenix Icons" font-size="24" fill="currentColor" stroke="none">${String.fromCodePoint(glyphs[name])}</text>`;
    return `<svg class="mi" viewBox="0 0 24 24" aria-hidden="true">${glyph}</svg>`;
  };
  const winButtons = `<span class="m-win">${ic('min')}</span><span class="m-win">${ic('max')}</span><span class="m-win">${ic('close')}</span>`;
  const fmt = (s) => {
    s = Math.max(0, Math.floor(s));
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`;
  };
  const percent = (f) => Math.round(f * 100);

  const LINES = {
    en: [
      '[A quiet conversation]',
      '[Wind howls]',
      '[A narrow alley]',
      '[Wings beat overhead]',
      '[A small dragon takes flight]',
      '[The dragon dives]',
    ],
    de: [
      '[Ein leises Gespräch]',
      '[Der Wind heult]',
      '[Eine schmale Gasse]',
      '[Flügelschläge]',
      '[Ein kleiner Drache fliegt los]',
      '[Der Drache stürzt herab]',
    ],
  };
  const SIZES = { S: 0.75, M: 1, L: 1.25, XL: 1.5 };
  const KEYS = [
    ['Space', 'Play or pause'],
    ['← →', 'Seek 10 seconds'],
    ['Shift + ← →', 'Seek one minute'],
    ['↑ ↓', 'Volume'],
    ['M', 'Mute'],
    ['F', 'Full screen'],
    ['C', 'Crop to fill'],
    ['J K L', 'Slower / normal / faster'],
    ['V', 'Subtitles'],
    ['G H', 'Subtitle timing'],
    ['Esc', 'Back'],
  ];
  const TIPS = {
    boost: 'Choose a boost level to lift speech. The preview uses a speech-frequency filter. Unmute to hear it.',
    subs: 'Switch between English and German scene captions, or try a different subtitle style.',
    sync: 'Adjust the audio delay by up to two seconds, or shift the captions in half-second steps.',
    speed: 'Change speed to see how quickly the playhead catches up with the available pieces.',
    mini: 'On Windows and macOS, the window shrinks to a small player that stays on top of your other apps. Select it to go back.',
    keys: 'Shortcuts work on Windows and macOS. Close the list, then try Space to pause, arrows to seek or change volume, J / K / L for speed and V for captions.',
  };

  const box = document.getElementById('player');
  const root = box.querySelector('[data-mock]');
  const scaler = root.parentElement;
  const query = (sel) => box.querySelector(sel);
  const connection = query('#connection');
  const map = query('[data-pieces]');
  const explain = query('.explain');
  const features = box.querySelectorAll('[data-feature]');

  const engine = new PieceWindow();
  const clip = new Clip();
  const cells = Array.from({ length: engine.count }, () => {
    const cell = document.createElement('span');
    cell.className = 'piece';
    map.append(cell);
    return cell;
  });
  const player = {
    t: 0,
    dur: DURATION,
    playing: true,
    speed: 1,
    vol: 100,
    muted: true,
    sub: 'off',
    size: 'M',
    boost: 'Off',
    adelay: 0,
    sdelay: 0,
    panel: null,
    crop: false,
    mini: false,
    osd: null,
  };

  let phone = narrow.matches;
  let expanded = false;
  let visible = false;
  let started = false;
  let waiting = false;
  let loading = false;
  let failed = false;
  let raf = 0;
  let lastFrame = 0;
  let lastPaint = 0;
  // A browser may restore an earlier choice on reload, so always read the control.
  const mbps = () => Number(connection.value);

  // ---- Markup -----------------------------------------------------------------------------
  const opt = (kind, id, label, right, on) =>
    `<button class="m-opt${on ? ' on' : ''}" data-${kind}="${id}"><span class="ck">${on ? ic('check') : ''}</span><span class="l">${label}</span><span class="r">${right}</span></button>`;
  const delayValue = () => (player.adelay > 0 ? '+' : '') + Math.round(player.adelay * 1000) + ' ms';

  function panelHtml(fresh) {
    const tab = player.panel;
    if (!tab) return '';
    if (tab === 'speed')
      return `<div class="m-pop rates" data-stop>${[0.5, 0.75, 1, 1.25, 1.5, 2].map((v) => opt('rate', v, v + '×', '', player.speed === v)).join('')}</div>`;
    if (tab === 'cast')
      return `<div class="m-pop" data-stop><div class="m-tabs">Cast to TV<button class="x" data-panel="close" aria-label="Close">${ic('close')}</button></div>Device discovery is available in the installed player. The preview stays in this tab.</div>`;
    const tabs = [
      ['subs', 'Subtitles'],
      ['audio', 'Audio'],
      ['sync', 'Sync'],
    ];
    let body = '';
    if (tab === 'subs') {
      const sub = (id, label, right) => opt('sub', id, label, right, player.sub === id);
      body = `${sub('off', 'Off', '')}
        <div class="m-group">Embedded in file</div>${sub('en', 'English', 'Scene captions')}${sub('de', 'Deutsch', 'Scene captions')}
        <div class="m-group">Appearance</div>${sub('local', 'Yellow captions', 'Style preview')}`;
    } else if (tab === 'audio') {
      const volume = phone
        ? `<div class="m-field"><div class="m-field-h"><button class="m-cb" data-mute title="Mute"></button><span>Volume</span><output data-volpanel>${player.vol}%</output></div>
          <input class="m-range" type="range" min="0" max="200" value="${player.vol}" aria-label="Volume" data-range="vol" style="--v:${player.vol / 2}%"></div>`
        : '';
      body = `${volume}
        <div class="m-field boost"><div class="m-group">Dialogue boost</div>
          <div class="m-seg">${['Off', 'Low', 'Medium', 'High'].map((b) => `<button data-boost="${b}" class="${player.boost === b ? 'on' : ''}" aria-pressed="${player.boost === b}">${b}</button>`).join('')}</div></div>
        <div class="m-field audio-delay"><div class="m-field-h"><span class="m-group">Audio delay</span><output>${delayValue()}</output>
          <button data-reset-delay aria-label="Reset audio delay" ${player.adelay === 0 ? 'disabled' : ''}>${ic('refresh')}</button></div>
          <input class="m-range" type="range" min="-2" max="2" step="0.05" value="${player.adelay}" aria-label="Audio delay" data-range="adelay" style="--v:${(player.adelay + 2) * 25}%"></div>
        <div class="m-audio-info">Default audio track only</div>`;
    } else {
      body = `<div class="m-field timing"><div class="m-group">Subtitle timing offset</div>
          <div class="m-step"><button data-sdelay="-0.5" aria-label="Earlier">-0.5s</button><output>${player.sdelay > 0 ? '+' : ''}${player.sdelay.toFixed(1)}s</output><button data-sdelay="0.5" aria-label="Later">+0.5s</button></div>
          <button class="m-reset-timing" data-reset-timing ${player.sdelay === 0 ? 'disabled' : ''}>Reset timing${phone ? '' : ' (G / H keys)'}</button></div>
        <div class="m-field sub-size"><div class="m-group">Subtitle size</div>
          <div class="m-seg">${Object.keys(SIZES)
            .map(
              (size) =>
                `<button data-size="${size}" class="${player.size === size ? 'on' : ''}" aria-pressed="${player.size === size}">${size}</button>`,
            )
            .join('')}</div></div>`;
    }
    return `<div class="m-pop tracks${fresh ? ' fresh' : ''}" data-stop>
      <div class="m-tabs">${tabs.map(([id, label]) => `<button class="m-tab${tab === id ? ' on' : ''}" data-ptab="${id}" aria-pressed="${tab === id}">${label}</button>`).join('')}<button class="x" data-panel="close" title="Close">${ic('close')}</button></div>
      ${body}
    </div>`;
  }

  const track = `<div class="m-track" data-track role="slider" aria-label="Seek" tabindex="0" aria-valuemin="0" aria-valuemax="100" aria-valuenow="0"><div class="m-downloaded"></div><div class="buf" data-buf></div><div class="played" data-played></div><div class="knob" data-knob></div></div>`;

  function playerHtml() {
    const title = 'Sintel · Trailer';
    const stats = '<span class="m-stats" data-stats></span>';
    // A phone has no mini player, so Back has nowhere to go in this demo.
    const titleBar = phone
      ? `<span class="m-back">${ic('backArrow')}<span>${title}</span></span>${stats}`
      : `<button class="m-back" data-mini title="Back">${ic('left')}Back</button><span class="m-ptitle">${title}</span>${stats}<span class="m-winbar">${winButtons}</span>`;
    return `<div class="m-player" data-player>
      <div class="m-video" style="background-image:url(${STILL})"></div><div class="m-spin" aria-hidden="true"></div>
      <div class="m-shade"></div>
      <div class="m-sub" data-subline></div>
      <div class="m-osd" data-osd></div>
      <div class="m-ptop">${titleBar}</div>
      <div class="m-pbottom">
        <div class="m-scrub"><span data-cur>0:00</span>${track}<span><span data-dur></span><span data-ends></span></span></div>
        <div class="m-ctrl">
          <div class="m-island">
            <button class="m-cb" data-pp></button>
            <button class="m-cb" data-skip="-10" title="Back 10 s (←)">${ic('back10')}</button>
            <button class="m-cb" data-skip="10" title="Forward 10 s (→)">${ic('fwd10')}</button>
            ${phone ? '' : `<div class="m-vol"><button class="m-cb" data-mute></button><input type="range" min="0" max="200" value="${player.vol}" aria-label="Volume" data-range="vol"></div>`}
          </div>
          <div class="m-island">
            <button class="m-cb" data-speed title="Speed (J / K / L)"></button>
            <button class="m-cb" data-crop title="Crop to fill (C)">${ic('crop')}</button>
            <button class="m-cb" data-panel="subs" title="Audio and subtitles">${ic('subs')}<span>Audio &amp; subtitles</span></button>
            <button class="m-cb" data-panel="cast" title="Cast">${ic('cast')}</button>
            ${phone ? '' : `<button class="m-cb" data-mini title="Mini player">${ic('pip')}</button><button class="m-cb" data-full title="Full screen (F)">${ic('full')}</button>`}
          </div>
        </div>
      </div>
      <div data-panelhost></div>
    </div>`;
  }

  // The app's own window shrinks to this player, so a plain desktop shows behind it.
  const miniHtml = () => `<div class="m-desk" aria-hidden="true"><i style="background-image:url(${STILL})"></i>
      <div class="m-ghost"><b></b><p></p><p></p><p></p><p></p><p></p></div></div>
    <div class="m-minip" data-minip data-unmini style="background-image:url(${STILL})">
      <div class="m-shade"></div><span class="t">Sintel · Trailer</span>
      <div class="bar"><button class="m-cb" data-pp></button>${track}<button class="m-cb" data-unmini title="Back to the full window">${ic('expand')}</button></div>
    </div>`;

  const keysHtml = `<div class="modal-bg" data-keys><section class="utility" role="dialog" aria-label="Keyboard shortcuts"><div class="m-tabs"><h3>Keyboard shortcuts</h3><button class="x" aria-label="Close" data-dismiss>${ic('close')}</button></div>
    <dl class="key-list">${KEYS.map(([k, l]) => `<dt><kbd>${k}</kbd></dt><dd>${l}</dd>`).join('')}</dl></section></div>`;

  // ---- Drawing ----------------------------------------------------------------------------
  function drawPieces(frac, { first, limit }) {
    cells.forEach((cell, i) => {
      const cls = engine.have[i] ? 'piece have' : started && i === engine.active ? 'piece get' : 'piece';
      if (cell.className !== cls) cell.className = cls;
    });
    map.setAttribute('aria-valuenow', percent(frac));
    map.setAttribute('aria-valuetext', fmt(player.t) + ' of ' + fmt(player.dur));
    query('.needle').style.left = frac * 100 + '%';
    query('.window').style.left = (first / engine.count) * 100 + '%';
    query('.window').style.width = ((limit - first) / engine.count) * 100 + '%';
    const label = failed
      ? 'Clip unavailable'
      : player.t >= player.dur
        ? 'Finished'
        : !player.playing
          ? 'Paused'
          : loading
            ? 'Loading clip'
            : waiting
              ? first
                ? 'Fetching this scene'
                : 'Starting'
              : 'Playing';
    query('[data-status]').textContent = `${label} · ${percent(engine.total / engine.count)}% downloaded`;
  }

  function setIcon(button, name, label, hint) {
    if (!button || button.dataset.icon === name) return;
    button.dataset.icon = name;
    button.innerHTML = ic(name);
    button.setAttribute('aria-label', label);
    button.title = `${label} (${hint})`;
  }

  function tickUi() {
    const host = root.querySelector('[data-player], [data-minip]');
    if (!host) return;
    const q = (sel) => host.querySelector(sel);
    const frac = player.t / player.dur;
    const range = engine.at(frac);
    waiting = engine.buffering(frac, waiting);
    drawPieces(frac, range);
    host.classList.toggle('buffering', (waiting || loading) && player.playing);
    host.classList.toggle('cropped', player.crop);
    const rail = q('[data-track]');
    rail.setAttribute('aria-valuenow', percent(frac));
    rail.setAttribute('aria-valuetext', fmt(player.t) + ' of ' + fmt(player.dur));
    q('[data-played]').style.width = q('[data-knob]').style.left = `${frac * 100}%`;
    q('[data-buf]').style.width = `${Math.max(frac, range.end / engine.count) * 100}%`;
    const parts = q('.m-downloaded');
    if (parts.dataset.total !== String(engine.total)) {
      parts.dataset.total = engine.total;
      parts.style.background = engine.downloadedRail();
    }
    setIcon(q('[data-pp]'), player.playing ? 'pause' : 'play', player.playing ? 'Pause' : 'Play', 'Space');
    if (player.mini) return;

    q('[data-cur]').textContent = fmt(player.t);
    q('[data-dur]').textContent = fmt(player.dur);
    q('[data-speed]').textContent = `${player.speed}×`;
    const end = new Date(Date.now() + ((player.dur - player.t) / player.speed) * 1000);
    q('[data-ends]').textContent =
      ' · Ends at ' + end.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
    const silent = player.muted || player.vol === 0;
    host.querySelectorAll('[data-mute]').forEach((button) => {
      setIcon(button, silent ? 'mute' : player.vol < 50 ? 'volLow' : 'vol', silent ? 'Unmute' : 'Mute', 'M');
    });
    const volume = q('[data-volpanel]');
    if (volume) volume.textContent = `${player.vol}%`;
    host.querySelectorAll('input[data-range="vol"]').forEach((input) => {
      input.value = player.vol;
      input.classList.toggle('boost', player.vol > 100);
      input.style.setProperty('--v', `${player.vol / 2}%`);
    });

    const pct = percent(engine.total / engine.count);
    const rate = mbps() * 125000;
    const speed =
      rate < 1048576 ? Math.round(rate / 1024) + ' KB/s' : (rate / 1048576).toFixed(1) + ' MB/s';
    const stats = pct === 100 ? '100%<i></i>↓ 0 B/s<i></i>0 peers' : `${pct}%<i></i>↓ ${speed}<i></i>24 peers`;
    if (q('[data-stats]').innerHTML !== stats) q('[data-stats]').innerHTML = stats;

    const line = q('[data-subline]');
    const at = player.t - player.sdelay;
    const text =
      player.sub !== 'off' && at >= 0 && at % 4 < 3.7
        ? LINES[player.sub === 'de' ? 'de' : 'en'][Math.floor(at / 4)] || ''
        : '';
    line.className = `m-sub${player.sub === 'local' ? ' yellow' : ''}${player.sub === 'de' ? ' boxed' : ''}`;
    line.style.setProperty('--sub-size', SIZES[player.size]);
    if (line.textContent !== text) line.innerHTML = text ? `<span>${text}</span>` : '';
  }

  function osd(text) {
    const el = root.querySelector('[data-osd]');
    if (!el) return;
    el.textContent = text;
    el.classList.add('show');
    clearTimeout(player.osd);
    player.osd = setTimeout(() => el.classList.remove('show'), 900);
  }

  function renderPanel(fresh = false) {
    const host = root.querySelector('[data-panelhost]');
    if (!host) return;
    host.innerHTML = panelHtml(fresh);
    labelButtons(host);
    root
      .querySelector('[data-panel="subs"]')
      .classList.toggle('on', ['audio', 'sync', 'subs'].includes(player.panel));
    tickUi();
  }

  const labelButtons = (host) =>
    host.querySelectorAll('button[title]').forEach((el) => el.setAttribute('aria-label', el.title));

  function render() {
    root.innerHTML = player.mini ? miniHtml() : playerHtml();
    labelButtons(root);
    fit();
    renderPanel();
    tickUi();
    schedule();
  }

  // ---- Playback ---------------------------------------------------------------------------
  const live = () => visible && !document.hidden;

  function frame(now) {
    raf = 0;
    if (!live()) return;
    const delta = lastFrame ? Math.min(0.15, (now - lastFrame) / 1000) : 0;
    lastFrame = now;
    const range = engine.advance(player.t / player.dur, started ? delta : 0, mbps());
    waiting = engine.buffering(player.t / player.dur, waiting);
    const result = clip.draw(root.querySelector('.m-video, .m-minip'), player.t);
    loading = result === 'loading';
    if (result === 'error' && !failed) {
      failed = true;
      player.playing = false;
      osd('Could not load the preview clip');
    }
    const running = player.playing && !waiting && !loading && !failed;
    clip.sound(player, running);
    if (running) {
      player.t = Math.min((range.end / engine.count) * player.dur, player.t + delta * player.speed);
      if (player.t >= player.dur) {
        player.playing = false;
        clip.sound(player, false);
        tickUi();
      }
    }
    if (now - lastPaint > 70 || !delta) {
      lastPaint = now;
      tickUi();
    }
    if (!failed && (loading || player.playing || (started && engine.total < engine.count)))
      raf = requestAnimationFrame(frame);
    else tickUi();
  }

  function schedule() {
    if (!live()) {
      cancelAnimationFrame(raf);
      raf = lastFrame = 0;
      clip.stop();
      return;
    }
    if (!raf) {
      lastFrame = 0;
      raf = requestAnimationFrame(frame);
    }
  }

  function togglePlayback(announce = false) {
    if (failed) {
      osd('Clip unavailable');
      return;
    }
    started = true;
    if (player.t >= player.dur) {
      player.t = 0;
      player.playing = true;
    } else player.playing = !player.playing;
    if (announce) osd(player.playing ? 'Playing' : 'Paused');
    tickUi();
    schedule();
  }

  function seek(sec) {
    started = true;
    player.t = clamp(sec, 0, player.dur);
    if (player.t >= player.dur) player.playing = false;
    osd(fmt(player.t));
    tickUi();
    schedule();
  }

  function unmute(on) {
    player.muted = !on;
    if (!on) return;
    if (!player.vol) player.vol = 100;
    clip.enableAudio()?.catch(() => {
      player.muted = true;
      osd('Could not load the preview audio');
      tickUi();
    });
  }

  function mini(on) {
    if (on && phone) return;
    if (document.fullscreenElement === scaler) fullscreen();
    player.mini = on;
    player.panel = null;
    render();
  }

  // ---- Actions ----------------------------------------------------------------------------
  const keysOpen = () => root.querySelector('[data-keys]');
  function openKeys() {
    if (keysOpen()) return;
    root.insertAdjacentHTML('beforeend', keysHtml);
    root.firstElementChild.inert = true;
    root.querySelector('[data-dismiss]').focus({ preventScroll: true });
  }
  function closeKeys() {
    keysOpen()?.remove();
    root.firstElementChild.inert = false;
  }

  function action(d) {
    if ('dismiss' in d) closeKeys();
    else if ('pp' in d) togglePlayback();
    else if (d.skip) seek(player.t + Number(d.skip));
    else if ('mute' in d) unmute(player.muted);
    else if ('mini' in d) mini(true);
    else if ('unmini' in d) mini(false);
    else if ('full' in d) fullscreen();
    else if ('crop' in d) {
      player.crop = !player.crop;
      osd(player.crop ? 'Crop to fill' : 'Fit to screen');
    } else if ('speed' in d || d.panel) {
      const name = d.panel || 'speed';
      const same = name === player.panel || (name === 'subs' && ['audio', 'sync'].includes(player.panel));
      player.panel = name === 'close' || same ? null : name;
      renderPanel(true);
    } else {
      if (d.rate) {
        player.speed = Number(d.rate);
        player.panel = null;
      }
      if (d.ptab) player.panel = d.ptab;
      if (d.sub) player.sub = d.sub;
      if (d.boost) player.boost = d.boost;
      if (d.size) {
        player.size = d.size;
        osd('Subtitle size ' + SIZES[d.size] * 100 + '%');
      }
      if ('resetDelay' in d) player.adelay = 0;
      if ('resetTiming' in d) player.sdelay = 0;
      if (d.sdelay) player.sdelay += Number(d.sdelay);
      if (d.sdelay || 'resetTiming' in d) osd('Subtitles ' + player.sdelay + ' s');
      const [key, value] = Object.entries(d)[0];
      renderPanel();
      // The panel was drawn again: keep the keyboard on the button that was pressed.
      const name = key.replace(/[A-Z]/g, (c) => '-' + c.toLowerCase());
      root.querySelector(`[data-panelhost] [data-${name}="${value}"]`)?.focus({ preventScroll: true });
    }
    tickUi();
    schedule();
  }

  root.addEventListener('click', (e) => {
    if (e.target.closest('input,[data-track]')) return;
    const el = e.target.closest('button,[data-minip]');
    if (keysOpen() && !e.target.closest('.utility')) closeKeys();
    else if (el) action(el.dataset);
    else if (!player.mini && !e.target.closest('[data-stop],.m-island,.m-ptop,.m-scrub,.utility')) {
      if (player.panel) {
        player.panel = null;
        renderPanel();
      } else togglePlayback();
    }
    if (!root.contains(document.activeElement)) root.focus({ preventScroll: true });
  });

  root.addEventListener('input', (e) => {
    const input = e.target;
    if (input.dataset.range === 'vol') {
      player.vol = Number(input.value);
      unmute(player.vol > 0);
      tickUi();
    } else if (input.dataset.range === 'adelay') {
      player.adelay = Number(input.value);
      input.style.setProperty('--v', (player.adelay + 2) * 25 + '%');
      input.parentElement.querySelector('output').textContent = delayValue();
      input.parentElement.querySelector('[data-reset-delay]').disabled = player.adelay === 0;
    }
  });

  function drag(e) {
    const bar = e.target.closest('[data-track],[data-pieces]');
    if (!bar || e.button !== 0) return;
    bar.focus({ preventScroll: true });
    bar.setPointerCapture(e.pointerId);
    const update = (ev) => {
      const rect = bar.getBoundingClientRect();
      seek(((ev.clientX - rect.left) / rect.width) * player.dur);
    };
    update(e);
    bar.onpointermove = update;
    bar.onlostpointercapture = () => {
      bar.onpointermove = null;
    };
  }
  root.addEventListener('pointerdown', drag);
  map.addEventListener('pointerdown', drag);

  function sliderKey(e) {
    if (!e.target.matches('[role=slider]')) return false;
    const delta = e.shiftKey ? 60 : 1;
    const times = { ArrowLeft: player.t - delta, ArrowRight: player.t + delta, Home: 0, End: player.dur };
    if (!(e.key in times)) return false;
    e.preventDefault();
    seek(times[e.key]);
    return true;
  }
  map.addEventListener('keydown', sliderKey);

  const keyActions = {
    ' ': () => togglePlayback(true),
    ArrowLeft: (e) => seek(player.t - (e.shiftKey ? 60 : 10)),
    ArrowRight: (e) => seek(player.t + (e.shiftKey ? 60 : 10)),
    ArrowUp: () => {
      player.vol = clamp(player.vol + 10, 0, 200);
      unmute(true);
      osd(player.vol + '%');
    },
    ArrowDown: () => {
      player.vol = clamp(player.vol - 10, 0, 200);
      unmute(player.vol > 0);
      osd(player.vol + '%');
    },
    m: () => unmute(player.muted),
    f: () => fullscreen(),
    c: () => action({ crop: '' }),
    j: () => {
      player.speed = Math.max(0.25, player.speed - 0.25);
    },
    k: () => {
      player.speed = 1;
    },
    l: () => {
      player.speed = Math.min(3, player.speed + 0.25);
    },
    v: () => {
      player.sub = player.sub === 'off' ? 'en' : 'off';
    },
    g: () => {
      player.sdelay -= 0.5;
    },
    h: () => {
      player.sdelay += 0.5;
    },
  };

  root.addEventListener('keydown', (e) => {
    if (e.key === 'Escape') {
      if (document.fullscreenElement === scaler) {
        e.stopPropagation();
        return;
      }
      e.preventDefault();
      e.stopPropagation();
      if (keysOpen()) {
        closeKeys();
        root.focus({ preventScroll: true });
      } else if (player.panel) {
        player.panel = null;
        renderPanel();
        root.focus({ preventScroll: true });
      } else if (expanded) expand();
      else if (!player.mini) mini(true);
      return;
    }
    if (e.target.matches('input') || e.ctrlKey || e.metaKey || e.altKey || sliderKey(e)) return;
    if (e.target.matches('button') && (e.key === ' ' || e.key === 'Enter')) return;
    if (player.mini || keysOpen()) return;
    if (e.key === '?') {
      openKeys();
      return;
    }
    const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    if (!Object.hasOwn(keyActions, key)) return;
    e.preventDefault();
    keyActions[key](e);
    if ('jkl'.includes(key)) osd(player.speed + '×');
    if ('gh'.includes(key)) osd('Subtitles ' + player.sdelay + ' s');
    if (player.panel) renderPanel();
    tickUi();
  });

  // ---- Size -------------------------------------------------------------------------------
  // Keep the app's coordinate system. Expanded desktop uses the available space at native
  // scale. The phone flows at its real width instead of miniaturizing.
  function fit() {
    const max = scaler.clientWidth;
    if (!max) return;
    const native = document.fullscreenElement === scaler;
    const full = expanded || native;
    const height = native ? innerHeight : Math.max(260, innerHeight - query('.preview-bar').offsetHeight - 40);
    let w = native ? max : Math.min(max, 410);
    let h = full ? height : 420;
    let s = 1;
    if (!phone) {
      w = full ? Math.max(1160, max) : 1540;
      s = Math.min(1, max / w);
      h = full ? Math.max(560, height / s) : 750;
    }
    root.style.width = w + 'px';
    root.style.height = h + 'px';
    root.style.setProperty('--s', s);
    root.style.left = (max - w * s) / 2 + 'px';
    scaler.style.height = h * s + 'px';
    box.dataset.mode = phone ? 'phone' : 'desktop';
  }

  async function fullscreen() {
    if (document.fullscreenElement === scaler) {
      await document.exitFullscreen();
      return;
    }
    if (!document.fullscreenEnabled) {
      expand();
      return;
    }
    try {
      await scaler.requestFullscreen();
      root.focus({ preventScroll: true });
    } catch {
      expand();
    }
  }

  let previousFocus;
  function expand() {
    expanded = !expanded;
    if (expanded) previousFocus = document.activeElement;
    else if (player.playing) {
      player.playing = false;
      clip.sound(player, false);
    }
    box.classList.toggle('expanded', expanded);
    query('[data-expand]').textContent = expanded ? 'Close preview' : 'Expand preview';
    for (let node = box; node !== document.body; node = node.parentElement) {
      for (const other of node.parentElement.children) {
        if (other !== node && !['SCRIPT', 'STYLE'].includes(other.tagName)) other.inert = expanded;
      }
    }
    fit();
    tickUi();
    if (expanded) {
      box.scrollTop = 0;
      root.focus({ preventScroll: true });
    } else (previousFocus?.isConnected ? previousFocus : query('[data-expand]')).focus({ preventScroll: true });
    schedule();
  }

  // ---- Toolbar ----------------------------------------------------------------------------
  function describe() {
    explain.textContent =
      mbps() < 4
        ? 'This film needs 4 Mbps, so on a slower connection it stops to catch up. Skip to any scene, or pick a faster connection to see Phoenix read ahead.'
        : 'The connection is faster than the film, so the download stays ahead of you. Skip to any scene, or try a control above.';
    features.forEach((b) => b.setAttribute('aria-pressed', false));
  }

  function restart(autoplay = true) {
    Object.assign(player, { t: 0, speed: 1, vol: 100, muted: true, sub: 'off', size: 'M', boost: 'Off' });
    Object.assign(player, { adelay: 0, sdelay: 0, panel: null, crop: false, mini: false, playing: autoplay });
    started = autoplay;
    failed = loading = false;
    waiting = true;
    engine.reset();
    describe();
    render();
  }

  // A visitor can reach Restart while only the toolbar is on screen.
  // Keep the player visible so the off-screen pause doesn't swallow the action.
  function revealPlayer() {
    const bounds = scaler.getBoundingClientRect();
    if (bounds.top < 0 || bounds.top > innerHeight * 0.65 || bounds.bottom < innerHeight * 0.35) {
      scaler.scrollIntoView({ block: 'center', behavior: 'instant' });
    }
  }

  query('[data-restart]').onclick = () => {
    restart();
    revealPlayer();
  };
  query('[data-expand]').onclick = expand;
  connection.onchange = () => {
    describe();
    tickUi();
    schedule();
  };
  features.forEach((button) => {
    button.onclick = () => {
      const feature = button.dataset.feature;
      closeKeys();
      if (player.mini) mini(false);
      if (player.t >= player.dur) restart();
      if (feature === 'boost') player.boost = 'Medium';
      if (feature === 'subs') player.sub = 'en';
      player.panel = { boost: 'audio', subs: 'subs', sync: 'audio', speed: 'speed' }[feature] || null;
      if (!started && feature !== 'keys') togglePlayback();
      if (feature === 'mini') mini(true);
      else {
        renderPanel(true);
        if (feature === 'keys') openKeys();
        if (feature === 'sync') root.querySelector('[data-range=adelay]').focus({ preventScroll: true });
      }
      features.forEach((b) => b.setAttribute('aria-pressed', b === button));
      explain.textContent = TIPS[feature];
      revealPlayer();
      schedule();
    };
  });
  box.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && expanded) expand();
  });

  narrow.addEventListener('change', () => {
    phone = narrow.matches;
    if (phone) player.mini = false;
    render();
  });
  new IntersectionObserver(
    ([entry]) => {
      visible = entry.isIntersecting && entry.intersectionRatio >= 0.25;
      schedule();
    },
    { threshold: [0, 0.25] },
  ).observe(scaler);
  document.addEventListener('visibilitychange', schedule);
  document.addEventListener('fullscreenchange', fit);
  new ResizeObserver(fit).observe(scaler);
  window.addEventListener('resize', fit);

  root.tabIndex = 0;
  root.setAttribute('role', 'region');
  root.setAttribute('aria-label', 'Phoenix Player interactive preview');
  query('.mock-fallback').remove();
  restart(!still);
})();
