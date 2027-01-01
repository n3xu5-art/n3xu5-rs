// The keys of files and links (link-keys.mjs), as Drive and the page of a link use them: what fits, and what
// must not. `node crates/web/static-pages/link-keys.test.mjs`. It makes its own keys.
import assert from 'node:assert/strict';
import { createHash } from 'node:crypto';
import test from 'node:test';

globalThis.location = { origin: 'https://n3xu5.example' };
const m = await import('./link-keys.mjs');
const bytes = (s) => new TextEncoder().encode(s);
const aes = (raw) => crypto.subtle.importKey('raw', raw, 'AES-GCM', false, ['encrypt', 'decrypt']);
const dataRaw = crypto.getRandomValues(new Uint8Array(32));
const dataKey = await aes(dataRaw);
const opens = (p) => p.then(() => true, () => false);

test('a file with its own key and one without both open', async () => {
  const own = await m.newFileKey(dataKey);
  const name = 'Résumé 2027 ✓.pdf';
  for (const key of [own, undefined]) {
    const row = { name_ct: await m.sealName(dataKey, name, key), key_ct: key?.key_ct ?? null };
    assert.equal(await m.openName(dataKey, row), name);
    const body = await m.seal(key ? key.key : dataKey, bytes('the body'));
    assert.deepEqual(await m.open(await m.bodyKey(dataKey, row), body), bytes('the body'));
  }
});

test('a person with the link opens that file, and the data key opens nothing for them', async () => {
  const own = await m.newFileKey(dataKey);
  const { link, sealed } = await m.newLink(dataKey, own, 'for Sam');
  const name_ct = await m.sealName(dataKey, 'plan.txt', own);
  const got = await m.openLink(link.k, { ...sealed, name_ct });
  assert.equal(got.name, 'plan.txt');
  assert.deepEqual(await m.open(got.key, await m.seal(own.key, bytes('hi'))), bytes('hi'));
  // Something else of the same member, sealed with the data key.
  assert.equal(await opens(m.open(got.key, await m.seal(dataKey, bytes('private')))), false);
});

test('the server gets no key, no secret and no name of the link', async () => {
  const own = await m.newFileKey(dataKey);
  const { link, sealed } = await m.newLink(dataKey, own, 'for Sam');
  const sent = JSON.stringify(sealed);
  for (const kept of [link.secret, link.k, 'Sam', m.toB64url(own.raw), m.toB64url(dataRaw)]) assert.ok(!sent.includes(kept));
  assert.equal(sealed.secret_hash, createHash('sha256').update(link.secret).digest('hex'));
  // The shapes that the server checks (`file_links.rs`).
  assert.match(link.secret, /^[a-z2-7]{26}$/);
  assert.match(link.k, /^[\w-]{43}$/);
  assert.match(sealed.key_wrapped, /^[\w-]{80}$/);
  assert.match(sealed.key_ct, /^[\w-]{80}$/);
  const longest = await m.newLink(dataKey, own, '\u{1F469}'.repeat(80));
  assert.ok(longest.sealed.owner_ct.length <= 2048);
});

test('the address has the key after the #, and the member can read their own copy again', async () => {
  const own = await m.newFileKey(dataKey);
  const { link, sealed } = await m.newLink(dataKey, own, '');
  const url = new URL(m.address(link));
  assert.equal(url.pathname, '/s/' + link.secret);
  assert.equal(url.hash, '#k=' + link.k);
  assert.deepEqual(await m.openOwnLink(dataKey, sealed.owner_ct), link);
});

test('no seal opens as another thing, and none opens when it is changed', async () => {
  const own = await m.newFileKey(dataKey);
  const { link, sealed } = await m.newLink(dataKey, own, '');
  const name_ct = await m.sealName(dataKey, 'a', own);
  const swapped = [
    async () => m.openFileKey(dataKey, sealed.owner_ct),
    async () => m.openFileKey(dataKey, m.toB64url(await m.seal(dataKey, new Uint8Array(32)))), // A name of 32 letters.
    async () => m.openOwnLink(dataKey, sealed.key_ct),
    async () => m.openName(dataKey, { name_ct: sealed.key_ct, key_ct: null }),
    async () => m.openLink(link.k, { key_wrapped: sealed.key_ct, name_ct }),
    async () => m.openLink(m.toB64url(new Uint8Array(32)), { ...sealed, name_ct }),
    async () => m.open(own.key, m.fromB64url(name_ct)), // The name as the body.
  ];
  for (const [i, p] of swapped.entries()) assert.equal(await opens(p()), false, `swap ${i}`);
  for (const k of ['key_wrapped', 'name_ct']) {
    const info = { ...sealed, name_ct };
    const b = m.fromB64url(info[k]);
    b[b.length - 1] ^= 1;
    assert.equal(await opens(m.openLink(link.k, { ...info, [k]: m.toB64url(b) })), false, k);
  }
});

test('two links to one file, and two files, have nothing in common', async () => {
  const own = await m.newFileKey(dataKey);
  const [a, b] = [await m.newLink(dataKey, own, ''), await m.newLink(dataKey, own, '')];
  assert.notEqual(a.link.secret, b.link.secret);
  assert.notEqual(a.link.k, b.link.k);
  const other = await m.newFileKey(dataKey);
  const c = await m.newLink(dataKey, other, '');
  assert.equal(await opens(m.openLink(a.link.k, { ...c.sealed, name_ct: await m.sealName(dataKey, 'x', other) })), false);
});

test('a name cannot hide what kind of file it is', () => {
  assert.equal(m.cleanName('photo\u202Egpj.exe'), 'photogpj.exe');
  assert.equal(m.cleanName(' a\u200B\n\tb\u00A0' + '\u2003'.repeat(200) + '.exe\0 '), 'a b .exe');
  assert.equal(m.cleanName('سند\u200Cها 👩\u200D💻.pdf'), 'سند\u200Cها 👩\u200D💻.pdf');
  assert.equal(m.shortName('short.pdf'), 'short.pdf');
  const long = m.shortName('a'.repeat(3000) + '.pdf.exe');
  assert.ok(long.length === 120 && long.endsWith('a.pdf.exe'));
});
