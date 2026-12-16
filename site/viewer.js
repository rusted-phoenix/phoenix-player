// Page effects that don't depend on the release data (that's app.js).

// Sections fade in once as they scroll into view (see `.js .reveal` in style.css).
(() => {
  'use strict';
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
})();

// Full-screen screenshot viewer: every `a.zoomable` opens its image here. Arrow keys or a
// swipe move between screenshots; the wheel, a pinch, a double-click/double-tap or the
// + and - keys zoom; dragging moves a zoomed image; Esc, the back button or a click
// beside the image closes it. Without JavaScript the links just open the image.
(() => {
  'use strict';

  const links = [...document.querySelectorAll('a.zoomable')];
  if (!links.length) return;

  const items = links.map((a) => {
    const img = a.querySelector('img');
    return { src: a.getAttribute('href'), caption: a.dataset.caption || '', alt: img ? img.alt : '' };
  });
  const MAX_ZOOM = 4;
  const STEP = 1.6;

  const svg = (d) => `<svg viewBox="0 0 24 24" aria-hidden="true"><path d="${d}"/></svg>`;
  const viewer = document.createElement('div');
  viewer.className = 'viewer';
  viewer.hidden = true;
  viewer.setAttribute('role', 'dialog');
  viewer.setAttribute('aria-modal', 'true');
  viewer.setAttribute('aria-label', 'Screenshot viewer');
  viewer.innerHTML = `
    <div class="viewer-bar">
      <span class="viewer-count" aria-live="polite"></span>
      <div class="viewer-tools">
        <button type="button" data-act="out" aria-label="Zoom out" title="Zoom out (−)">${svg('M5 12h14')}</button>
        <button type="button" data-act="in" aria-label="Zoom in" title="Zoom in (+)">${svg('M12 5v14M5 12h14')}</button>
        <button type="button" data-act="close" aria-label="Close" title="Close (Esc)">${svg('M6 6l12 12M18 6 6 18')}</button>
      </div>
    </div>
    <div class="viewer-stage"><img class="viewer-img" alt="" draggable="false"></div>
    <button type="button" class="viewer-nav prev" data-act="prev" aria-label="Previous screenshot">${svg('M15 5l-7 7 7 7')}</button>
    <button type="button" class="viewer-nav next" data-act="next" aria-label="Next screenshot">${svg('M9 5l7 7-7 7')}</button>
    <p class="viewer-caption"></p>`;
  document.body.appendChild(viewer);

  const stage = viewer.querySelector('.viewer-stage');
  const img = viewer.querySelector('.viewer-img');
  const count = viewer.querySelector('.viewer-count');
  const caption = viewer.querySelector('.viewer-caption');
  const btnIn = viewer.querySelector('[data-act="in"]');
  const btnOut = viewer.querySelector('[data-act="out"]');
  const btnClose = viewer.querySelector('[data-act="close"]');
  if (items.length < 2) viewer.classList.add('single');

  let index = 0;
  let scale = 1;
  let tx = 0;
  let ty = 0;
  let isOpen = false;
  let returnFocus = null;
  let closeTimer = 0;
  const pointers = new Map();
  let drag = null; // one-pointer gesture in progress
  let pinch = null; // { dist, mid } of the last two-pointer move
  let lastTap = { t: 0, x: 0, y: 0 };

  const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v));

  function apply(animate) {
    img.style.transition = animate ? 'transform 0.22s cubic-bezier(.2,.7,.2,1)' : 'none';
    img.style.transform = `translate3d(${tx}px, ${ty}px, 0) scale(${scale})`;
    viewer.classList.toggle('zoomed', scale > 1.01);
    btnOut.disabled = scale <= 1.01;
    btnIn.disabled = scale >= MAX_ZOOM - 0.01;
  }

  // Keeps a zoomed image covering the stage instead of sliding off it.
  function clampPan() {
    const mx = Math.max(0, (img.offsetWidth * scale - stage.clientWidth) / 2);
    const my = Math.max(0, (img.offsetHeight * scale - stage.clientHeight) / 2);
    tx = clamp(tx, -mx, mx);
    ty = clamp(ty, -my, my);
  }

  // A point relative to the stage centre, which is where the image centre sits.
  function stagePoint(x, y) {
    const r = stage.getBoundingClientRect();
    return { x: x - (r.left + r.width / 2), y: y - (r.top + r.height / 2) };
  }

  // Zooms so the image point under `p` stays under `p`.
  function zoomTo(next, p = { x: 0, y: 0 }, animate = true) {
    const ns = clamp(next, 1, MAX_ZOOM);
    tx = p.x - ((p.x - tx) * ns) / scale;
    ty = p.y - ((p.y - ty) * ns) / scale;
    scale = ns;
    if (scale <= 1.01) { scale = 1; tx = 0; ty = 0; }
    clampPan();
    apply(animate);
  }

  function show(i) {
    index = (i + items.length) % items.length;
    const item = items[index];
    scale = 1; tx = 0; ty = 0;
    apply(false);
    if (img.getAttribute('src') !== item.src) {
      img.classList.add('loading');
      img.src = item.src;
      img.decode().catch(() => {}).then(() => img.classList.remove('loading'));
    }
    img.alt = item.alt;
    caption.textContent = item.caption;
    count.textContent = `${index + 1} / ${items.length}`;
    for (const d of [1, -1]) new Image().src = items[(index + d + items.length) % items.length].src;
  }

  function open(i) {
    clearTimeout(closeTimer);
    returnFocus = document.activeElement;
    isOpen = true;
    viewer.hidden = false;
    document.documentElement.classList.add('viewer-open');
    show(i);
    requestAnimationFrame(() => viewer.classList.add('open'));
    btnClose.focus({ preventScroll: true });
    // The back button (or a phone's back gesture) closes the viewer instead of leaving.
    try { history.pushState({ phoenixViewer: true }, ''); } catch (_) { /* sandboxed */ }
  }

  function finishClose() {
    if (!isOpen) return;
    isOpen = false;
    pointers.clear();
    drag = null; pinch = null;
    viewer.classList.remove('open');
    document.documentElement.classList.remove('viewer-open');
    closeTimer = setTimeout(() => { viewer.hidden = true; }, 220);
    if (returnFocus && returnFocus.focus) returnFocus.focus({ preventScroll: true });
  }

  function close() {
    if (history.state && history.state.phoenixViewer) history.back(); // popstate finishes
    else finishClose();
  }

  window.addEventListener('popstate', finishClose);

  links.forEach((a, i) => a.addEventListener('click', (e) => {
    if (e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return;
    e.preventDefault();
    open(i);
  }));

  viewer.addEventListener('click', (e) => {
    const act = e.target.closest('[data-act]');
    if (!act) {
      // Empty space in the top bar or around the caption closes, like the backdrop.
      if (e.target === viewer || e.target.classList.contains('viewer-bar') || e.target === caption) close();
      return;
    }
    const a = act.dataset.act;
    if (a === 'close') close();
    else if (a === 'prev') show(index - 1);
    else if (a === 'next') show(index + 1);
    else if (a === 'in') zoomTo(scale * STEP);
    else if (a === 'out') zoomTo(scale / STEP);
  });

  document.addEventListener('keydown', (e) => {
    if (!isOpen) return;
    switch (e.key) {
      case 'Escape': close(); break;
      case 'ArrowLeft': show(index - 1); break;
      case 'ArrowRight': show(index + 1); break;
      case '+': case '=': zoomTo(scale * STEP); break;
      case '-': case '_': zoomTo(scale / STEP); break;
      case '0': zoomTo(1); break;
      case 'Tab': {
        // Keep focus inside the viewer.
        const f = [...viewer.querySelectorAll('button')].filter((b) => !b.disabled && b.offsetParent);
        if (!f.length) break;
        const at = f.indexOf(document.activeElement);
        const next = e.shiftKey ? (at <= 0 ? f.length - 1 : at - 1) : (at + 1) % f.length;
        f[next].focus();
        break;
      }
      default: return;
    }
    e.preventDefault();
  });

  stage.addEventListener('wheel', (e) => {
    e.preventDefault();
    const dy = e.deltaMode === 1 ? e.deltaY * 16 : e.deltaY;
    zoomTo(scale * Math.exp(-dy * 0.0018), stagePoint(e.clientX, e.clientY), false);
  }, { passive: false });

  // Pointer capture retargets click events to the stage, so hit-test the image's box.
  const overImage = (x, y) => {
    const r = img.getBoundingClientRect();
    return x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
  };

  stage.addEventListener('dblclick', (e) => {
    if (!overImage(e.clientX, e.clientY)) return;
    if (scale > 1.01) zoomTo(1);
    else zoomTo(2.5, stagePoint(e.clientX, e.clientY));
  });

  const pinchState = () => {
    const [a, b] = [...pointers.values()];
    return { dist: Math.hypot(a.x - b.x, a.y - b.y), mid: stagePoint((a.x + b.x) / 2, (a.y + b.y) / 2) };
  };

  stage.addEventListener('pointerdown', (e) => {
    if (e.pointerType === 'mouse' && e.button !== 0) return;
    stage.setPointerCapture(e.pointerId);
    pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (pointers.size === 1) {
      drag = { x0: e.clientX, y0: e.clientY, tx0: tx, ty0: ty, moved: false, touch: e.pointerType !== 'mouse', onImage: overImage(e.clientX, e.clientY) };
      viewer.classList.add('dragging');
    } else if (pointers.size === 2) {
      pinch = pinchState();
      if (drag) drag.moved = true;
    }
  });

  stage.addEventListener('pointermove', (e) => {
    if (!pointers.has(e.pointerId)) return;
    pointers.set(e.pointerId, { x: e.clientX, y: e.clientY });
    if (pointers.size >= 2 && pinch) {
      const now = pinchState();
      if (pinch.dist > 0) zoomTo(scale * (now.dist / pinch.dist), now.mid, false);
      tx += now.mid.x - pinch.mid.x;
      ty += now.mid.y - pinch.mid.y;
      clampPan();
      apply(false);
      pinch = now;
      return;
    }
    if (!drag) return;
    const dx = e.clientX - drag.x0;
    const dy = e.clientY - drag.y0;
    if (Math.abs(dx) + Math.abs(dy) > 5) drag.moved = true;
    if (scale > 1.01) {
      tx = drag.tx0 + dx;
      ty = drag.ty0 + dy;
      clampPan();
    } else {
      // Not zoomed: the image follows a sideways swipe (or a touch swipe down to close).
      tx = dx;
      ty = drag.touch && dy > 0 && dy > Math.abs(dx) ? dy : 0;
      viewer.style.setProperty('--pull', String(Math.min(1, ty / 300)));
    }
    apply(false);
  });

  function endPointer(e) {
    if (!pointers.has(e.pointerId)) return;
    pointers.delete(e.pointerId);
    if (pointers.size === 1) {
      // A pinch became a one-finger drag: carry on from where the finger is.
      const [p] = [...pointers.values()];
      drag = { x0: p.x, y0: p.y, tx0: tx, ty0: ty, moved: true, touch: true, onImage: true };
      pinch = null;
      return;
    }
    if (pointers.size > 0 || !drag) return;
    const d = drag;
    drag = null;
    pinch = null;
    viewer.classList.remove('dragging');
    viewer.style.removeProperty('--pull');
    const dx = e.clientX - d.x0;
    const dy = e.clientY - d.y0;

    if (!d.moved) {
      if (e.type === 'pointercancel') return;
      if (d.touch) {
        const now = Date.now();
        const twice = now - lastTap.t < 320 && Math.hypot(e.clientX - lastTap.x, e.clientY - lastTap.y) < 30;
        lastTap = twice ? { t: 0, x: 0, y: 0 } : { t: now, x: e.clientX, y: e.clientY };
        if (twice && d.onImage) {
          if (scale > 1.01) zoomTo(1); else zoomTo(2.5, stagePoint(e.clientX, e.clientY));
          return;
        }
      }
      if (!d.onImage && scale <= 1.01) close();
      return;
    }
    if (scale > 1.01) return;
    if (Math.abs(dx) > 60 && Math.abs(dx) > Math.abs(dy)) show(index + (dx < 0 ? 1 : -1));
    else if (d.touch && dy > 110 && dy > Math.abs(dx)) close();
    else { tx = 0; ty = 0; apply(true); }
  }
  stage.addEventListener('pointerup', endPointer);
  stage.addEventListener('pointercancel', endPointer);

  window.addEventListener('resize', () => {
    if (!isOpen) return;
    clampPan();
    apply(false);
  });
})();
