// Reads the releases from the GitHub API in the browser, so the page always shows the
// latest release without being rebuilt.
(() => {
  'use strict';

  const REPO = 'rusted-phoenix/phoenix-player';
  const API = `https://api.github.com/repos/${REPO}/releases?per_page=50`;
  const RELEASES_PAGE = `https://github.com/${REPO}/releases`;
  const CACHE_KEY = 'phoenix-releases-v1';
  const CACHE_MS = 10 * 60 * 1000;

  const ICONS = {
    windows: '<svg viewBox="0 0 24 24"><path d="M3 5.1 10.4 4v7.2H3V5.1Zm0 13.8 7.4 1.1v-7.1H3v6Zm8.3 1.2L21 21.5v-8.6h-9.7v7.2Zm0-16.2v7.3H21V2.5l-9.7 1.4Z"/></svg>',
    apple: '<svg viewBox="0 0 24 24"><path d="M16.4 12.6c0-2.6 2.1-3.8 2.2-3.9-1.2-1.8-3.1-2-3.7-2-1.6-.2-3.1.9-3.9.9-.8 0-2-.9-3.4-.9-1.7 0-3.3 1-4.2 2.6-1.8 3.1-.5 7.7 1.3 10.2.9 1.2 1.9 2.6 3.2 2.6 1.3-.1 1.8-.8 3.3-.8 1.6 0 2 .8 3.4.8 1.4 0 2.3-1.3 3.1-2.5 1-1.4 1.4-2.8 1.4-2.9 0 0-2.7-1-2.7-4.1ZM13.9 5c.7-.9 1.2-2 1-3.2-1 0-2.3.7-3 1.6-.7.8-1.3 2-1.1 3.1 1.2.1 2.3-.6 3.1-1.5Z"/></svg>',
    android: '<svg viewBox="0 0 24 24"><path d="M17.6 9.5 19.4 6.3a.4.4 0 0 0-.7-.4l-1.9 3.3A11.4 11.4 0 0 0 12 8.2c-1.7 0-3.3.4-4.8 1L5.3 5.9a.4.4 0 0 0-.7.4l1.8 3.2C3.3 11.2 1.2 14.4 1 18h22c-.2-3.6-2.3-6.8-5.4-8.5ZM7 15.3a1 1 0 1 1 0-2 1 1 0 0 1 0 2Zm10 0a1 1 0 1 1 0-2 1 1 0 0 1 0 2Z"/></svg>',
    tv: '<svg viewBox="0 0 24 24"><path d="M21 4H3a2 2 0 0 0-2 2v11a2 2 0 0 0 2 2h7v1H8v2h8v-2h-2v-1h7a2 2 0 0 0 2-2V6a2 2 0 0 0-2-2Zm0 13H3V6h18v11Z"/></svg>',
    download: '<svg viewBox="0 0 24 24"><path d="M11 3h2v10.2l3.6-3.6L18 11l-6 6-6-6 1.4-1.4 3.6 3.6V3ZM4 19h16v2H4v-2Z"/></svg>',
  };

  // One card per platform. `files` are matched against asset names in order; the first
  // file is the main download.
  const PLATFORMS = [
    {
      id: 'windows', name: 'Windows', icon: ICONS.windows, req: 'Windows 10 or 11, x64',
      hint: 'Installs for your user only, no admin rights. New versions install over the old one and keep your settings.',
      files: [
        { re: /windows.*setup\.exe$/i, label: 'Installer' },
        { re: /windows.*\.zip$/i, label: 'Portable zip' },
      ],
    },
    {
      id: 'macos', name: 'macOS', icon: ICONS.apple, req: 'macOS 12+ on Apple Silicon (M1 or later)',
      hint: 'Open it and drag Phoenix Player to Applications. Intel Macs aren’t supported.',
      files: [{ re: /macos.*\.dmg$/i, label: 'Disk image' }],
    },
    {
      id: 'android', name: 'Android', icon: ICONS.android, req: 'Android 7.0 or newer',
      hint: 'arm64-v8a fits almost every phone; armeabi-v7a is for older 32-bit ones.',
      files: [
        { re: /android.*arm64.*\.apk$/i, label: 'APK (arm64-v8a)' },
        { re: /android.*armeabi.*\.apk$/i, label: 'APK (armeabi-v7a)' },
      ],
    },
    {
      id: 'tv', name: 'Android TV', icon: ICONS.tv, req: 'Android TV and Google TV',
      hint: 'The same APKs, with screens made for the remote. Many TVs run 32-bit Android: if arm64-v8a doesn’t install, use armeabi-v7a.',
      files: [
        { re: /android.*arm64.*\.apk$/i, label: 'APK (arm64-v8a)' },
        { re: /android.*armeabi.*\.apk$/i, label: 'APK (armeabi-v7a)' },
      ],
    },
    {
      id: 'ios', name: 'iOS', icon: ICONS.apple, req: 'iOS 15 or newer',
      hint: 'Unsigned IPA. Sideload it with AltStore, SideStore or Sideloadly.',
      files: [{ re: /ios.*\.ipa$/i, label: 'IPA (unsigned)' }],
    },
  ];

  const $ = (id) => document.getElementById(id);

  function esc(s) {
    return String(s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
  }

  function fmtSize(bytes) {
    if (!bytes) return '';
    const mb = bytes / (1024 * 1024);
    return mb >= 1 ? `${mb.toFixed(mb >= 100 ? 0 : 1)} MB` : `${Math.max(1, Math.round(bytes / 1024))} KB`;
  }

  function fmtDate(iso) {
    if (!iso) return '';
    return new Date(iso).toLocaleDateString(undefined, { year: 'numeric', month: 'long', day: 'numeric' });
  }

  function version(release) {
    return (release.name || release.tag_name || '').replace(/^v(?=\d)/, '');
  }

  function safeUrl(url) {
    return /^https?:\/\//i.test(url) ? url : '#';
  }

  // Small Markdown subset used by the changelog: headings, bullet lists (with wrapped
  // continuation lines), paragraphs, links, bare URLs, **bold**, *italic*, `code`.
  function inline(text) {
    const codes = [];
    let s = esc(text).replace(/`([^`]+)`/g, (_, c) => { codes.push(c); return `\u0000${codes.length - 1}\u0000`; });
    s = s.replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, (_, t, u) => `<a href="${safeUrl(u)}" rel="noopener">${t}</a>`);
    s = s.replace(/(^|[\s(])(https?:\/\/[^\s<)]+)/g, (_, p, u) => `${p}<a href="${u}" rel="noopener">${u.replace(/^https?:\/\/github\.com\//, '')}</a>`);
    s = s.replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>');
    s = s.replace(/(^|[^*\w])\*([^*\s][^*]*)\*(?!\w)/g, '$1<em>$2</em>');
    return s.replace(/\u0000(\d+)\u0000/g, (_, i) => `<code>${codes[Number(i)]}</code>`);
  }

  function markdown(md) {
    const lines = String(md || '').replace(/\r\n?/g, '\n').split('\n');
    const out = [];
    let list = null; // current list item texts
    let para = null;
    const flushPara = () => { if (para) { out.push(`<p>${inline(para.join(' '))}</p>`); para = null; } };
    const flushList = () => { if (list) { out.push(`<ul>${list.map((li) => `<li>${inline(li)}</li>`).join('')}</ul>`); list = null; } };

    for (const raw of lines) {
      const line = raw.replace(/\s+$/, '');
      if (!line.trim()) { flushPara(); flushList(); continue; }
      const h = /^(#{1,6})\s+(.*)$/.exec(line);
      const li = /^\s{0,3}[-*+]\s+(.*)$/.exec(line);
      if (h) {
        flushPara(); flushList();
        const level = Math.min(4, Math.max(2, h[1].length));
        out.push(`<h${level}>${inline(h[2])}</h${level}>`);
      } else if (li) {
        flushPara();
        (list = list || []).push(li[1]);
      } else if (list && /^\s+/.test(line)) {
        list[list.length - 1] += ' ' + line.trim();
      } else {
        flushList();
        (para = para || []).push(line.trim());
      }
    }
    flushPara(); flushList();
    return out.join('');
  }

  function detectPlatform() {
    const ua = navigator.userAgent || '';
    const plat = (navigator.userAgentData && navigator.userAgentData.platform) || navigator.platform || '';
    if (/android/i.test(ua)) return /\b(tv|aft\w*|bravia|smart-?tv)\b/i.test(ua) ? 'tv' : 'android';
    if (/iphone|ipad|ipod/i.test(ua) || (/mac/i.test(plat) && navigator.maxTouchPoints > 1)) return 'ios';
    if (/mac/i.test(plat) || /macintosh/i.test(ua)) return 'macos';
    if (/win/i.test(plat) || /windows/i.test(ua)) return 'windows';
    return null;
  }

  async function loadReleases() {
    try {
      const cached = JSON.parse(sessionStorage.getItem(CACHE_KEY) || 'null');
      if (cached && Date.now() - cached.at < CACHE_MS) return cached.data;
    } catch (_) { /* ignore a broken cache */ }
    const res = await fetch(API, { headers: { Accept: 'application/vnd.github+json' } });
    if (!res.ok) throw new Error(`GitHub answered ${res.status}`);
    const data = (await res.json()).filter((r) => !r.draft);
    try { sessionStorage.setItem(CACHE_KEY, JSON.stringify({ at: Date.now(), data })); } catch (_) { /* full or blocked */ }
    return data;
  }

  // For each platform file, the newest stable release that has it.
  function resolveFiles(platform, stable) {
    return platform.files.map((f) => {
      for (const r of stable) {
        const asset = r.assets.find((a) => f.re.test(a.name));
        if (asset) return { ...f, asset, release: r };
      }
      return null;
    }).filter(Boolean);
  }

  function renderPlatforms(stable, latest, current) {
    const offered = new Set();
    const cards = PLATFORMS.map((p) => {
      const files = resolveFiles(p, stable);
      for (const file of files) offered.add(file.release);
      const links = files.length
        ? files.map((f, i) => {
          const older = f.release !== latest ? ` · ${esc(version(f.release))}` : '';
          return `<a class="file${i === 0 ? ' main' : ''}" href="${esc(f.asset.browser_download_url)}">
              <span class="label">${ICONS.download}${esc(f.label)}</span>
              <span class="size">${fmtSize(f.asset.size)}${older}</span>
            </a>`;
        }).join('')
        : `<a class="file" href="${RELEASES_PAGE}">Not in this release — see all releases</a>`;
      return `<article class="platform glass${p.id === current ? ' current' : ''}">
          <div class="platform-head">
            <div class="platform-icon">${p.icon}</div>
            <div><h3>${esc(p.name)}</h3><p class="req">${esc(p.req)}</p></div>
            ${p.id === current ? '<span class="badge">Your device</span>' : ''}
          </div>
          <p class="hint">${esc(p.hint)}</p>
          <div class="files">${links}</div>
        </article>`;
    });
    $('platforms').innerHTML = cards.join('');

    const checksums = stable.filter((r) => offered.has(r)).map((r) => {
      const sums = r.assets.find((a) => /sha256sums/i.test(a.name));
      return sums
        ? `<a href="${esc(sums.browser_download_url)}">SHA256SUMS.txt (${esc(version(r))})</a>`
        : `No checksum file for ${esc(version(r))}`;
    });
    $('checksums').innerHTML = [
      ...checksums,
      `Older versions are on the <a href="${RELEASES_PAGE}">releases page</a>.`,
    ].join(' · ');
  }

  function renderHero(stable, latest, current) {
    $('download-version').textContent = `Latest: ${version(latest)}`;
    const platform = PLATFORMS.find((p) => p.id === current);
    const main = platform && resolveFiles(platform, stable)[0];
    const release = main ? main.release : latest;
    $('hero-meta').textContent = `Version ${version(release)} · released ${fmtDate(release.published_at)}`;
    const btn = $('primary-download');
    if (main) {
      btn.href = main.asset.browser_download_url;
      $('primary-label').textContent = `Download ${version(release)} for ${platform.name}`;
      btn.insertAdjacentHTML('afterbegin', ICONS.download.replace('<svg', '<svg width="18" height="18" fill="currentColor"'));
    } else {
      btn.href = '#download';
      $('primary-label').textContent = `Download ${version(latest)}`;
    }
  }

  function renderChangelog(releases, latest) {
    $('releases').innerHTML = releases.map((r) => {
      const body = (r.body || '').trim() ? markdown(r.body) : '<p class="muted">No notes for this release.</p>';
      return `<details class="release glass"${r === latest ? ' open' : ''}>
          <summary>
            <h3>${esc(version(r))}</h3>
            ${r === latest ? '<span class="tag-latest">Latest</span>' : ''}
            ${r.prerelease ? '<span class="tag-pre">Pre-release</span>' : ''}
            <span class="date">${esc(fmtDate(r.published_at))}</span>
            <a class="gh-link" href="${esc(r.html_url)}">On GitHub ↗</a>
          </summary>
          <div class="release-body">
            ${body}
          </div>
        </details>`;
    }).join('');
  }

  function renderError(err) {
    const msg = `Couldn’t load the releases (${esc(err.message || err)}). They are all on <a href="${RELEASES_PAGE}">GitHub</a>.`;
    $('hero-meta').innerHTML = msg;
    $('platforms').innerHTML = `<div class="glass error">${msg}</div>`;
    $('releases').innerHTML = `<div class="glass error">${msg}</div>`;
  }

  // Sections fade in once as they scroll into view (see `.js .reveal` in style.css).
  function revealOnScroll() {
    const els = document.querySelectorAll('.reveal');
    if (!('IntersectionObserver' in window)) {
      els.forEach((el) => el.classList.add('in'));
      return;
    }
    const io = new IntersectionObserver((entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        entry.target.classList.add('in');
        io.unobserve(entry.target);
      }
    }, { rootMargin: '0px 0px -8% 0px', threshold: 0.08 });
    els.forEach((el) => io.observe(el));
  }

  async function main() {
    revealOnScroll();
    const current = detectPlatform();
    try {
      const releases = await loadReleases();
      const stable = releases.filter((r) => !r.prerelease);
      const latest = stable[0] || releases[0];
      if (!latest) throw new Error('no releases yet');
      renderHero(stable.length ? stable : releases, latest, current);
      renderPlatforms(stable.length ? stable : releases, latest, current);
      renderChangelog(releases, latest);
    } catch (err) {
      renderError(err);
    }
  }

  main();
})();
