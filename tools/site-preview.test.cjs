// Run with node --test tools/site-*.test.cjs
const test = require('node:test');
const assert = require('node:assert/strict');
const { PieceWindow, rank } = require('../site/fx.js');

test('a seek immediately moves the read-ahead window and prioritizes the first gap', () => {
  const pieces = new PieceWindow();
  pieces.advance(0, 1, 8);
  assert.equal(pieces.total, 8);
  assert.deepEqual(pieces.at(0), { first: 0, end: 8, limit: 12 });
  pieces.advance(0.75, 0, 8);
  assert.equal(pieces.active, 72);
  pieces.advance(0.75, 0.5, 8);
  assert.deepEqual(pieces.at(0.75), { first: 72, end: 76, limit: 84 });
  assert.equal(pieces.at(0).end, 8);
  assert.equal(pieces.total, 12);
});

test('the player rail keeps downloaded segments separate across a seek and clears on restart', () => {
  const pieces = new PieceWindow();
  assert.equal(pieces.downloadedRail(), 'none');
  pieces.advance(0, 1, 12);
  pieces.advance(0.75, 1, 12);
  assert.equal(
    pieces.downloadedRail(),
    'linear-gradient(90deg, var(--m-downloaded) 0% 12.5%, transparent 12.5% 75%, var(--m-downloaded) 75% 87.5%, transparent 87.5% 100%)',
  );
  pieces.advance(0, 10, 12);
  assert.equal(pieces.downloadedRail(), 'var(--m-downloaded)');
  pieces.reset();
  assert.equal(pieces.downloadedRail(), 'none');
});

test('slow playback waits for contiguous pieces after a stall, including at the last scene', () => {
  const pieces = new PieceWindow();
  pieces.advance(0, 1, 2);
  assert.equal(pieces.buffering(0, true), true);
  pieces.advance(0, 0.5, 2);
  assert.equal(pieces.buffering(0, true), false);
  assert.equal(pieces.buffering(2 / 96, false), false);
  assert.equal(pieces.buffering(3 / 96, false), true);
  assert.equal(pieces.buffering(0.999, true), true);
  pieces.advance(0.999, 0.5, 2);
  assert.equal(pieces.buffering(0.999, true), false);
  assert.equal(pieces.buffering(1, true), false);
});

test('faster connections build a lead, finish all pieces and stop fetching', () => {
  for (const mbps of [2, 8, 24]) {
    const pieces = new PieceWindow();
    pieces.advance(0, 1, mbps);
    assert.equal(pieces.total, mbps);
    if (mbps >= 8) assert.ok(pieces.at(0).end > 4);
    pieces.advance(0.5, 96 / mbps, mbps);
    assert.equal(pieces.total, pieces.count);
    assert.equal(pieces.at(0).end, pieces.count);
    assert.equal(pieces.active, -1);
  }
});

test('Restart clears the download, active request and accumulated partial piece', () => {
  const pieces = new PieceWindow();
  pieces.advance(0.3, 2.25, 2);
  pieces.reset();
  assert.deepEqual(pieces, new PieceWindow());
  pieces.advance(0, 0.25, 2);
  assert.equal(pieces.total, 0);
  assert.equal(pieces.active, 0);
});

test('votes change genre-based picks, omit evaluated titles and reset cleanly', () => {
  const catalog = [
    { id: 'a', title: 'A', genres: 'Adventure · Fantasy', rating: 7 },
    { id: 'b', title: 'B', genres: 'Fantasy', rating: 6 },
    { id: 'c', title: 'C', genres: 'Comedy', rating: 8 },
    { id: 'd', title: 'D', genres: 'Adventure', rating: 9 },
  ];
  const votes = new Map();
  const initial = rank(catalog, votes);
  votes.set('a', 1);
  assert.deepEqual(
    rank(catalog, votes).map((t) => t.id),
    ['d', 'b', 'c'],
  );
  assert.equal(rank(catalog, votes)[0].reason, 'Adventure like A');
  votes.set('a', -1);
  assert.equal(rank(catalog, votes)[0].id, 'c');
  votes.clear();
  assert.deepEqual(rank(catalog, votes), initial);
});

test('the soundtrack is loaded on demand, shared and only scrubbed when seekable', async () => {
  const { readFileSync } = require('node:fs');
  const { join } = require('node:path');
  const { runInNewContext } = require('node:vm');
  const requests = [];
  const window = {};
  const script = readFileSync(join(__dirname, '../site/fx.js'), 'utf8');
  runInNewContext(script, {
    window,
    document: { createElement: () => ({ getContext() {} }) },
    Audio: class {
      currentTime = 0;
      seekable = { length: 0 };
    },
    fetch: async (url) => {
      requests.push(url);
      return { ok: true, blob: async () => 'track' };
    },
    URL: { createObjectURL: (blob) => 'blob:' + blob },
  });
  const a = new window.PhoenixPreview.Clip();
  const b = new window.PhoenixPreview.Clip();
  assert.equal(requests.length, 0);
  await Promise.all([a.enableAudio(), b.enableAudio()]);
  assert.deepEqual(requests, ['img/clip/sound.mp3']);
  assert.equal(a.audio.src, 'blob:track');
  assert.equal(a.audio.src, b.audio.src);
  const player = { t: 3, adelay: 0.05, vol: 100, speed: 1 };
  a.sound(player, true);
  assert.equal(a.audio.currentTime, 0);
  a.audio.seekable.length = 1;
  a.sound(player, true);
  assert.equal(a.audio.currentTime, 2.95);
});
