const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { join } = require('node:path');
const { test } = require('node:test');
const vm = require('node:vm');

const script = readFileSync(join(__dirname, '../site/app.js'), 'utf8');

function release(version, ...names) {
  return {
    tag_name: 'v' + version,
    published_at: '2026-12-01T00:00:00Z',
    assets: names.map((name) => ({
      name, size: 1024, browser_download_url: `https://files.example.test/${version}/${name}`,
    })),
  };
}

async function render(releases) {
  const elements = {};
  vm.runInNewContext(script, {
    navigator: { platform: 'Win32' },
    document: { getElementById: (id) => elements[id] ??= { insertAdjacentHTML() {} } },
    fetch: async () => ({ ok: true, json: async () => releases }),
  });
  await new Promise(setImmediate);
  return elements;
}

test('the primary installer and other files can come from different releases', async () => {
  const page = await render([
    release('2.0', 'android-armeabi-v7a.apk', 'SHA256SUMS.txt'),
    release('1.9', 'windows-setup.exe', 'SHA256SUMS.txt'),
    release('1.8', 'windows-setup.exe', 'SHA256SUMS.txt'),
  ]);
  assert.match(page['primary-download'].href, /1\.9\/windows-setup/);
  assert.match(page['primary-label'].textContent, /1\.9/);
  assert.match(page['hero-meta'].textContent, /1\.9/);
  assert.match(page['download-version'].textContent, /2\.0/);
  assert.match(page.checksums.innerHTML, /1\.9\/SHA256SUMS/);
  assert.match(page.checksums.innerHTML, /2\.0\/SHA256SUMS/);
  assert.doesNotMatch(page.checksums.innerHTML, /1\.8/);
});

test('an old release\'s portable zip is not offered', async () => {
  const page = await render([
    release('2.0', 'Phoenix-windows-x64-setup.exe', 'SHA256SUMS.txt'),
    release('1.7', 'Phoenix-windows-x64-setup.exe', 'Phoenix-windows-x64.zip', 'SHA256SUMS.txt'),
  ]);
  assert.doesNotMatch(page.platforms.innerHTML, /\.zip/);
  assert.doesNotMatch(page.checksums.innerHTML, /1\.7/);
});

test('never substitutes new checksums for an old installer', async () => {
  const page = await render([
    release('2.0', 'SHA256SUMS.txt'),
    release('1.9', 'windows-setup.exe'),
  ]);
  assert.match(page.checksums.innerHTML, /No checksum file for 1\.9/);
  assert.doesNotMatch(page.checksums.innerHTML, /2\.0\/SHA256SUMS/);
});

test('release notes start collapsed and still identify the latest release', async () => {
  const page = await render([release('2.0', 'windows-setup.exe')]);
  assert.match(page.releases.innerHTML, /<details class="release glass">/);
  assert.match(page.releases.innerHTML, /tag-latest/);
});

test('missing release data preserves a clearly labeled GitHub download path', async () => {
  const page = await render([]);
  assert.equal(page['primary-label'].textContent, 'Download on GitHub');
  assert.match(page.platforms.innerHTML, /github\.com\/rusted-phoenix\/phoenix-player\/releases/);
  assert.match(page.releases.innerHTML, /View downloads/);
});
