// The three previews share the same sample library and player implementation.
(() => {
  'use strict';
  const { PieceWindow, Clip, rank } = window.PhoenixPreview;
  const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
  const IMG = 'img/mock/';
  const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
  const touch = matchMedia('(pointer: coarse)').matches;
  const narrow = matchMedia('(max-width: 760px)');
  let expanded = null;

  // Subset of the same Material Icons face used by the Flutter controls.
  const glyphs = {
    home: 0xf596,
    backArrow: 62834,
    tvSubs: 983535,
    movies: 0xf8e7,
    series: 0xf860,
    library: 0xf027a,
    tvHome: 0xf7f5,
    tvMovies: 0xf1f5,
    tvSeries: 0xf025d,
    watched: 0xf634,
    keys: 0xf13c,
    play: 0xf00a0,
    pause: 0xf0056,
    back10: 0xf00f8,
    fwd10: 0xf79e,
    vol: 0xf029a,
    volLow: 0xf0297,
    mute: 0xf0299,
    crop: 0xf581,
    fit: 0xf766,
    subs: 0xf3fd,
    cast: 0xf622,
    pip: 0xf0097,
    full: 0xf7a6,
    exit: 0xf7a5,
    expand: 0xf0032,
    left: 0xf63a,
    right: 0xf63b,
    down: 0xf82b,
    heart: 0xf737,
    liked: 0xf738,
    eye: 0xf4a1,
    check: 0xf636,
    search: 0xf013d,
    dl: 0xf6e0,
    download: 0xf6df,
    link: 0xf85a,
    external: 0xf0034,
    hide: 0xf43d,
    undo: 0xf0261,
    tune: 0xf0258,
    gear: 0xf0164,
    close: 0xf647,
    star: 0xf01d4,
    replay: 0xf00fc,
    folder: 0xf77d,
    refresh: 0xf00e9,
    sort: 983464,
    list: 63378,
    seen: 983699,
    done: 63029,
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

  // ---- Catalog (free-to-share films only) ------------------------------------------------
  const T = (id, title, year, genres, rating, mins, about, extra = {}) => ({
    id,
    title,
    year,
    genres,
    rating,
    mins,
    about,
    poster: `${IMG}p-${id}.jpg`,
    ...extra,
  });
  const TITLES = [
    T(
      'sintel',
      'Sintel',
      2010,
      'Animation · Fantasy',
      7.6,
      14.8,
      'A young woman searches the frozen mountains for the baby dragon she once nursed back to health.',
      { backdrop: 'bd-sintel', frame: 'frame-sintel' },
    ),
    T(
      'bunny',
      'Big Buck Bunny',
      2008,
      'Animation · Comedy',
      6.8,
      9.93,
      'A gentle giant of a rabbit takes comic revenge on three forest bullies.',
      { backdrop: 'bd-bunny' },
    ),
    T(
      'tears',
      'Tears of Steel',
      2012,
      'Sci-Fi · Short',
      5.6,
      12.23,
      'In a future Amsterdam, a group of scientists stage a desperate plan to save the world from robots.',
      { backdrop: 'bd-tears' },
    ),
    T(
      'elephants',
      'Elephants Dream',
      2006,
      'Animation · Sci-Fi',
      5.6,
      10.9,
      'Two men wander a vast machine that seems to rebuild itself around them.',
      { backdrop: 'bd-elephants' },
    ),
    T(
      'nightdead',
      'Night of the Living Dead',
      1968,
      'Horror',
      7.8,
      96,
      'Strangers barricade themselves in a farmhouse as the dead rise outside.',
      { backdrop: 'bd-nightdead' },
    ),
    T(
      'charade',
      'Charade',
      1963,
      'Comedy · Mystery',
      7.8,
      113,
      'A widow in Paris is chased by men who want the fortune her husband stole.',
    ),
    T(
      'girlfriday',
      'His Girl Friday',
      1940,
      'Comedy · Romance',
      7.8,
      92,
      'A newspaper editor schemes to win back his star reporter, who is also his ex-wife.',
    ),
    T(
      'caligari',
      'The Cabinet of Dr. Caligari',
      1920,
      'Horror · Thriller',
      8.0,
      76,
      'A hypnotist and his sleepwalker arrive at a fair, and a string of murders follows.',
    ),
    T(
      'nosferatu',
      'Nosferatu',
      1922,
      'Horror · Fantasy',
      7.8,
      94,
      'An estate agent travels to Transylvania and brings a vampire’s shadow home with him.',
    ),
    T(
      'trip',
      'A Trip to the Moon',
      1902,
      'Adventure · Sci-Fi',
      8.1,
      13,
      'Astronomers fire a capsule at the Moon and meet its strange inhabitants.',
    ),
    T(
      'lastman',
      'The Last Man on Earth',
      1964,
      'Sci-Fi · Horror',
      6.7,
      86,
      'The lone survivor of a plague hunts the infected by day and hides from them by night.',
    ),
    T(
      'littleshop',
      'The Little Shop of Horrors',
      1960,
      'Comedy · Horror',
      6.2,
      72,
      'A florist’s clerk raises a plant with an appetite for human blood.',
    ),
    T(
      'plan9',
      'Plan 9 from Outer Space',
      1959,
      'Sci-Fi · Horror',
      3.9,
      79,
      'Aliens raise the dead to stop humanity from building a doomsday weapon.',
    ),
  ];
  const SHOW = {
    id: 'pioneer',
    title: 'Pioneer One',
    year: 2010,
    genres: 'Drama · Sci-Fi',
    rating: 6.6,
    series: true,
    poster: `${IMG}p-pioneer.jpg`,
    backdrop: 'bd-pioneer',
    about: 'A capsule falls from the sky carrying a man who says he comes from a lost Soviet mission to Mars.',
    eps: [
      ['Earthfall', 'Jun 16, 2010'],
      ['The Man From Mars', 'Dec 15, 2010'],
      ['Alone in the Night', 'Mar 28, 2011'],
      ['Triangular Diplomacy', 'Apr 28, 2011'],
      ['Sea Change', 'Oct 5, 2011'],
      ['War of the World', 'Dec 13, 2011'],
    ],
  };
  const popular = [
    'sintel',
    'bunny',
    'tears',
    'elephants',
    'nightdead',
    'lastman',
    'caligari',
    'littleshop',
    'charade',
    'girlfriday',
    'plan9',
    'nosferatu',
    'trip',
  ];
  const byId = Object.fromEntries([...TITLES, SHOW].map((t) => [t.id, t]));
  const esc = (s) =>
    String(s).replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
  const rating = (t, cls = 'tr') => `<span class="m-chip ${cls}">${ic('star')}${t.rating.toFixed(1)}</span>`;
  const winButtons = () =>
    `<span class="m-win">${ic('min')}</span><span class="m-win">${ic('max')}</span><span class="m-win">${ic('close')}</span>`;
  const header = (eyebrow, title) =>
    `<div class="m-head"><div class="m-eyebrow">${eyebrow}</div><div class="m-title">${title}</div></div>`;
  const fmt = (s) => {
    s = Math.max(0, Math.floor(s));
    const h = Math.floor(s / 3600),
      m = Math.floor((s % 3600) / 60),
      x = s % 60;
    return h
      ? `${h}:${String(m).padStart(2, '0')}:${String(x).padStart(2, '0')}`
      : `${m}:${String(x).padStart(2, '0')}`;
  };

  const votes = new Map();
  const choices = document.querySelector('[data-choices]');
  const picks = document.querySelector('[data-picks]');
  function recommend() {
    choices.innerHTML = ['sintel', 'tears', 'nightdead']
      .map((id) => {
        const t = byId[id];
        return `<article class="choice"><img src="${IMG}${t.backdrop}.jpg" loading="lazy" alt="">
        <h4>${esc(t.title)}</h4><div><button data-like="${id}" aria-pressed="${votes.get(id) === 1}">♡ Like</button>
        <button data-hide="${id}" aria-pressed="${votes.get(id) === -1}">Not interested</button></div></article>`;
      })
      .join('');
    picks.innerHTML = rank(TITLES, votes)
      .slice(0, 6)
      .map(
        (t) =>
          `<div class="pick"><img src="${t.poster}" alt="" loading="lazy"><strong>${esc(t.title)}</strong><small>${esc(t.reason)}</small></div>`,
      )
      .join('');
    document.dispatchEvent(new Event('pickschange'));
  }
  choices.addEventListener('click', (e) => {
    const btn = e.target.closest('button');
    if (!btn) return;
    const id = btn.dataset.like || btn.dataset.hide;
    const vote = btn.dataset.like ? 1 : -1;
    if (votes.get(id) === vote) votes.delete(id);
    else votes.set(id, vote);
    recommend();
    choices.querySelector(`[data-${vote === 1 ? 'like' : 'hide'}="${id}"]`).focus({ preventScroll: true });
  });
  document.querySelector('[data-reset]').onclick = () => {
    votes.clear();
    recommend();
  };
  recommend();

  function mount(root) {
    const scaler = root.parentElement;
    const box = root.closest('.preview');
    const guided = box.classList.contains('guided');
    const cue = box.querySelector('[data-cue]');
    const replay = box.querySelector('[data-replay]');
    const query = (sel) => box.querySelector(sel);
    const engine = new PieceWindow();
    const clip = new Clip();
    const map = query('[data-pieces]');
    const cells = Array.from({ length: map ? engine.count : 0 }, () => {
      const cell = document.createElement('span');
      cell.className = 'piece';
      map.append(cell);
      return cell;
    });
    const defaultLayout = () => (narrow.matches ? 'phone' : box.classList.contains('devices') ? 'tv' : 'desktop');
    const state = {
      fav: new Set(['sintel', 'nightdead', 'nosferatu', 'pioneer']),
      seen: new Set(['bunny', 'elephants', 'trip']),
      seenEp: new Set([0, 1]),
      tab: 'home',
      stack: [],
      view: { name: 'home' },
      layout: defaultLayout(),
      manual: false,
      search: '',
      order: 'Popular',
      year: '',
      genre: 'All',
      excluded: new Set(),
      tvFocus: 'pioneer',
      panel: null,
    };
    const posterArt = (t) => {
      const watched = state.seen.has(t.id);
      const favorite = state.fav.has(t.id);
      const img = `<img src="${t.poster}" alt="" loading="lazy">`;
      if (state.layout === 'tv') return `<div class="m-pimg">${img}</div>`;
      return `<div class="m-pimg">
        <button class="m-cover" data-open="${t.id}" aria-label="Open ${esc(t.title)}">${img}<span class="m-play-disc">${ic('play')}</span></button>${rating(t)}
        ${watched ? `<span class="m-pmark">${ic('check')}</span>` : ''}
        <div class="m-quick">
          <button data-seen="${t.id}" aria-pressed="${watched}" title="Mark ${esc(t.title)} ${watched ? 'unwatched' : 'watched'}">${ic(watched ? 'seen' : 'eye')}</button>
          <button data-fav="${t.id}" aria-pressed="${favorite}" title="${favorite ? 'Remove' : 'Add'} ${esc(t.title)} ${favorite ? 'from' : 'to'} Favorites">${ic(favorite ? 'liked' : 'heart')}</button>
        </div>
      </div>`;
    };
    const poster = (t, sub) => `
      <div class="m-poster${state.seen.has(t.id) ? ' watched' : ''}" ${state.layout === 'tv' ? `data-open="${t.id}"` : ''} title="${esc(t.title)}">
        ${posterArt(t)}
        <h5>${esc(t.title)}</h5>
        ${sub || `<small>${t.year}</small>`}
      </div>`;

    const tabs = [
      ['home', 'Home'],
      ['movies', 'Movies'],
      ['series', 'Series'],
      ['favorites', 'Favorites'],
      ['watched', 'Watched'],
    ];
    const brand = '<img src="img/icon.png" alt="">';
    const tool = (name, icon, label) =>
      `<button class="m-icon" data-tool="${name}" title="${label}" aria-label="${label}">${ic(icon)}</button>`;
    function topBar() {
      if (state.layout === 'phone') {
        const items = [...tabs.slice(0, 3), ['library', 'Library']];
        return `${state.tab === 'home' ? `<div class="phone-top"><div class="wordmark">${brand} Phoenix <b>Player</b></div>${tool('settings', 'gear', 'Settings')}</div>` : ''}
        <div class="dock">${items.map(([id, label]) => `<button data-tab="${id}" class="${state.tab === id || (id === 'library' && ['favorites', 'watched'].includes(state.tab)) ? 'on' : ''}">${ic(id)}${label}</button>`).join('')}</div>`;
      }
      if (state.layout === 'tv') {
        return `<div class="rail">${brand}${tool('search', 'search', 'Search')}
        ${tabs.map(([id, label]) => `<button data-tab="${id}" aria-label="${label}" class="${state.tab === id ? 'on' : ''}">${ic({ home: 'tvHome', movies: 'tvMovies', series: 'tvSeries', favorites: 'heart', watched: 'watched' }[id])}<span>${label}</span></button>`).join('')}
        ${tool('settings', 'tune', 'Settings')}</div>`;
      }
      return `<div class="m-top"><div class="m-island"><span class="m-brand">${brand}</span>
      ${tabs.map(([id, label]) => `<button class="m-pill${state.tab === id ? ' on' : ''}" data-tab="${id}">${label}</button>`).join('')}
      </div><div class="m-island">
        <label class="m-search">${ic('search')}<input type="search" data-search placeholder="Search titles…" aria-label="Search titles" value="${esc(state.search)}"><span class="m-key">Ctrl F</span></label>
        <span class="m-div"></span>${tool('keys', 'keys', 'Keyboard shortcuts')}${tool('downloads', 'dl', 'Downloads')}${tool('settings', 'tune', 'Settings')}
        <span class="m-div"></span>${winButtons()}</div></div>`;
    }

    const resume = [
      { title: SHOW, percent: 47, time: 'S01E03 · 19:10 / 41:00', action: 'data-open="pioneer"' },
      { title: byId.tears, percent: 42, time: '5:10 / 12:14', action: 'data-play="tears" data-at="310"' },
    ];
    const progressBar = (percent) => `<span class="m-prog"><i style="width:${percent}%"></i></span>`;
    function resumeCard({ title: t, percent, time, action }) {
      if (state.layout === 'phone')
        return `<button class="phone-resume" ${action}><span class="m-pimg"><img src="${t.poster}" alt="">${progressBar(percent)}</span>${t.title}${t.series ? ' · S01E03' : ''}</button>`;
      return `<div class="m-card m-cw" ${action}><img src="${IMG}${t.backdrop}.jpg" alt=""><div class="m-cap"><h4>${t.title}</h4><small>${time} · 1080p</small></div>${progressBar(percent)}</div>`;
    }
    function tvHero(t) {
      const item = resume.find((entry) => entry.title.id === t.id);
      return `<div class="m-eyebrow">${item ? 'Resume · ' + item.time : 'Spotlight'}</div><h3>${esc(t.title)}</h3>
        <span>${t.year}<i>·</i>${t.series ? '1 season' : t.genres}<i>·</i><b>★ ${t.rating}</b></span>${item ? '' : `<p>${esc(t.about)}</p>`}`;
    }
    function tvHome() {
      const focused = byId[state.tvFocus];
      const row = (title, list) =>
        `<div class="tv-group"><h4>${title}</h4><div class="m-row">${list
          .map(
            (t) =>
              `<button class="m-card" data-open="${t.id}"><img src="${IMG}${t.backdrop}.jpg" alt=""><b>${esc(t.title)}</b>${title === 'Continue watching' ? progressBar(resume.find((entry) => entry.title.id === t.id).percent) : ''}</button>`,
          )
          .join('')}</div></div>`;
      return `<div class="tv-art" style="background-image:url(${focused.backdrop ? IMG + focused.backdrop + '.jpg' : focused.poster})"></div>
      <div class="tv-hero">${tvHero(focused)}</div><div class="m-page tv-rows">
      ${row('Continue watching', [SHOW, byId.tears])}${row('Spotlight', TITLES.slice(0, 5))}
      <div class="tv-group"><h4>Top picks for you</h4><div class="m-posters">${rank(TITLES, votes)
        .filter((t) => !state.excluded.has(t.id))
        .slice(0, 8)
        .map((t) => poster(t))
        .join('')}</div></div></div>`;
    }

    const charts = (label, title) => `<div class="m-chart-head">${header(label, title)}
        <div><button data-scroll="-1" aria-label="Previous in ${title}">${ic('left')}</button>
        <button data-scroll="1" aria-label="Next in ${title}">${ic('right')}</button></div></div>`;
    function home() {
      const [hero, ...minis] = ['sintel', 'bunny', 'tears', 'elephants', 'nightdead'].map((id) => byId[id]);
      if (state.layout === 'tv') return tvHome();
      const picks = votes.size
        ? rank(TITLES, votes)
            .slice(0, 7)
            .map((t) => [t, t.reason])
        : [
            [byId.lastman, 'Like Night of the Living Dead'],
            [byId.caligari, 'Like Nosferatu'],
            [byId.littleshop, 'Horror · Comedy'],
            [byId.charade, 'Like His Girl Friday'],
            [byId.girlfriday, 'Comedy · Romance'],
          ];
      const top10 = [
        'sintel',
        'bunny',
        'tears',
        'nightdead',
        'nosferatu',
        'trip',
        'caligari',
        'charade',
        'girlfriday',
        'lastman',
      ].map((id) => byId[id]);
      return `<div class="m-page" data-wall="${IMG}${hero.backdrop}.jpg">
      ${
        state.layout === 'phone'
          ? `<div class="phone-banner"><img src="${hero.poster}" alt="">
        <div class="m-eyebrow">#1 trending · ★ 7.6</div><h3>Sintel</h3><span>2010 · Animation · Fantasy</span>
        <div><button data-play="sintel">${ic('play')}Watch now</button><button data-open="sintel">Details</button></div>
      </div>`
          : `<div class="spot-title">${header('Featured', 'Spotlight')}<span class="m-tag">5 trending</span></div>
      <div class="m-spot">
        <div class="m-card m-hero" data-open="${hero.id}">
          <img src="${IMG}${hero.backdrop}.jpg" alt="">
          <span class="m-chip tl">#1 trending</span>${rating(hero)}
          <div class="m-cap"><div class="m-meta">${hero.year} · ${hero.genres}</div><h4>${hero.title}</h4><p>${hero.about}</p></div>
        </div>
        ${minis.map((t) => `<div class="m-card m-mini" data-open="${t.id}"><img src="${IMG}${t.backdrop}.jpg" alt="">${rating(t)}<div class="m-cap"><h4>${esc(t.title)}</h4><small>${t.year}</small></div></div>`).join('')}
      </div>`
      }
      <div class="m-section">${header('Resume', 'Continue watching')}
        <div class="m-row">${resume.map(resumeCard).join('')}</div>
      </div>
      <div class="m-section">${charts('For you', 'Top picks for you')}
        <div class="m-posters">${picks
          .filter(([t]) => !state.excluded.has(t.id))
          .map(([t, why]) => poster(t, `<small class="why">${why}</small>`))
          .join('')}</div>
      </div>
      <div class="m-section">${charts('Charts', 'Top 10 right now')}
        <div class="m-top10">${top10.map((t, i) => `<div class="m-ranked"><span class="m-num">${i + 1}</span>${posterArt(t)}</div>`).join('')}</div>
      </div>
      <div class="m-section">${charts('All-time greats', 'Top rated on IMDb')}
        <div class="m-posters">${[...TITLES]
          .sort((a, b) => b.rating - a.rating)
          .map((t) => poster(t))
          .join('')}</div>
      </div>
    </div>`;
    }

    function browse(kind) {
      let list;
      let title;
      if (kind === 'movies') {
        list = popular.map((id) => byId[id]);
        title = 'Movies';
      }
      if (kind === 'series') {
        list = [SHOW];
        title = 'Series';
      }
      if (kind === 'favorites') {
        list = [...TITLES, SHOW].filter((t) => state.fav.has(t.id));
        title = 'Favorites';
      }
      if (kind === 'watched') {
        list = [...TITLES, SHOW].filter((t) => state.seen.has(t.id));
        title = 'Watched';
      }
      if (kind === 'search') {
        list = [...TITLES, SHOW];
        title = 'Search';
      }
      const filters = kind === 'movies' || kind === 'series';
      const newest = filters && state.order === 'Newest';
      const genres = ['All', ...new Set(list.flatMap((t) => t.genres.split(' · ')))];
      const years = [...new Set(list.map((t) => t.year))].sort((a, b) => b - a);
      const year = state.year || String(years[0]);
      if (newest) list = list.filter((t) => t.year === Number(year));
      else if (filters) {
        if (state.genre !== 'All') list = list.filter((t) => t.genres.split(' · ').includes(state.genre));
        if (state.order === 'Featured') list = list.filter((t) => t.series || t.backdrop);
      }
      if (state.search) list = list.filter((t) => t.title.toLowerCase().includes(state.search.toLowerCase()));
      const first = list[0];
      const wall = first?.backdrop ? IMG + first.backdrop + '.jpg' : first?.poster || '';
      const heading = newest
        ? 'Newest · ' + year
        : (state.genre === 'All' ? '' : state.genre + ' · ') + state.order;
      const options = (items, active) =>
        items.map((v) => `<option ${String(v) === active ? 'selected' : ''}>${v}</option>`).join('');
      const body = list.length
        ? `<div class="m-grid">${list.map((t) => poster(t, `<small>${t.series ? '1 season' : t.year}</small>`)).join('')}</div>`
        : `<div class="m-empty">${state.search ? 'No matching titles.' : kind === 'favorites' ? 'Press the heart on a title to keep it here.' : 'Titles you finish show up here.'}</div>`;
      const sort = `<select aria-label="Sort titles" data-order>${options(['Popular', 'Newest', 'Featured'], state.order)}</select>`;
      const yearControl = `<label>Year <select aria-label="Filter by year" data-year>${options(years, year)}</select></label>`;
      const genresRow = `<div class="m-filters m-genres">${genres.map((g) => `<button data-genre="${g}" aria-pressed="${state.genre === g}">${g}</button>`).join('')}</div>`;
      const search = `<label class="inline-search">${ic('search')}<input type="search" data-search placeholder="Search ${title.toLowerCase()}" aria-label="Search titles" value="${esc(state.search)}"></label>`;
      if (state.layout === 'phone') {
        const library = kind === 'favorites' || kind === 'watched';
        return `<div class="m-page phone-browse" data-wall="${wall}">
          <div class="phone-filters"><div class="phone-heading"><h3>${library ? 'Library' : title}</h3>
          ${filters ? `<label class="sort-pill">${ic('sort')}${sort}</label>` : ''}${tool('settings', 'gear', 'Settings')}</div>
          ${
            library
              ? `<div class="m-filters m-genres">${tabs
                  .slice(3)
                  .map(
                    ([key, name]) => `<button data-tab="${key}" aria-pressed="${key === kind}">${name}</button>`,
                  )
                  .join('')}</div>`
              : search
          }
          ${filters ? (newest ? `<div class="m-ghost">${yearControl}</div>` : genresRow) : ''}
          </div>${body}</div>`;
      }
      return `<div class="m-page" data-wall="${wall}">
      <div class="m-browse-head"><div>${filters ? `<div class="m-eyebrow">${title}</div>` : ''}<h3>${filters ? heading : title}</h3></div>
        ${filters ? `<div class="m-ghost"><label>Sort ${sort}</label>${newest ? yearControl : ''}</div>` : ''}</div>
        ${(kind === 'search' || filters) && state.layout === 'tv' ? search : ''}
        ${filters && !newest ? genresRow : ''}
        ${body}</div>`;
    }

    const durationLabel = (t) =>
      (t.mins >= 60 ? Math.floor(t.mins / 60) + ' h ' : '') + Math.round(t.mins % 60) + ' min';
    const sourceSize = (size) => (size < 1 ? Math.round((size * 1e9) / 1048576) + ' MB' : size.toFixed(1) + ' GB');
    const sourceFilters = (quality) =>
      `<div class="m-filters">${['All', '720p', '1080p', '2160p'].map((q) => `<button data-quality="${q}" aria-pressed="${quality === q}">${q}</button>`).join('')}</div>`;
    const episodeCode = (i) => 'S01E' + String(i + 1).padStart(2, '0');
    function deviceDetail(t, { img, rows, like, quality, resumeEp }) {
      const tv = state.layout === 'tv',
        id = t.id;
      const hidden = state.excluded.has(id),
        seen = state.seen.has(id),
        fav = state.fav.has(id);
      const meta = t.series ? '1 season' : durationLabel(t);
      const play = `data-play="${id}"${t.series ? ` data-ep="${resumeEp}"` : ''}`;
      const backBtn = `<button data-back title="Back">${ic('left')}</button>`;
      const mark = `<button data-seen="${id}" title="${seen ? 'Mark unwatched' : 'Mark watched'}" aria-pressed="${seen}">${ic(tv ? 'watched' : seen ? 'seen' : 'eye')}</button>`;
      const favorite = `<button data-fav="${id}" title="${fav ? 'Remove from Favorites' : 'Add to Favorites'}" aria-pressed="${fav}">${ic(fav ? 'liked' : 'heart')}</button>`;
      const related = like.length
        ? `<div class="related"><h4>More like this</h4><div class="m-posters">${like.map((o) => poster(o)).join('')}</div></div>`
        : '';
      const [q, size, seeds] = rows[0];
      const sources = `<div class="m-sources device-sources"><h4>Sources <small>3</small></h4>${sourceFilters(quality)}
      ${rows
        .map(
          (
            [q, size, peers],
            i,
          ) => `<button class="m-src${i === 0 ? ' selected' : ''}" ${play}><i class="m-dot"></i><span><strong>${q} · example addon</strong>
        <span>${peers} seeds · ${peers} peers · ${sourceSize(size)}</span><small>${esc(t.title)} · ${q}</small></span>${i === 0 ? ic('done') : ''}</button>`,
        )
        .join('')}</div>`;
      if (tv) {
        const episodes = t.series
          ? `<h4>Season 1 · Episodes</h4><div class="m-row tv-episodes">
          ${t.eps
            .map(
              (
                [name, date],
                i,
              ) => `<div class="tv-episode"><button data-play="pioneer" data-ep="${i}"><span><img src="${img}" alt="">${i === 2 && !state.seenEp.has(i) ? progressBar(47) : ''}</span>${i + 1} · ${name}<small>${date}</small></button>
            <button data-watch="${i}" title="Toggle watched" aria-pressed="${state.seenEp.has(i)}">${state.seenEp.has(i) ? 'Watched' : ic('watched')}</button></div>`,
            )
            .join('')}</div>`
          : '';
        return `<div class="m-page m-detail tv-detail${t.series ? ' show' : ''}">
          <div class="tv-back">${backBtn}</div><div class="device-art"><img src="${img}" alt=""></div>
          <div class="m-eyebrow">${t.genres}</div><h3>${esc(t.title)}</h3>
          <div class="device-facts">${t.year} · ${meta} · <b>★ ${t.rating.toFixed(1)}</b>${t.series ? ' · <span class="m-tag">Ended</span>' : ''}</div>
          <p>${esc(t.about)}</p><div class="tv-actions">
            <button ${play}>${ic('play')}Play${t.series ? ' ' + episodeCode(resumeEp) : ''}</button>
            <button data-sources>${ic('list')}Sources · 3</button>${favorite}${mark}</div>
          ${t.series ? episodes : `<div class="tv-choice"><i class="m-dot"></i>Plays: ${q} · ${sourceSize(size)} · ${seeds} seeds</div>${related}`}
          ${sources}</div>`;
      }
      const episodes = t.series
        ? `<div class="phone-episodes"><h4>Episodes</h4><div class="m-filters"><button aria-pressed="true" data-season>Season 1</button></div>
        ${t.eps
          .map(([name, date], i) => {
            const watched = state.seenEp.has(i);
            return `<div class="phone-ep${resumeEp === i ? ' selected' : ''}">
            <button data-play="${id}" data-ep="${i}" title="Play ${name}">${ic('play')}</button>
            <button data-episode="${i}" aria-pressed="${resumeEp === i}"><strong>${episodeCode(i)} · ${name}</strong><small>${i === 2 ? 'Under quarantine at the Calgary base, the team has two weeks to get answers from the mysterious visitor.' : date}</small></button>
            <button data-watch="${i}" aria-pressed="${watched}" title="Mark episode ${i + 1} ${watched ? 'unwatched' : 'watched'}">${watched ? ic('done') : ''}</button>
            ${i === 2 && !watched ? progressBar(47) : ''}</div>`;
          })
          .join('')}</div>`
        : '';
      const label = t.series
        ? (resumeEp === 2 && !state.seenEp.has(2) ? 'Resume ' : 'Play ') + episodeCode(resumeEp)
        : 'Watch now · ' + q;
      return `<div class="m-page m-detail phone-detail${t.series ? ' show' : ''}" data-wall="${img}">
        <div class="phone-actions">${backBtn}<button data-exclude="${id}" aria-pressed="${hidden}" title="${hidden ? 'Show in recommendations' : 'Not interested'}">${ic(hidden ? 'undo' : 'hide')}</button>${mark}${favorite}</div>
        <div class="device-art"><img src="${img}" alt=""></div>
        <div class="m-eyebrow">${t.genres}</div><h3>${esc(t.title)}</h3>
        <div class="device-facts">${t.year} · ${meta}${t.series ? ' · Ended' : ''} · ★ ${t.rating.toFixed(1)}</div>
        <div class="m-split"><button ${play}>${ic('play')}${label}</button></div>
        <p>${esc(t.about)}</p>${episodes}${sources}${t.series ? '' : related}</div>`;
    }

    function detail(id) {
      const t = byId[id];
      const fav = state.fav.has(id);
      const seen = state.seen.has(id);
      const img = t.backdrop ? `${IMG}${t.backdrop}.jpg` : t.poster;
      const facts = t.series
        ? `<span>${t.year}</span><span>·</span><span>1 season</span><span>·</span><span class="m-tag">Ended</span>`
        : `<span>${t.year}</span><span>·</span><span>${durationLabel(t)}</span>`;
      const resumeEp = state.view.episode ?? SHOW.eps.map((_, i) => i).find((i) => !state.seenEp.has(i)) ?? 0;
      const playLabel = t.series ? `Play S01E${String(resumeEp + 1).padStart(2, '0')}` : 'Watch now';
      let lower = '';
      if (t.series && state.layout === 'desktop') {
        const ep = t.eps[resumeEp];
        const progress = state.seenEp.size / t.eps.length;
        const mark = (i) => {
          const done = state.seenEp.has(i);
          return `<button class="m-pill-s ${done ? 'ok' : ''}" data-watch="${i}" aria-label="Mark episode ${i + 1} ${done ? 'unwatched' : 'watched'}">${ic(done ? 'check' : 'eye')}${done ? 'Watched' : 'Mark watched'}</button>`;
        };
        lower = `<div class="m-section">${header(`Episodes · ${t.eps.length} · ${state.seenEp.size} watched`, `Season 1 <button data-seen="pioneer" class="m-season">${ic('watched')}Mark season ${seen ? 'unwatched' : 'watched'}</button>`)}
        <div class="m-eps">
          <div class="m-panel"><div class="m-season-progress" style="width:${progress * 100}%"></div>
          ${t.eps
            .map(
              (
                [name, date],
                i,
              ) => `<div class="m-ep${state.seenEp.has(i) ? ' seen' : ''}${i === resumeEp ? ' cur' : ''}">
            <button data-episode="${i}" aria-pressed="${i === resumeEp}"><span class="n">${String(i + 1).padStart(2, '0')}</span><span class="t">${name}</span>
              ${i === 2 && !state.seenEp.has(i) ? '<span class="m-pill-s res">19:10</span>' : ''}<span class="d">${date}</span></button>
            ${mark(i)}</div>`,
            )
            .join('')}</div>
          <div class="m-panel m-epcard">
            <button class="thumb" data-play="pioneer" data-ep="${resumeEp}" aria-label="Play ${ep[0]}"><img src="${IMG}bd-pioneer.jpg" alt="">${ic('play')}</button>
            <div>${mark(resumeEp)}<div class="m-eyebrow">S01E${String(resumeEp + 1).padStart(2, '0')} · Aired ${ep[1]}</div><h4>${ep[0]}</h4>
            <p>${resumeEp === 2 ? 'Under quarantine at the Calgary base, the team has two weeks to get answers from the mysterious visitor.' : 'Choose a source below to preview the episode. Your subtitle choice carries over to the next episode.'}</p></div>
          </div>
        </div></div>`;
      }
      const gb = Math.max(0.4, ((t.series ? 41 : t.mins) / 60) * 1.6);
      const quality = state.view.quality || '1080p';
      const rows = [
        ['1080p', gb, 54],
        ['2160p', gb * 2.6, 31],
        ['720p', gb * 0.55, 12],
      ].filter(([q]) => quality === 'All' || quality === q);
      const similar =
        id === 'sintel'
          ? [byId.bunny, byId.tears, byId.elephants, byId.nightdead, byId.lastman]
          : TITLES.filter((o) => o.id !== id && o.genres.split(' · ').some((g) => t.genres.includes(g)));
      const like = similar.filter((o) => !state.excluded.has(o.id)).slice(0, 6);
      if (state.layout !== 'desktop') return deviceDetail(t, { img, rows, like, quality, resumeEp });
      lower += `<div class="m-section m-sources">
        <div class="m-source-head">
          ${header('Streams · resumable first, then by peers', `Available sources (${rows.length})`)}
          ${sourceFilters(quality)}
        </div>
        <div class="m-panel">${rows
          .map(
            ([q, size, peers], index) => `<div class="m-source-row${index === 0 ? ' selected' : ''}">
          <button class="m-src" data-play="${id}"${t.series ? ` data-ep="${resumeEp}"` : ''}>
            <span class="m-dot"></span><span class="name">${esc(t.title)} · ${t.series ? t.eps[resumeEp][0] + ' · ' : ''}${q}</span>
            ${index === 0 ? `<span class="m-pill-s res">${ic('check')}Selected</span>` : ''}
            <span class="m-tag">example addon</span><span class="lang">EN</span>
            <span class="num">${peers} / ${peers}</span><strong>${q}</strong>
            <span class="size">${sourceSize(size)}</span>
          </button>
          ${tool('downloads', 'download', 'Download')}${tool('links', 'link', 'Copy link')}
        </div>`,
          )
          .join('')}</div>
      </div>
      ${like.length ? `<div class="m-section">${charts('Similar titles', 'More like this')}<div class="m-posters">${like.map((o) => poster(o)).join('')}</div></div>` : ''}`;
      return `<div class="m-page m-detail" data-wall="${img}">
      <div class="m-backdrop ${id}"><img src="${img}" alt=""></div>
      <div class="m-bar-top"><button class="m-back" data-back>${ic('left')}Back</button><span class="m-winbar">${winButtons()}</span></div>
      <div class="m-hero-row">
        <div class="m-pimg"><img src="${t.poster}" alt=""></div>
        <div class="m-info">
          <div class="m-eyebrow">${t.genres}</div>
          <h3>${esc(t.title)}</h3>
          <div class="m-facts">${facts}<span>·</span><span class="star">${ic('star')}${t.rating.toFixed(1)}</span><span>·</span><span class="m-tag imdb">IMDb ${ic('external')}</span></div>
          <p>${t.about}</p>
          <div class="m-actions">
            <span class="m-split"><button data-play="${id}"${t.series ? ` data-ep="${resumeEp}"` : ''}>${ic('play')}${playLabel}</button><button data-sources class="more" title="More ways to watch">${ic('down')}</button></span>
            ${t.series ? '' : `<button class="m-btn" data-tool="downloads">${ic('download')}Download</button>`}
            <button class="m-btn${fav ? ' on-fav' : ''}" data-fav="${id}">${ic(fav ? 'liked' : 'heart')}${fav ? 'In Favorites' : 'Add to Favorites'}</button>
            <button class="m-btn${seen ? ' on-seen' : ''}" data-seen="${id}">${ic(seen ? 'check' : 'eye')}${seen ? 'Watched' : 'Mark watched'}</button>
            <button class="m-btn" data-exclude="${id}" aria-pressed="${state.excluded.has(id)}">${state.excluded.has(id) ? ic('undo') + 'Show in recommendations' : ic('hide') + 'Not interested'}</button>
          </div>
        </div>
      </div>
      ${lower}
    </div>`;
    }

    // ---- Player ---------------------------------------------------------------------------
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
    const SUBS = [
      ['off', 'Off', ''],
      ['en', 'English', 'Scene captions'],
      ['de', 'Deutsch', 'Scene captions'],
      ['local', 'Yellow captions', 'Style preview'],
    ];
    const sizes = { S: 0.75, M: 1, L: 1.25, XL: 1.5 };
    const player = {
      id: null,
      ep: null,
      t: 0,
      dur: 0,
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
      mini: false,
      idle: null,
      osd: null,
    };

    function playerTitle() {
      const t = byId[player.id];
      if (t.id === 'sintel') return 'Sintel · Trailer';
      return t.series
        ? `${t.title} · S01E${String(player.ep + 1).padStart(2, '0')} · ${t.eps[player.ep][0]}`
        : t.title;
    }
    function video() {
      const t = byId[player.id];
      const art = t.frame || t.backdrop;
      return art
        ? `<div class="m-video" style="background-image:url(${IMG}${art}.jpg)"></div>`
        : `<div class="m-video poster" style="background-image:url(${t.poster})"></div>`;
    }

    const delayValue = () => (player.adelay > 0 ? '+' : '') + Math.round(player.adelay * 1000) + ' ms';
    function panelHtml() {
      if (!player.panel) return '';
      const tab = player.panel;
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
        body = `${opt('sub', 'off', 'Off', '', player.sub === 'off')}
          <div class="m-group">Embedded in file</div>${SUBS.slice(1, 3)
            .map(([id, l, r]) => opt('sub', id, l, r, player.sub === id))
            .join('')}
        <div class="m-group">Appearance</div>${opt('sub', 'local', SUBS[3][1], SUBS[3][2], player.sub === 'local')}`;
      } else if (tab === 'audio') {
        const volume =
          state.layout !== 'desktop'
            ? `<div class="m-field"><div class="m-field-h"><button class="m-cb" data-mute title="Mute"></button><span>Volume</span><output data-volpanel>${player.vol}%</output></div>
          <input class="m-range" type="range" min="0" max="200" value="${player.vol}" aria-label="Volume" data-range="vol" style="--v:${player.vol / 2}%"></div>`
            : '';
        body = `${volume}
        <div class="m-field boost"><div class="m-group">Dialogue boost</div>
          <div class="m-seg">${['Off', 'Low', 'Medium', 'High'].map((b) => `<button data-boost="${b}" class="${player.boost === b ? 'on' : ''}">${b}</button>`).join('')}</div></div>
        <div class="m-field audio-delay"><div class="m-field-h"><span class="m-group">Audio delay</span><output>${delayValue()}</output>
          <button data-reset-delay aria-label="Reset audio delay" ${player.adelay === 0 ? 'disabled' : ''}>${ic('refresh')}</button></div>
          <input class="m-range" type="range" min="-2" max="2" step="0.05" value="${player.adelay}" aria-label="Audio delay" data-range="adelay" style="--v:${(player.adelay + 2) * 25}%"></div>
        <div class="m-audio-info">Default audio track only</div>`;
      } else {
        body = `<div class="m-field timing"><div class="m-group">Subtitle timing offset</div>
          <div class="m-step"><button data-sdelay="-0.5" aria-label="Earlier">-0.5s</button><output>${player.sdelay > 0 ? '+' : ''}${player.sdelay.toFixed(1)}s</output><button data-sdelay="0.5" aria-label="Later">+0.5s</button></div>
          <button class="m-reset-timing" data-reset-timing ${player.sdelay === 0 ? 'disabled' : ''}>Reset timing${state.layout === 'desktop' ? ' (G / H keys)' : ''}</button></div>
        <div class="m-field sub-size"><div class="m-group">Subtitle size</div>
          <div class="m-seg">${Object.keys(sizes)
            .map(
              (size) =>
                `<button data-size="${size}" class="${player.size === size ? 'on' : ''}" aria-pressed="${player.size === size}">${size}</button>`,
            )
            .join('')}</div></div>`;
      }
      return `<div class="m-pop tracks${player.panelFresh ? ' fresh' : ''}" data-stop>
      <div class="m-tabs">${tabs.map(([id, l]) => `<button class="m-tab${tab === id ? ' on' : ''}" data-ptab="${id}">${l}</button>`).join('')}<button class="x" data-panel="close" title="Close">${ic('close')}</button></div>
      ${body}
    </div>`;
    }
    function opt(kind, id, label, right, on) {
      return `<button class="m-opt${on ? ' on' : ''}" data-${kind}="${id}"><span class="ck">${on ? ic('check') : ''}</span><span class="l">${label}</span><span class="r">${right}</span></button>`;
    }

    function playerHtml() {
      const tv = state.layout === 'tv';
      const phone = state.layout === 'phone';
      const title = esc(playerTitle());
      const stats = '<span class="m-stats" data-stats></span>';
      const backButton = `<button class="m-back" data-back title="Back">${ic(phone ? 'backArrow' : 'left')}${phone ? `<span>${title}</span>` : 'Back'}</button>`;
      const titleBar = phone
        ? backButton + stats
        : tv
          ? `<div class="tv-now"><span class="m-ptitle">${title}</span>${stats}</div>
        <div class="tv-clock"><time></time><div><b>← →</b> Seek <button data-hide-controls>Back</button> Hide</div></div>
        <div class="tv-back">${backButton}</div>`
          : `${backButton}<span class="m-ptitle">${title}</span>${stats}<span class="m-winbar">${winButtons()}</span>`;
      return `<div class="m-player" data-player>
      ${video()}<div class="m-spin" aria-hidden="true"></div>
      <div class="m-shade"></div>
      <div class="m-sub" data-subline></div>
      <div class="m-osd" data-osd></div>
      <div class="m-chrome">
        <div class="m-ptop">${titleBar}</div>
        <div class="m-pbottom">
          <div class="m-scrub"><span data-cur>0:00</span>
            <div class="m-track" data-track role="slider" aria-label="Seek" tabindex="0" aria-valuemin="0" aria-valuemax="100" aria-valuenow="0"><div class="m-downloaded"></div><div class="buf" data-buf></div><div class="played" data-played></div><div class="knob" data-knob></div></div>
            <span class="m-total"><span data-dur></span><span data-ends class="m-ends"></span></span></div>
          <div class="m-ctrl">
            <div class="m-island">
              <button class="m-cb" data-pp title="Play / pause (Space)"></button>
              <button class="m-cb" data-skip="-10" title="Back 10 s (←)">${ic('back10')}</button>
              <button class="m-cb" data-skip="10" title="Forward 10 s (→)">${ic('fwd10')}</button>
              ${tv || phone ? '' : `<div class="m-vol"><button class="m-cb" data-mute title="Mute (M)"></button><input type="range" min="0" max="200" value="${player.vol}" aria-label="Volume" data-range="vol"><output data-volout></output></div>`}
            </div>
            <div class="m-island">
              <button class="m-cb" data-speed title="Speed (J / K / L)"></button>
              <button class="m-cb" data-crop title="Crop to fill (C)">${ic('crop')}</button>
              <button class="m-cb${player.panel ? ' on' : ''}" data-panel="subs" aria-label="Audio and subtitles">${ic(tv ? 'tvSubs' : 'subs')}<span>Audio &amp; subtitles</span></button>
              <button class="m-cb" data-panel="cast" title="Cast">${ic('cast')}</button>
              <button class="m-cb" data-mini title="Mini player">${ic('pip')}</button>
              <button class="m-cb" data-full title="Full screen (F)">${ic('full')}</button>
            </div>
          </div>
        </div>
      </div>
      <div data-panelhost>${panelHtml()}</div>
    </div>`;
    }

    function miniHtml() {
      if (!player.mini) return '';
      const t = byId[player.id];
      const img = t.frame || t.backdrop ? `${IMG}${t.frame || t.backdrop}.jpg` : t.poster;
      return `<div class="m-minip" data-minip style="background-image:url(${img})" title="Back to the full window">
      <div class="m-shade"></div><span class="t">${esc(t.title)}</span>
      <div class="bar"><button class="m-cb" data-pp aria-label="Play or pause"></button><div class="m-track" data-track role="slider" aria-label="Seek" tabindex="0" aria-valuemin="0" aria-valuemax="100" aria-valuenow="0"><div class="m-downloaded"></div><div class="buf" data-buf></div><div class="played" data-played></div></div><button class="m-cb" data-unmini title="Back to the full window">${ic('expand')}</button></div>
    </div>`;
    }

    let visible = false;
    let lastFrame = 0;
    let lastPaint = 0;
    let raf = 0;
    let waiting = false;
    let started = false;
    let failed = false;
    let loading = false;
    let mbps = 8;
    const percent = (f) => Math.round(f * 100);
    const isClip = () => player.id === 'sintel';
    const live = () => visible && !document.hidden && (!expanded || expanded === box);

    function drawPieces(frac, range) {
      const { first, limit } = range;
      const pct = percent(engine.total / engine.count);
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
      query('[data-status]').textContent = `${label} · ${pct}% downloaded`;
    }

    function tickUi() {
      if (!player.id) return;
      const host = root.querySelector('[data-player], [data-minip]');
      if (!host) return;
      const q = (s) => host.querySelector(s);
      const frac = player.t / player.dur;
      const range = engine.at(frac);
      const buf = Math.max(frac, range.end / engine.count);
      waiting = engine.buffering(frac, waiting);
      if (map) drawPieces(frac, range);
      host.classList.toggle('buffering', (waiting || loading) && player.playing);
      host.classList.toggle('cropped', !!player.crop);
      q('[data-track]').setAttribute('aria-valuenow', percent(frac));
      q('[data-track]').setAttribute('aria-valuetext', fmt(player.t) + ' of ' + fmt(player.dur));
      q('[data-played]') && (q('[data-played]').style.width = `${frac * 100}%`);
      q('[data-buf]').style.width = `${buf * 100}%`;
      const parts = q('.m-downloaded');
      if (parts.dataset.total !== String(engine.total)) {
        parts.dataset.total = engine.total;
        parts.style.background = engine.downloadedRail();
      }
      q('[data-knob]') && (q('[data-knob]').style.left = `${frac * 100}%`);
      const setIcon = (button, name, label) => {
        if (!button || button.dataset.icon === name) return;
        button.dataset.icon = name;
        button.innerHTML = ic(name) + (state.layout === 'tv' && button.hasAttribute('data-pp') ? label : '');
        button.setAttribute('aria-label', label);
        button.title = label + (button.hasAttribute('data-mute') ? ' (M)' : ' (Space)');
      };
      setIcon(q('[data-pp]'), player.playing ? 'pause' : 'play', player.playing ? 'Pause' : 'Play');
      if (!player.playing && !player.hideControls) host.classList.remove('idle');
      if (q('[data-cur]')) q('[data-cur]').textContent = fmt(player.t);
      const tv = state.layout === 'tv';
      if (q('[data-dur]'))
        q('[data-dur]').textContent = tv ? '−' + fmt(Math.max(0, player.dur - player.t)) : fmt(player.dur);
      if (q('[data-speed]')) q('[data-speed]').textContent = `${player.speed}×`;
      const silent = player.muted || player.vol === 0;
      setIcon(q('[data-mute]'), silent ? 'mute' : player.vol < 50 ? 'volLow' : 'vol', silent ? 'Unmute' : 'Mute');
      const vo = q('[data-volout]');
      if (vo) {
        vo.textContent = `${player.vol}%`;
        vo.classList.toggle('boost', player.vol > 100);
      }
      const vp = root.querySelector('[data-volpanel]');
      if (vp) vp.textContent = `${player.vol}%`;
      host.querySelectorAll('input[data-range="vol"]').forEach((r) => {
        r.value = player.vol;
        r.classList.toggle('boost', player.vol > 100);
        r.style.setProperty('--v', `${player.vol / 2}%`);
      });
      if (q('[data-ends]')) {
        const end = new Date(Date.now() + ((player.dur - player.t) / player.speed) * 1000);
        const clock = (time) => time.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
        q('[data-ends]').textContent = (tv ? '' : ' · ') + 'Ends at ' + clock(end);
        if (tv) q('.tv-clock time').textContent = clock(new Date());
      }
      if (q('[data-stats]')) {
        const pct = percent(engine.total / engine.count);
        const stats =
          pct === 100
            ? '100%<i></i>↓ 0 B/s<i></i>0 peers'
            : `${pct}%<i></i>↓ ${mbps * 125000 < 1048576 ? Math.round((mbps * 125000) / 1024) + ' KB/s' : ((mbps * 125000) / 1048576).toFixed(1) + ' MB/s'}<i></i>24 peers`;
        if (q('[data-stats]').innerHTML !== stats) q('[data-stats]').innerHTML = stats;
      }
      const sl = q('[data-subline]');
      if (sl) {
        const lines = LINES[player.sub === 'de' ? 'de' : 'en'];
        const at = player.t - player.sdelay;
        const line = isClip() ? lines[Math.floor(at / 4)] : playerTitle();
        const text = player.sub !== 'off' && at >= 0 && at % 4 < 3.7 ? line : '';
        sl.className = `m-sub${player.sub === 'local' ? ' yellow' : ''}${player.sub === 'de' ? ' boxed' : ''}`;
        sl.style.setProperty('--sub-size', sizes[player.size]);
        if (sl.textContent !== (text || '')) sl.innerHTML = text ? `<span>${esc(text)}</span>` : '';
      }
    }

    function osd(text) {
      const el = root.querySelector('[data-osd]');
      if (!el) return;
      el.textContent = text;
      el.classList.add('show');
      clearTimeout(player.osd);
      player.osd = setTimeout(() => el.classList.remove('show'), 900);
    }

    function frame(now) {
      raf = 0;
      if (!live() || !player.id) return;
      const delta = lastFrame ? Math.min(0.15, (now - lastFrame) / 1000) : 0;
      lastFrame = now;
      const range = engine.advance(player.t / player.dur, started ? delta : 0, mbps);
      waiting = engine.buffering(player.t / player.dur, waiting);
      const target = root.querySelector('.m-video, .m-minip');
      const result = isClip() && target ? clip.draw(target, player.t) : 'ready';
      loading = result === 'loading';
      if (result === 'error' && !failed) {
        failed = true;
        player.playing = false;
        osd('Could not load the preview clip');
      }
      const running = player.playing && !waiting && !loading && !failed;
      clip.sound(player, isClip() && running);
      if (running) {
        player.t = Math.min((range.end / engine.count) * player.dur, player.t + delta * player.speed);
        if (player.t >= player.dur) {
          player.playing = false;
          if (player.ep != null) {
            state.seenEp.add(player.ep);
            if (state.seenEp.size === SHOW.eps.length) state.seen.add(SHOW.id);
          } else state.seen.add(player.id);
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
      if (!live() || !player.id) {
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
    new IntersectionObserver(
      ([entry]) => {
        visible = entry.isIntersecting && (!guided || entry.intersectionRatio >= 0.25);
        schedule();
      },
      { threshold: [0, 0.25] },
    ).observe(scaler);
    document.addEventListener('visibilitychange', schedule);
    document.addEventListener('previewchange', schedule);

    function renderPanel(fresh = false) {
      const host = root.querySelector('[data-panelhost]');
      if (!host) return;
      player.panelFresh = fresh;
      host.innerHTML = panelHtml();
      root
        .querySelector('[data-panel="subs"]')
        .classList.toggle('on', ['audio', 'sync', 'subs'].includes(player.panel));
      tickUi();
      wakeChrome();
    }

    function openPlayer(id, at = 0, ep = null, autoplay = true) {
      const t = byId[id];
      player.id = id;
      player.ep = ep;
      player.dur = isClip() ? 24 : t.series ? 41 * 60 : Math.round(t.mins * 60);
      player.t = t.series && ep === 2 ? 1150 : at;
      started = autoplay;
      failed = false;
      player.playing = autoplay;
      player.speed = 1;
      player.panel = null;
      player.mini = false;
      player.crop = false;
      player.hideControls = false;
      player.muted = true;
      engine.reset();
      waiting = true;
      loading = false;
      go({ name: 'player' });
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

    function wakeChrome() {
      const p = root.querySelector('[data-player]');
      if (!p) return;
      player.hideControls = false;
      p.classList.remove('idle');
      clearTimeout(player.idle);
      if (!still && !guided && !touch)
        player.idle = setTimeout(() => {
          if (!player.panel && player.playing && !p.matches(':focus-within')) p.classList.add('idle');
        }, 3000);
    }

    const tips = {
      boost: 'Choose a boost level to lift speech. The preview uses a speech-frequency filter. Unmute to hear it.',
      subs: 'Switch between English and German scene captions, or try a different subtitle style.',
      sync: 'Adjust the audio delay by up to two seconds, or shift the captions in half-second steps.',
      speed: 'Change speed to see how quickly the playhead catches up with the available pieces.',
      mini: 'Browse the library while the clip continues. Select the small player to bring it back.',
      keys: 'Close the shortcuts list, then try Space to pause, arrows to seek or change volume, J / K / L for speed and V for captions.',
    };
    const keys = `<dl class="key-list">${[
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
    ]
      .map(([k, l]) => `<dt><kbd>${k}</kbd></dt><dd>${l}</dd>`)
      .join('')}</dl>`;
    function utilities() {
      const pages = {
        keys: ['Keyboard shortcuts', keys],
        links: [
          'Copy link',
          '<p>The preview uses sample sources. In Phoenix, you can copy a link to the selected source.</p>',
        ],
        downloads: [
          'Downloads',
          '<p>No downloads in this preview. In Phoenix, open a magnet link or a .torrent file to download in the background.</p>',
        ],
        settings: [
          'Settings',
          `<div class="m-group">Playback</div>
        <label class="m-field-h">Dialogue boost <select data-pref="boost">${['Off', 'Low', 'Medium', 'High'].map((b) => `<option ${player.boost === b ? 'selected' : ''}>${b}</option>`).join('')}</select></label>
        <label class="m-field-h">Subtitles <select data-pref="sub">${SUBS.map(([v, l]) => `<option value="${v}" ${player.sub === v ? 'selected' : ''}>${l}</option>`).join('')}</select></label>
        <p>These settings apply to this preview only.</p>`,
        ],
      };
      const [title, content] = pages[state.panel];
      return `<div class="modal-bg"><section class="utility" role="dialog" aria-label="${title}"><div class="m-tabs"><h3>${title}</h3><button class="x" aria-label="Close" data-dismiss>${ic('close')}</button></div>${content}</section></div>`;
    }

    function rememberPosition() {
      state.view.scroll = root.querySelector('.m-page')?.scrollTop;
      state.view.rows = Array.from(root.querySelectorAll('.m-row,.m-posters,.m-top10'), (row) => row.scrollLeft);
    }
    function go(view) {
      rememberPosition();
      state.stack.push(state.view);
      state.view = view;
      render();
    }
    function back() {
      if (state.panel) state.panel = null;
      else {
        if (state.view.name === 'player') {
          if (document.fullscreenElement === scaler) fullscreen();
          if (guided) {
            mini();
            return;
          }
          player.id = null;
        }
        state.view = state.stack.pop() || { name: 'home' };
      }
      render();
    }

    function render() {
      const v = state.view;
      let html;
      if (v.name === 'player') html = playerHtml();
      else if (v.name === 'detail') html = detail(v.id);
      else html = topBar() + (state.tab === 'home' ? home() : browse(state.tab));
      root.innerHTML = `<div class="m-wall"></div><div class="m-wall-overlay"></div>${html}${v.name !== 'player' ? miniHtml() : ''}${state.panel ? utilities() : ''}`;
      const wall = root.querySelector('[data-wall]')?.dataset.wall;
      if (wall) root.querySelector('.m-wall').style.backgroundImage = `url(${wall})`;
      root.querySelectorAll('[data-open]:not(button),[data-play]:not(button),[data-minip]').forEach((el) => {
        el.tabIndex = 0;
        el.setAttribute('role', 'button');
      });
      root.querySelectorAll('button[title]').forEach((el) => el.setAttribute('aria-label', el.title));
      if (state.panel) root.querySelector('[data-dismiss]').focus({ preventScroll: true });
      if (replay) replay.hidden = v.name !== 'player' || !isClip();
      if (cue)
        cue.textContent =
          v.name === 'player'
            ? isClip()
              ? 'Try Audio & subtitles'
              : 'Still image · Try Sintel for footage'
            : player.mini
              ? 'Select the mini player to return'
              : v.name === 'detail'
                ? 'Choose a source or press Play'
                : state.layout === 'tv'
                  ? 'Use the arrow keys and Enter'
                  : touch
                    ? 'Tap a title'
                    : 'Click a title to explore';
      fit();
      const page = root.querySelector('.m-page');
      if (page && v.scroll) page.scrollTop = v.scroll;
      const episodes = root.querySelector('.tv-episodes');
      if (episodes && !v.rows) episodes.scrollLeft = (v.episode ?? 2) * 218;
      const genres = root.querySelector('.m-genres');
      const active = genres?.querySelector('[aria-pressed=true]');
      if (active)
        genres.scrollLeft = Math.max(
          0,
          active.offsetLeft - genres.offsetLeft - genres.clientWidth + active.clientWidth + 24,
        );
      if (v.rows)
        root.querySelectorAll('.m-row,.m-posters,.m-top10').forEach((row, i) => {
          row.scrollLeft = v.rows[i] || 0;
        });
      tickUi();
      wakeChrome();
      schedule();
    }

    function mini() {
      if (document.fullscreenElement === scaler) fullscreen();
      player.mini = !player.mini;
      player.panel = null;
      if (player.mini) {
        state.view = state.stack.pop() || { name: 'home' };
      } else {
        state.stack.push(state.view);
        state.view = { name: 'player' };
      }
      render();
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
      if (on && isClip()) {
        if (!player.vol) player.vol = 100;
        clip.enableAudio()?.catch(() => {
          player.muted = true;
          osd('Could not load the preview audio');
          tickUi();
        });
        document.dispatchEvent(new CustomEvent('soundowner', { detail: root }));
        player.muted = false;
      } else {
        player.muted = true;
        if (!isClip()) osd('Sound is available on the Sintel clip');
      }
    }
    document.addEventListener('soundowner', (e) => {
      if (e.detail !== root) {
        player.muted = true;
        clip.sound(player, false);
        tickUi();
      }
    });

    function action(d) {
      if ('dismiss' in d) {
        back();
        return;
      }
      if (d.tool && d.tool !== 'search') {
        rememberPosition();
        state.panel = d.tool;
        render();
        return;
      }
      if (d.tab || d.tool === 'search') {
        state.tab = d.tab === 'library' ? 'favorites' : d.tab || 'search';
        state.year = state.search = '';
        state.genre = 'All';
        state.order = 'Popular';
        state.stack = [];
        state.view = { name: 'home' };
        render();
        if (state.tab === 'search') root.querySelector('[data-search]').focus({ preventScroll: true });
        return;
      }
      if ('season' in d) {
        const episode = root.querySelector('.phone-ep.selected [data-episode]');
        if (episode) {
          root.querySelector('.m-page').scrollTop = episode.closest('.phone-ep').offsetTop - 70;
          episode.focus({ preventScroll: true });
        }
        return;
      }
      if (d.genre || d.quality || d.exclude) {
        rememberPosition();
        if (d.genre) state.genre = d.genre;
        if (d.quality) state.view.quality = d.quality;
        if (d.exclude) {
          if (state.excluded.has(d.exclude)) state.excluded.delete(d.exclude);
          else state.excluded.add(d.exclude);
        }
        render();
        const key = d.genre ? 'genre' : d.quality ? 'quality' : 'exclude';
        root.querySelector(`[data-${key}="${d[key]}"]`)?.focus({ preventScroll: true });
        return;
      }
      if (d.open) {
        go({ name: 'detail', id: d.open });
        return;
      }
      if ('back' in d) {
        back();
        return;
      }
      if ('sources' in d) {
        const page = root.querySelector('.m-page');
        page.scrollTo({
          top: page.querySelector('.m-sources').offsetTop - 64,
          behavior: still ? 'instant' : 'smooth',
        });
        page.querySelector('.m-sources [data-play]')?.focus({ preventScroll: true });
        return;
      }
      if (d.play) {
        if (guided && player.mini) {
          if (d.play === 'sintel') mini();
          else
            query('.explain').textContent =
              'The streaming example uses Sintel. Open other titles in the main preview.';
        } else openPlayer(d.play, Number(d.at || 0), d.ep == null ? null : Number(d.ep));
        return;
      }
      if (d.episode != null || d.watch != null) {
        rememberPosition();
        const page = root.querySelector('.m-page');
        const scroll = page.scrollTop;
        const i = Number(d.episode ?? d.watch);
        if (d.watch != null) {
          if (state.seenEp.has(i)) state.seenEp.delete(i);
          else state.seenEp.add(i);
          if (state.seenEp.size === SHOW.eps.length) state.seen.add(SHOW.id);
          else state.seen.delete(SHOW.id);
        } else state.view.episode = i;
        render();
        root.querySelector('.m-page').scrollTop = scroll;
        root
          .querySelector(`[data-${d.watch != null ? 'watch' : 'episode'}="${i}"]`)
          .focus({ preventScroll: true });
        return;
      }
      if (d.fav || d.seen) {
        rememberPosition();
        const quick = document.activeElement.closest('.m-quick')?.closest('.m-posters,.m-top10,.m-grid');
        const rows = '.m-posters,.m-top10,.m-grid';
        const rowIndex = Array.from(root.querySelectorAll(rows)).indexOf(quick);
        const set = d.fav ? state.fav : state.seen;
        const id = d.fav || d.seen;
        if (set.has(id)) set.delete(id);
        else set.add(id);
        if (d.seen === SHOW.id) state.seenEp = new Set(set.has(id) ? SHOW.eps.keys() : []);
        render();
        root
          .querySelectorAll(rows)
          [rowIndex]?.querySelector(`[data-${d.fav ? 'fav' : 'seen'}="${id}"]`)
          ?.focus({ preventScroll: true });
        return;
      }
      if ('hideControls' in d) {
        player.hideControls = true;
        root.querySelector('[data-player]').classList.add('idle');
        root.focus({ preventScroll: true });
        return;
      }
      if ('pp' in d) togglePlayback();
      else if (d.skip) seek(player.t + Number(d.skip));
      else if ('mute' in d) unmute(player.muted);
      else if ('speed' in d || d.panel) {
        const name = d.panel || 'speed';
        player.panel =
          name === 'close' ||
          name === player.panel ||
          (name === 'subs' && ['audio', 'sync'].includes(player.panel))
            ? null
            : name;
        renderPanel(true);
      } else if (d.rate) {
        player.speed = Number(d.rate);
        player.panel = null;
        renderPanel();
      } else if (d.ptab || d.sub || d.size || d.boost || d.sdelay || 'resetTiming' in d || 'resetDelay' in d) {
        if (d.ptab) player.panel = d.ptab;
        if (d.sub) player.sub = d.sub;
        if (d.size) {
          player.size = d.size;
          osd('Subtitle size ' + sizes[d.size] * 100 + '%');
        }
        if ('resetTiming' in d) player.sdelay = 0;
        if ('resetDelay' in d) player.adelay = 0;
        if (d.boost) player.boost = d.boost;
        if (d.sdelay) player.sdelay += Number(d.sdelay);
        if (d.sdelay || 'resetTiming' in d) osd('Subtitles ' + player.sdelay + ' s');
        renderPanel();
      } else if ('crop' in d) {
        player.crop = !player.crop;
        osd(player.crop ? 'Crop to fill' : 'Fit to screen');
      } else if ('full' in d) fullscreen();
      else if ('mini' in d || 'unmini' in d || 'minip' in d) mini();
      tickUi();
      wakeChrome();
      schedule();
    }

    root.addEventListener('click', (e) => {
      if (e.target.closest('input,select,label,[data-track]')) return;
      const el =
        e.target.closest('button,[data-open],[data-play],[data-minip]') ||
        e.target.closest('.m-poster,.m-ranked')?.querySelector('[data-open]');
      if (state.panel && !e.target.closest('.utility')) back();
      else if (el?.dataset.scroll) {
        const row = el.closest('.m-chart-head').nextElementSibling;
        row.scrollBy({
          left: Number(el.dataset.scroll) * row.clientWidth * 0.8,
          behavior: still ? 'instant' : 'smooth',
        });
      } else if (el) action(el.dataset);
      else if (state.view.name === 'player' && !e.target.closest('[data-stop],.m-island,.m-ptop,.m-scrub')) {
        if (player.panel) {
          player.panel = null;
          renderPanel();
        } else togglePlayback();
        wakeChrome();
      }
      if (!root.contains(document.activeElement)) root.focus({ preventScroll: true });
    });
    root.addEventListener('input', (e) => {
      const r = e.target;
      if (r.hasAttribute('data-search')) {
        const term = r.value;
        const cursor = r.selectionStart;
        state.search = term;
        if (!['movies', 'series'].includes(state.tab)) state.tab = term ? 'search' : 'home';
        const page = root.querySelector('.m-page');
        page.outerHTML = state.tab === 'home' ? home() : browse(state.tab);
        const wall = root.querySelector('[data-wall]')?.dataset.wall;
        root.querySelector('.m-wall').style.backgroundImage = wall ? 'url(' + wall + ')' : '';
        const input = root.querySelector('[data-search]');
        if (input && input !== r) {
          input.focus({ preventScroll: true });
          input.setSelectionRange(cursor, cursor);
        }
        root.querySelectorAll('[data-open]:not(button),[data-play]:not(button)').forEach((el) => {
          el.tabIndex = 0;
          el.setAttribute('role', 'button');
        });
      } else if (r.dataset.range === 'vol') {
        player.vol = Number(r.value);
        unmute(player.vol > 0);
        tickUi();
      } else if (r.dataset.range === 'adelay') {
        player.adelay = Number(r.value);
        r.style.setProperty('--v', (player.adelay + 2) * 25 + '%');
        r.parentElement.querySelector('output').textContent = delayValue();
        r.parentElement.querySelector('[data-reset-delay]').disabled = player.adelay === 0;
      }
    });
    root.addEventListener('change', (e) => {
      if (e.target.dataset.pref) player[e.target.dataset.pref] = e.target.value;
      else if (e.target.matches('[data-order],[data-year]')) {
        state.genre = 'All';
        state[e.target.hasAttribute('data-order') ? 'order' : 'year'] = e.target.value;
        render();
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
    root.addEventListener('pointermove', wakeChrome);
    function sliderKey(e) {
      if (!e.target.matches('[role=slider]')) return false;
      const delta = e.shiftKey ? 60 : Math.min(10, player.dur / 24);
      const times = { ArrowLeft: player.t - delta, ArrowRight: player.t + delta, Home: 0, End: player.dur };
      if (!(e.key in times)) return false;
      e.preventDefault();
      seek(times[e.key]);
      return true;
    }

    function tvMove(e) {
      const dir = e.key;
      if (!dir.startsWith('Arrow') || state.layout !== 'tv' || state.view.name === 'player') return false;
      const visible = [...root.querySelectorAll('button,[data-open],[data-play]')].filter((el) => el.offsetWidth);
      let current = e.target;
      let next;
      if (!visible.includes(current))
        next = root.querySelector('.tv-actions [data-play],[data-open]') || visible[0];
      else if (current.closest('.rail') && dir === 'ArrowRight') next = root.querySelector('[data-open]');
      else {
        const horizontal = ['ArrowRight', 'ArrowLeft'].includes(dir);
        const axis = horizontal ? 'left' : 'top';
        const other = horizontal ? 'top' : 'left';
        const sign = ['ArrowLeft', 'ArrowUp'].includes(dir) ? -1 : 1;
        const from = current.getBoundingClientRect();
        let best = Infinity;
        for (const el of visible) {
          if (el === current) continue;
          const r = el.getBoundingClientRect();
          const d = sign * (r[axis] - from[axis]);
          if (d < 5 || (dir !== 'ArrowLeft' && !current.closest('.rail') && el.closest('.rail'))) continue;
          const distance = d + Math.abs(r[other] - from[other]) * 4;
          if (distance < best) {
            next = el;
            best = distance;
          }
        }
      }
      next?.focus({ preventScroll: true });
      if (next) {
        const row = next.closest('.m-row,.m-posters');
        if (row) {
          const card = next.closest('.tv-episode') || next;
          row.scrollLeft = Math.max(0, card.offsetLeft - row.offsetLeft - 10);
        }
        const page = next.closest('.m-page');
        const group = next.closest('.tv-group');
        if (group) page.scrollTop = group.offsetTop - page.firstElementChild.offsetTop;
        else if (page) {
          const bounds = page.getBoundingClientRect();
          const y = ((next.getBoundingClientRect().top - bounds.top) * page.clientHeight) / bounds.height;
          if (y < 0 || y + next.offsetHeight > page.clientHeight) page.scrollTop += y - 120;
        }
      }
      return true;
    }
    root.addEventListener('focusin', (e) => {
      if (state.view.name === 'player') wakeChrome();
      const card = e.target.closest('.tv-rows [data-open]');
      if (!card) return;
      const title = byId[card.dataset.open];
      state.tvFocus = title.id;
      root.querySelector('.tv-hero').innerHTML = tvHero(title);
      root.querySelector('.tv-art').style.backgroundImage =
        'url(' + (title.backdrop ? IMG + title.backdrop + '.jpg' : title.poster) + ')';
    });

    root.addEventListener('keydown', (e) => {
      if ((e.ctrlKey || e.metaKey) && e.key === 'f' && root.querySelector('[data-search]')) {
        e.preventDefault();
        root.querySelector('[data-search]').focus();
        return;
      }
      if (e.key === 'Escape') {
        if (document.fullscreenElement === scaler) {
          e.stopPropagation();
          return;
        }
        e.preventDefault();
        e.stopPropagation();
        if (state.panel) {
          back();
          root.focus({ preventScroll: true });
        } else if (player.panel) {
          player.panel = null;
          renderPanel();
        } else if (expanded === box) expand();
        else if (state.view.name !== 'home') back();
        return;
      }
      if (e.target.matches('input,select') || e.ctrlKey || e.metaKey || e.altKey || sliderKey(e)) return;
      if (tvMove(e)) {
        e.preventDefault();
        return;
      }
      if (e.target.matches('[role=button]') && (e.key === 'Enter' || e.key === ' ')) {
        e.preventDefault();
        e.target.click();
        return;
      }
      if (e.target.matches('button') && (e.key === ' ' || e.key === 'Enter')) return;
      if (e.key === '?' && !state.panel) {
        action({ tool: 'keys' });
        return;
      }
      if (state.view.name !== 'player' || state.panel) return;
      if (state.layout === 'tv' && e.key === 'Enter') {
        e.preventDefault();
        if (player.hideControls) wakeChrome();
        else togglePlayback();
        return;
      }
      const key = e.key.length === 1 ? e.key.toLowerCase() : e.key;
      const acts = {
        ' ': () => togglePlayback(true),
        ArrowLeft: () => seek(player.t - (e.shiftKey ? 60 : 10)),
        ArrowRight: () => seek(player.t + (e.shiftKey ? 60 : 10)),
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
        m: () => action({ mute: '' }),
        f: fullscreen,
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
      if (!Object.hasOwn(acts, key)) return;
      e.preventDefault();
      acts[key]();
      if (['j', 'k', 'l'].includes(key)) osd(player.speed + '×');
      if (['g', 'h'].includes(key)) osd('Subtitles ' + player.sdelay + ' s');
      if (player.panel) renderPanel();
      tickUi();
      wakeChrome();
    });

    // Keep the app's coordinate system. Expanded desktop uses the available space
    // at native scale. The phone flows at its real width instead of miniaturizing.
    function fit() {
      const max = scaler.clientWidth;
      if (!max) return;
      const native = document.fullscreenElement === scaler;
      const full = expanded === box || native;
      const phone = state.layout === 'phone';
      const tv = state.layout === 'tv';
      const height = native ? innerHeight : Math.max(260, innerHeight - query('.preview-bar').offsetHeight - 40);
      let w, h, s;
      if (phone) {
        w = native ? max : Math.min(max, 410);
        h = full ? height : guided ? 420 : clamp(innerHeight - 168, 570, 798);
        s = 1;
      } else if (tv) {
        w = 960;
        h = 540;
        s = Math.min(max / w, full ? height / h : 1.3);
        if (native) {
          w = max / s;
          h = height / s;
        }
      } else {
        w = full ? Math.max(1160, max) : guided ? 1540 : clamp(max * 1.64, 1480, 2060);
        s = Math.min(1, max / w);
        h = full ? Math.max(560, height / s) : guided ? 750 : Math.round(w * 0.55);
      }
      root.style.width = w + 'px';
      root.style.setProperty('--cols', Math.ceil((root.clientWidth - 80) / 210));
      root.style.height = h + 'px';
      root.style.setProperty('--s', s);
      root.style.left = (max - w * s) / 2 + 'px';
      scaler.style.height = h * s + 'px';
      box.dataset.mode = state.layout;
      root.querySelectorAll('.m-chart-head').forEach((head) => {
        const row = head.nextElementSibling;
        head.lastElementChild.hidden = row.scrollWidth <= row.clientWidth;
      });
      box
        .querySelectorAll('[data-layout]')
        .forEach((b) => b.setAttribute('aria-pressed', b.dataset.layout === state.layout));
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
    document.addEventListener('fullscreenchange', fit);
    let previousFocus;
    function expand() {
      const open = expanded !== box;
      expanded = open ? box : null;
      if (open) previousFocus = document.activeElement;
      else if (player.id && player.playing) {
        player.playing = false;
        clip.sound(player, false);
        tickUi();
        wakeChrome();
      }
      box.classList.toggle('expanded', open);
      query('[data-expand]').textContent = open ? 'Close preview' : 'Expand preview';
      for (let node = box; node !== document.body; node = node.parentElement) {
        for (const other of node.parentElement.children) {
          if (other !== node && !['SCRIPT', 'STYLE'].includes(other.tagName)) other.inert = open;
        }
      }
      fit();
      if (open) {
        box.scrollTop = 0;
        root.focus({ preventScroll: true });
      } else (previousFocus?.isConnected ? previousFocus : query('[data-expand]')).focus({ preventScroll: true });
      document.dispatchEvent(new Event('previewchange'));
    }
    query('[data-expand]').onclick = expand;
    box.addEventListener('keydown', (e) => {
      if (e.key === 'Escape' && expanded === box) expand();
    });
    if (replay) {
      replay.onclick = () => {
        player.t = 0;
        player.panel = null;
        player.playing = started = true;
        failed = false;
        waiting = true;
        engine.reset();
        render();
      };
      document.querySelector('[data-try]').onclick = (e) => {
        e.preventDefault();
        state.panel = null;
        if (player.mini) mini();
        if (state.view.name === 'player' && isClip()) replay.click();
        else {
          if (state.view.name === 'player') back();
          openPlayer('sintel');
        }
        expand();
      };
    }
    box.querySelectorAll('[data-layout]').forEach(
      (b) =>
        (b.onclick = () => {
          state.manual = true;
          state.layout = b.dataset.layout;
          state.tvFocus = 'pioneer';
          state.panel = null;
          player.id = null;
          player.mini = false;
          player.panel = null;
          action({ tab: 'home' });
          if (state.layout === 'tv') root.focus({ preventScroll: true });
        }),
    );
    narrow.addEventListener('change', () => {
      if (!state.manual) {
        state.layout = defaultLayout();
        render();
      }
    });
    new ResizeObserver(fit).observe(scaler);
    window.addEventListener('resize', fit);
    document.addEventListener('pickschange', () => {
      if (state.tab === 'home' && state.view.name === 'home') {
        const scroll = root.querySelector('.m-page')?.scrollTop;
        render();
        root.querySelector('.m-page').scrollTop = scroll || 0;
      }
    });

    root.tabIndex = 0;
    root.setAttribute('role', 'region');
    root.setAttribute('aria-label', 'Phoenix Player interactive preview');
    scaler.classList.add('live');
    if (!guided) {
      render();
      return;
    }

    function restart(autoplay = true) {
      state.stack = [];
      state.view = { name: 'home' };
      state.tab = 'home';
      state.panel = null;
      Object.assign(player, { sub: 'off', boost: 'Off', adelay: 0, sdelay: 0, size: 'M', vol: 100 });
      openPlayer('sintel', 0, null, autoplay);
      query('.explain').textContent =
        'Try the controls above. The piece map simulates a 4 Mbps film. Real speeds depend on the file and available peers.';
      box.querySelectorAll('[data-feature]').forEach((b) => b.setAttribute('aria-pressed', false));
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
    query('select').onchange = (e) => {
      mbps = Number(e.target.value);
      schedule();
    };
    map.addEventListener('pointerdown', drag);
    map.addEventListener('keydown', sliderKey);
    box.querySelectorAll('[data-feature]').forEach(
      (button) =>
        (button.onclick = () => {
          const feature = button.dataset.feature;
          if (state.panel) back();
          if (player.mini) mini();
          if (player.t >= player.dur) restart();
          player.panel = null;
          if (feature === 'boost') {
            player.panel = 'audio';
            player.boost = 'Medium';
          }
          if (feature === 'subs') {
            player.panel = 'subs';
            player.sub = 'en';
          }
          if (feature === 'sync') player.panel = 'audio';
          if (feature === 'speed') player.panel = 'speed';
          if (!started && feature !== 'keys') togglePlayback();
          if (feature === 'mini') mini();
          else {
            renderPanel(true);
            if (feature === 'keys') action({ tool: 'keys' });
            if (feature === 'sync') root.querySelector('[data-range=adelay]').focus({ preventScroll: true });
          }
          box.querySelectorAll('[data-feature]').forEach((b) => b.setAttribute('aria-pressed', b === button));
          query('.explain').textContent = tips[feature];
          revealPlayer();
          schedule();
        }),
    );
    restart(!still);
  }

  document.querySelectorAll('[data-mock]').forEach(mount);
})();
