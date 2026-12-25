import { decrypt, decryptKey, generateKey, readMessage, readPrivateKey } from '/openpgp.min.mjs';
import { b64urlEncode, newRecoveryPhrase, normPass } from '/udk.mjs';
// Sealed support tickets in an admin's browser (`ticket_seal.rs`, OPERATOR-BLIND.md §3). A
// ticket's key comes encrypted to each admin's mail key and to the spare key; its words are
// AES-GCM under that key, in the server's own sealed format (`n3xu5_auth::sealed`):
// 2 || iv (12) || ciphertext, with a label as associated data.
const te = new TextEncoder();
const td = new TextDecoder();
const HEAD = 'n3xu5 ticket head';
const MESSAGE = 'n3xu5 ticket message';
const bytes = s => Uint8Array.from(atob(s.replace(/-/g, '+').replace(/_/g, '/')), c => c.charCodeAt(0));

export async function ticketKey(armored, privateKey) {
  const { data } = await decrypt({ message: await readMessage({ armoredMessage: armored }), decryptionKeys: privateKey });
  const label = te.encode('n3xu5 seal aes-256-gcm v2');
  const raw = bytes(data);
  const both = new Uint8Array(label.length + raw.length);
  both.set(label); both.set(raw, label.length);
  return crypto.subtle.importKey('raw', await crypto.subtle.digest('SHA-256', both), 'AES-GCM', false, ['encrypt', 'decrypt']);
}
export async function unseal(key, sealed, label) {
  const b = bytes(sealed);
  if (b[0] !== 2) throw new Error('not sealed the way this page knows');
  return td.decode(await crypto.subtle.decrypt({ name: 'AES-GCM', iv: b.slice(1, 13), additionalData: te.encode(label) }, key, b.slice(13)));
}
export async function seal(key, words, label) {
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const ct = new Uint8Array(await crypto.subtle.encrypt({ name: 'AES-GCM', iv, additionalData: te.encode(label) }, key, te.encode(words)));
  const out = new Uint8Array(13 + ct.length);
  out[0] = 2; out.set(iv, 1); out.set(ct, 13);
  return b64urlEncode(out);
}
export const openHead = async (key, sealed) => JSON.parse(await unseal(key, sealed, HEAD));
export const openMessage = (key, sealed) => unseal(key, sealed, MESSAGE);
export const sealMessage = (key, words) => seal(key, words, MESSAGE);

// The spare key: an OpenPGP key whose private half is a file locked with twelve words.
export async function makeSpare() {
  const phrase = newRecoveryPhrase();
  // Dated yesterday: a computer whose clock runs ahead would make a key the server calls not yet valid.
  const k = await generateKey({ date: new Date(Date.now() - 86400000), type: 'ecc', curve: 'curve25519', userIDs: [{ name: 'n3xu5 tickets, spare key' }], passphrase: normPass(phrase), format: 'armored' });
  return { phrase, file: k.privateKey, pubkey: k.publicKey };
}
export async function openSpare(file, phrase) {
  let locked;
  try { locked = await readPrivateKey({ armoredKey: file }); } catch { throw new Error("that file isn't a spare key"); }
  try { return await decryptKey({ privateKey: locked, passphrase: normPass(phrase) }); }
  catch { throw new Error("those words don't open that file"); }
}
export async function readChallenge(armored, privateKey) {
  try { return (await decrypt({ message: await readMessage({ armoredMessage: armored }), decryptionKeys: privateKey })).data; }
  catch { throw new Error('that is a different spare key, not the newest one'); }
}

async function post(path, body = {}) {
  const r = await fetch(path, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
  const j = await r.json().catch(() => ({}));
  if (!r.ok) throw new Error(j.error || 'the server refused (' + r.status + ')');
  return j;
}
const byId = id => document.getElementById(id);

// Run `act`, saying what it's doing and what went wrong where the admin is looking.
async function say(where, doing, act) {
  where.className = 'hint'; where.textContent = doing;
  try { where.textContent = await act(); where.className = 'ok'; }
  catch (e) { where.textContent = e.message; where.className = 'err'; }
}
function onSpare(use) {
  byId('spare-open').addEventListener('submit', async e => {
    e.preventDefault();
    await say(byId('spare-state'), 'opening it (a few seconds)...', async () => {
      const key = await openSpare(await byId('spare-file').files[0].text(), byId('spare-phrase').value);
      byId('spare-phrase').value = '';
      return use(key);
    });
  });
}

async function ticketPage(box) {
  const state = byId('ticket-state');
  let key = null;
  const show = async privateKey => {
    const k = await ticketKey(box.dataset.key, privateKey);
    const head = await openHead(k, box.dataset.head);
    byId('ticket-subject').textContent = head.subject;
    byId('ticket-contact').textContent = head.contact ? 'contact: ' + head.contact : '';
    for (const m of box.querySelectorAll('[data-sealed]')) {
      m.textContent = await openMessage(k, m.dataset.sealed).catch(() => "[this message can't be opened]");
      m.style.whiteSpace = 'pre-wrap';
    }
    key = k;
    byId('ticket-reply').hidden = false;
    state.textContent = 'Opened in this browser.'; state.className = 'ok';
    return 'opened';
  };
  onSpare(show);
  const form = byId('ticket-reply');
  form.addEventListener('submit', async e => {
    e.preventDefault();
    const words = byId('reply').value;
    if (!words.trim()) return;
    form.elements.sealed.value = await sealMessage(key, words);
    form.submit();
  });
  if (!byId('unlock')) { state.textContent = 'Only the spare key opens this one for you.'; return; }
  const { whenUnlocked } = await import('/unlock.mjs');
  const mine = await whenUnlocked();
  if (key) return;
  try { await show(mine); }
  catch { state.textContent = "Your key doesn't open this one: it was sealed before you had one, or before you were an admin. The spare key does."; state.className = 'err'; }
}

function sparePage() {
  byId('spare-go')?.addEventListener('click', () => say(byId('spare-made'), 'making it...', async () => {
    const made = await makeSpare();
    await post('/admin/spare-key', { pubkey: made.pubkey });
    byId('spare-go').remove();
    const a = document.createElement('a');
    a.href = URL.createObjectURL(new Blob([made.file], { type: 'text/plain' }));
    a.download = 'n3xu5-tickets-spare-key.asc'; a.textContent = 'save the file';
    const words = document.createElement('code'); words.textContent = made.phrase;
    const next = document.createElement('a'); next.href = '/admin/spare-key'; next.textContent = "I've kept both: try it";
    const p = (...of) => { const x = document.createElement('p'); x.append(...of); return x; };
    byId('spare-make').append(p('1. Write down its twelve words. They are shown this once: ', words), p('2. ', a, ', somewhere else than the words.'), p('3. ', next, '.'));
    return "made. It doesn't count until you've tried it.";
  }));
  if (byId('spare-try')) onSpare(async key => {
    const { challenge } = await post('/admin/spare-key/challenge');
    await post('/admin/spare-key/try', { answer: await readChallenge(challenge, key) });
    return 'It works. New tickets and reports are sealed.';
  });
}

if (typeof document !== 'undefined') {
  const box = byId('sealed-ticket');
  if (box) ticketPage(box); else sparePage();
}
