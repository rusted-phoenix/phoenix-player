// Keeps the setup page in step with the TV: asks for the cards every two
// seconds, replaces only the ones that changed, and sends forms without leaving
// the page. Without this script the page still works: forms reload it.
(() => {
  'use strict';
  const base = location.pathname;
  const link = document.getElementById('link');
  const EVERY = 2000;
  // The TV's screen counts as closed after this many failed tries in a row.
  const TRIES = 3;
  let timer = 0;
  let asking = false;
  let sending = 0;
  let missed = 0;

  const connected = (yes) => {
    missed = yes ? 0 : missed + 1;
    const closed = missed >= TRIES;
    if (!yes && !closed) return;
    const text = closed ? link.dataset.closed : link.dataset.connected;
    if (link.textContent !== text) link.textContent = text;
    link.className = closed ? 'link closed' : 'link';
    link.hidden = false;
  };

  const setNote = (card, ok, message) => {
    const note = card.querySelector('.note');
    note.className = `note ${ok ? 'good' : 'bad'}`;
    note.textContent = message;
  };

  // The fields a person fills in, by the form they are in.
  const fields = (card) => {
    const found = new Map();
    for (const form of card.querySelectorAll('form')) {
      const action = form.elements.namedItem('action').value;
      for (const field of form.querySelectorAll('input:not([type=hidden]), textarea')) {
        found.set(`${action}/${field.name}`, field);
      }
    }
    return found;
  };

  // Moves what the person has open and typed from a card to its new version.
  const carryOver = (from, to) => {
    const more = to.querySelectorAll('.more');
    from.querySelectorAll('.more').forEach((details, i) => {
      if (more[i]) more[i].open = details.open;
    });
    const next = fields(to);
    for (const [key, field] of fields(from)) {
      const target = next.get(key);
      if (target) target.value = field.value;
    }
    const focused = [...fields(from)].find(([, field]) => field === document.activeElement);
    const target = focused && next.get(focused[0]);
    if (!target) return () => {};
    const { selectionStart, selectionEnd } = focused[1];
    return () => {
      target.focus({ preventScroll: true });
      target.setSelectionRange(selectionStart, selectionEnd);
    };
  };

  // `sent`: the card whose form was just accepted; its fields start empty.
  const show = (cards, sent) => {
    for (const { id, hash, html } of cards) {
      const old = document.getElementById(id);
      if (!old || (old.dataset.hash === hash && id !== sent)) continue;
      const box = document.createElement('template');
      box.innerHTML = html;
      const card = box.content.firstElementChild;
      const finished = old.dataset.done === '0' && card.dataset.done === '1';
      card.querySelector('.fold').open = !finished && old.querySelector('.fold').open;
      const note = old.querySelector('.note');
      const good = note.classList.contains('good');
      // "Saved" doesn't stay on a card that turned out to have failed.
      if (note.textContent && !(good && card.dataset.failed)) setNote(card, good, note.textContent);
      if (finished && card.dataset.finished) setNote(card, true, card.dataset.finished);
      const refocus = id === sent ? () => {} : carryOver(old, card);
      old.replaceWith(card);
      refocus();
    }
  };

  const ask = async () => {
    clearTimeout(timer);
    if (asking || document.hidden) return;
    asking = true;
    try {
      const answer = await fetch(`${base}/live`, { cache: 'no-store' });
      if (!answer.ok) throw new Error(String(answer.status));
      const { cards } = await answer.json();
      // While a form is on its way its own answer brings the newer cards.
      if (!sending) show(cards);
      connected(true);
    } catch {
      // A phone stops a background tab's requests: that says nothing about the TV.
      if (!document.hidden) connected(false);
    }
    asking = false;
    timer = setTimeout(ask, EVERY);
  };

  // On a long card the answer to a sent form can be out of sight. It is the note
  // below the form, or the heading when there is no note or the form is folded
  // away (the next step comes first then).
  const showAnswer = (card, action, note) => {
    const form = [...card.querySelectorAll('form')].find(
      (f) => f.elements.namedItem('action').value === action,
    );
    const visible = form && !form.closest('details:not([open])');
    if (note && visible) card.querySelector('.note').scrollIntoView({ block: 'nearest' });
    else if (card.getBoundingClientRect().top < 0) card.scrollIntoView({ block: 'start' });
  };

  document.addEventListener('submit', async (event) => {
    event.preventDefault();
    const form = event.target;
    const card = form.closest('.card');
    const button = form.querySelector('button');
    if (button.disabled) return;
    const label = button.textContent;
    const body = new URLSearchParams(new FormData(form));
    button.disabled = true;
    button.textContent = document.body.dataset.busy;
    setNote(card, true, '');
    sending += 1;
    try {
      const answer = await fetch(base, {
        method: 'POST',
        headers: { accept: 'application/json' },
        body,
      });
      if (!answer.ok) throw new Error(String(answer.status));
      const { cards, note } = await answer.json();
      show(cards, note?.ok ? card.id : undefined);
      if (note) setNote(document.getElementById(card.id), note.ok, note.message);
      showAnswer(document.getElementById(card.id), body.get('action'), note);
      connected(true);
    } catch {
      setNote(document.getElementById(card.id), false, link.dataset.unreachable);
      showAnswer(document.getElementById(card.id), body.get('action'), true);
    }
    sending -= 1;
    button.disabled = false;
    button.textContent = label;
    ask();
  });

  // Copies an element's text (the clipboard API needs https, this does not).
  const copy = (element) => {
    getSelection().selectAllChildren(element);
    return document.execCommand('copy');
  };

  // Tapping the code copies it; the button copies the lines above it.
  document.addEventListener('click', (event) => {
    const code = event.target.closest('.code');
    if (code) copy(code);
    const button = event.target.closest('.copy');
    if (!button || button.textContent === button.dataset.copied) return;
    if (!copy(button.closest('li').querySelector('.lines'))) return;
    const label = button.textContent;
    button.textContent = button.dataset.copied;
    setTimeout(() => (button.textContent = label), 2000);
  });

  // The TV's QR code can point at one card.
  const wanted = location.hash && document.getElementById(location.hash.slice(1));
  if (wanted && wanted.classList.contains('card')) {
    for (const fold of document.querySelectorAll('.fold')) fold.open = wanted.contains(fold);
    wanted.scrollIntoView({ block: 'start' });
  }

  // Back from Trakt or TMDB: look at once instead of at the next tick.
  document.addEventListener('visibilitychange', ask);
  window.addEventListener('pageshow', ask);
  ask();
})();
