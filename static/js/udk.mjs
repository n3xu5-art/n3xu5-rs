import { readPrivateKey, generateKey } from '/openpgp.min.mjs';
import { argon2idAsync } from '/argon2id.min.mjs';
import { WORDS } from '/eff-wordlist.mjs';

// The user data key (UDK): 32 random bytes made in this browser. It encrypts file contents
// and names (AES-GCM), and the data private key that mail is encrypted to. The server only
// ever holds it wrapped: under a passphrase, under their recovery phrase once they've saved
// one, and (for "unlock once per session") under a key that lives on their session row. This
// browser also keeps it under a key that can't leave the browser, so a member never has to
// set anything up or type anything (D-27, D-32, docs/design/KEYS.md). No PGP private key is
// ever pasted or needed.
export let udk = null;
let dataPriv = null;
let ownPublic = null;
export function clearUdk() { udk = null; dataPriv = null; ownPublic = null; }
// Whose keys these are: the SHA-256 of the member's public key, in hex. Another tab can sign in as
// somebody else, and a page that says this with what it saves can't write into their account.
export async function keysOf() {
  const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(ownPublic));
  return [...new Uint8Array(hash)].map(b => b.toString(16).padStart(2, '0')).join('');
}

// AES-GCM helpers for file bodies and names. Every ciphertext is self-describing
// as IV(12 bytes) || AES-GCM(key, plaintext) — IVs aren't secret and travel inline.
// `what` (optional) is what the thing is: sealed with it, it opens only as the same thing.
const gcm = (iv, what) => ({ name: 'AES-GCM', iv, ...(what && { additionalData: new TextEncoder().encode(what) }) });
export async function udkAesGcm() {
  return await crypto.subtle.importKey('raw', udk, { name: 'AES-GCM' }, false, ['encrypt', 'decrypt']);
}
export async function encryptBlob(key, bytes, what) {
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const ct = new Uint8Array(await crypto.subtle.encrypt(gcm(iv, what), key, bytes));
  const out = new Uint8Array(12 + ct.length);
  out.set(iv, 0); out.set(ct, 12);
  return out;
}
export async function decryptBlob(key, bytes, what) {
  return new Uint8Array(await crypto.subtle.decrypt(gcm(bytes.slice(0, 12), what), key, bytes.slice(12)));
}
export function b64urlEncode(bytes) {
  let s = '';
  const CH = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
  for (let i = 0; i < bytes.length; i += 3) {
    const a = bytes[i], b = bytes[i + 1], c = bytes[i + 2];
    s += CH[a >> 2] + CH[((a & 3) << 4) | (b >> 4)] + (i + 1 < bytes.length ? CH[((b & 15) << 2) | (c >> 6)] : '=') + (i + 2 < bytes.length ? CH[c & 63] : '=');
  }
  return s.replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}
const b64urlDecode = s => fromB64(s.replace(/-/g, '+').replace(/_/g, '/') + '=='.slice(0, (4 - (s.length % 4)) % 4));

// ── passphrases: diceware words → Argon2id → an AES-GCM key that wraps the UDK ──────────
// The passphrase never leaves the browser. A random 16-byte salt and the Argon2id
// parameters travel with the blob so the cost can be raised later. 64 MiB / t=3 is
// roughly 1.5 s on a laptop; the diceware words carry the security, not the KDF.
export const KDF_DEFAULT = { alg: 'argon2id', t: 3, m: 65536, p: 1 };
const toB64 = u8 => { let s = ''; for (let i = 0; i < u8.length; i += 8192) s += String.fromCharCode(...u8.subarray(i, i + 8192)); return btoa(s); };
const fromB64 = s => Uint8Array.from(atob(s), c => c.charCodeAt(0));
export function newPassphrase(n = 6) {
  const out = [];
  const lim = 0x100000000 - (0x100000000 % WORDS.length);   // rejection sampling: no modulo bias
  while (out.length < n) {
    const v = crypto.getRandomValues(new Uint32Array(1))[0];
    if (v < lim) out.push(WORDS[v % WORDS.length]);
  }
  return out.join('-');
}
// Twelve words (~155 bits) for the recovery phrase, which is written down and rarely typed.
export const newRecoveryPhrase = () => newPassphrase(12);
export const normPass = p => String(p).normalize('NFKC').trim().toLowerCase().replace(/[\s-]+/g, '-');
export async function passKey(passphrase, kdf) {
  const raw = await argon2idAsync(normPass(passphrase), fromB64(kdf.salt), { t: kdf.t, m: kdf.m, p: kdf.p, dkLen: 32 });
  return await crypto.subtle.importKey('raw', raw, { name: 'AES-GCM' }, false, ['encrypt', 'decrypt']);
}
const newKdf = () => ({ ...KDF_DEFAULT, salt: toB64(crypto.getRandomValues(new Uint8Array(16))) });
async function wrapUnder(phrase) {
  const kdf = newKdf();
  return { kdf, wrapped: toB64(await encryptBlob(await passKey(phrase, kdf), udk)) };
}
// The password split (docs/design/PASSWORD-SPLIT.md): one stretch of the password gives what the
// server may see and, apart from it, the key that stays here. Each is unknowable from the other.
async function splitHalf(password, kdf, label) {
  const master = await argon2idAsync(String(password).normalize('NFKC'), fromB64(kdf.salt), { t: kdf.t, m: kdf.m, p: kdf.p, dkLen: 32 });
  const base = await crypto.subtle.importKey('raw', master, 'HKDF', false, ['deriveBits']);
  return new Uint8Array(await crypto.subtle.deriveBits(
    { name: 'HKDF', hash: 'SHA-256', salt: new Uint8Array(0), info: new TextEncoder().encode(label) }, base, 256));
}
// The sign-in password as a key (D-32). Unlike a diceware phrase it's kept exactly as typed:
// folding case and separators would throw away what makes a password strong.
async function passwordKey(password, kdf) {
  if (kdf.v === 2) {
    return await crypto.subtle.importKey('raw', await splitHalf(password, kdf, 'n3xu5 unlock v1'), { name: 'AES-GCM' }, false, ['encrypt', 'decrypt']);
  }
  const raw = await argon2idAsync(String(password).normalize('NFKC'), fromB64(kdf.salt), { t: kdf.t, m: kdf.m, p: kdf.p, dkLen: 32 });
  return await crypto.subtle.importKey('raw', raw, { name: 'AES-GCM' }, false, ['encrypt', 'decrypt']);
}
// Proof of holding the UDK, which the server asks for before its wrappers can change: a
// stolen session alone can't overwrite them. SHA-256 of a fixed label and the key.
async function verifier() {
  const label = new TextEncoder().encode('n3xu5 udk verifier v1');
  const buf = new Uint8Array(label.length + udk.length);
  buf.set(label, 0); buf.set(udk, label.length);
  return toB64(new Uint8Array(await crypto.subtle.digest('SHA-256', buf)));
}
async function keyless() {
  const r = await fetch('/api/account/keyless');
  if (!r.ok) throw new Error('could not read your key settings (' + r.status + ')');
  return await r.json();
}
async function saveKeyless(body) {
  const r = await fetch('/api/account/keyless', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
  if (!r.ok) throw new Error((await r.json().catch(() => ({}))).error || 'server refused (' + r.status + ')');
}
async function openDataKey(info) {
  const armored = new TextDecoder().decode(await decryptBlob(await udkAesGcm(), fromB64(info.data_privkey_wrapped)));
  dataPriv = await readPrivateKey({ armoredKey: armored });
  ownPublic = info.data_pubkey;
  return dataPriv;
}
export const isSetUp = info => !!(info && info.udk_pass_wrapped && info.kdf);

// First-time setup, entirely in this browser: a new UDK and mail keypair, wrapped under the
// passphrase and (when there is one) the recovery phrase. Refuses if a data key already
// exists (the server would too), so it can never replace keys that encrypt existing mail
// and files.
export async function setUp(passphrase, recoveryPhrase, handle) {
  const info = await keyless();
  if (isSetUp(info) || info.data_pubkey) throw new Error('encryption is already set up for this account');
  udk = crypto.getRandomValues(new Uint8Array(32));
  const kp = await generateKey({ type: 'ecc', curve: 'curve25519', userIDs: [{ name: handle }], format: 'armored' });
  const pass = await wrapUnder(passphrase);
  const rec = recoveryPhrase ? await wrapUnder(recoveryPhrase) : null;
  await saveKeyless({
    kdf: pass.kdf, udk_pass_wrapped: pass.wrapped,
    ...(rec ? { recovery_kdf: rec.kdf, udk_recovery_wrapped: rec.wrapped } : {}),
    data_pubkey: kp.publicKey,
    data_privkey_wrapped: toB64(await encryptBlob(await udkAesGcm(), new TextEncoder().encode(kp.privateKey))),
    verifier: await verifier(),
  });
  dataPriv = await readPrivateKey({ armoredKey: kp.privateKey });
  ownPublic = kp.publicKey;
}

// Encryption with nothing to set up (D-32): the wrapping passphrase is random and thrown
// away, because the key lives on in this browser. The member's way back in from another
// device is the recovery phrase, which `hasRecovery` keeps asking them to save.
export async function setUpSilently() {
  const me = await (await fetch('/auth/session')).json();
  await setUp(newPassphrase(12), null, me.handle);
}
export const hasLogin = info => !!(info && info.udk_login_wrapped && info.login_kdf);
export const hasRecovery = info => !!(info && info.udk_recovery_wrapped && info.recovery_kdf);
export const keyInfo = keyless;

// Passphrase → UDK → the data private key (an unlocked openpgp key, for mail). Throws a
// plain 'wrong passphrase' on AES-GCM failure rather than leaking which step failed.
export async function unlockWithPassphrase(passphrase) {
  const info = await keyless();
  if (!isSetUp(info)) throw new Error('encryption is not set up yet');
  try { udk = await decryptBlob(await passKey(passphrase, info.kdf), fromB64(info.udk_pass_wrapped)); }
  catch { throw new Error('wrong passphrase'); }
  return await openDataKey(info);
}

// Whatever a new device was given: the password, a recovery phrase or a chosen passphrase.
export async function unlockWithAnything(typed) {
  const info = await keyless();
  const open = async (blob, key) => { udk = await decryptBlob(await key, fromB64(blob)); };
  const tries = [];
  if (hasLogin(info)) tries.push(() => open(info.udk_login_wrapped, passwordKey(typed, info.login_kdf)));
  if (hasRecovery(info) && normPass(typed).split('-').length === 12) tries.unshift(() => open(info.udk_recovery_wrapped, passKey(typed, info.recovery_kdf)));
  if (isSetUp(info)) tries.push(() => open(info.udk_pass_wrapped, passKey(typed, info.kdf)));
  for (const attempt of tries) {
    try { await attempt(); return await openDataKey(info); } catch { udk = null; }
  }
  throw new Error(hasLogin(info) && info.login_stale
    ? 'That didn\'t open your keys. You\'ve changed your password since they were set up here: try the old one, or your recovery phrase.'
    : 'That didn\'t open your keys. Try again, or use your recovery phrase.');
}

// Let the sign-in password open the UDK from a new device. The server checks the password
// against the account, stores the wrapper, and doesn't keep the password.
async function postLoginWrapper(body) {
  const r = await fetch('/api/account/login-wrapper', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ ...body, verifier: await verifier() }) });
  if (!r.ok) throw new Error((await r.json().catch(() => ({}))).error || 'server refused (' + r.status + ')');
}
export async function addPassword(password) {
  if (!udk) throw new Error('unlock first');
  const info = await keyless();
  const kdf = info.auth_salt ? { ...KDF_DEFAULT, salt: info.auth_salt, v: 2 } : newKdf();
  const wrapped = toB64(await encryptBlob(await passwordKey(password, kdf), udk));
  const proof = info.auth_salt
    ? 'n3xu5-auth-v1:' + [...await splitHalf(password, kdf, 'n3xu5 auth v1')].map(b => b.toString(16).padStart(2, '0')).join('')
    : password;
  await postLoginWrapper({ password: proof, kdf, udk_login_wrapped: wrapped });
}
export async function removePassword() {
  if (!udk) throw new Error('unlock first');
  await postLoginWrapper({ remove: true });
}

// The recovery phrase, used to open this account on a new device.
export async function unlockWithRecovery(recoveryPhrase) {
  const info = await keyless();
  if (!hasRecovery(info)) throw new Error('no recovery phrase was saved for this account');
  try { udk = await decryptBlob(await passKey(recoveryPhrase, info.recovery_kdf), fromB64(info.udk_recovery_wrapped)); }
  catch { throw new Error('that recovery phrase does not match'); }
  return await openDataKey(info);
}

// Forgot the passphrase: the recovery phrase opens the UDK, then a new passphrase replaces
// the old wrapper. Files and mail stay readable; the recovery phrase stays the same.
export async function recover(recoveryPhrase, newPass) {
  const info = await keyless();
  if (!info.udk_recovery_wrapped || !info.recovery_kdf) throw new Error('no recovery phrase was set up for this account');
  try { udk = await decryptBlob(await passKey(recoveryPhrase, info.recovery_kdf), fromB64(info.udk_recovery_wrapped)); }
  catch { throw new Error('that recovery phrase does not match'); }
  await changePassphrase(newPass, info);
}

// A new passphrase for an unlocked UDK. Nothing else changes.
export async function changePassphrase(newPass, info) {
  if (!udk) throw new Error('unlock first');
  info = info || await keyless();
  const pass = await wrapUnder(newPass);
  await saveKeyless({ kdf: pass.kdf, udk_pass_wrapped: pass.wrapped, data_pubkey: info.data_pubkey,
    data_privkey_wrapped: info.data_privkey_wrapped, verifier: await verifier() });
  await openDataKey(info);
}

// A new recovery phrase for an unlocked UDK (the old one stops working).
export async function changeRecovery(newRecovery) {
  if (!udk) throw new Error('unlock first');
  const info = await keyless();
  const pass = { kdf: info.kdf, wrapped: info.udk_pass_wrapped };
  const rec = await wrapUnder(newRecovery);
  await saveKeyless({ kdf: pass.kdf, udk_pass_wrapped: pass.wrapped, recovery_kdf: rec.kdf, udk_recovery_wrapped: rec.wrapped,
    data_pubkey: info.data_pubkey, data_privkey_wrapped: info.data_privkey_wrapped, verifier: await verifier() });
}

// ── keys kept on this device (D-32) ──────────────────────────────────────────────────────
// The UDK, encrypted under an AES key the browser made and will never export, both held in
// IndexedDB. Signing out leaves them in place: without a session there's no ciphertext to
// open, and signing back in on this device asks for nothing. Page scripts can use the key but
// can't copy it out. Per account, so two people sharing a browser don't collide.
const DEVICE_DB = 'n3xu5-keys', DEVICE_STORE = 'device';
function deviceDb() {
  return new Promise((ok, no) => {
    const r = indexedDB.open(DEVICE_DB, 1);
    r.onupgradeneeded = () => r.result.createObjectStore(DEVICE_STORE);
    r.onsuccess = () => ok(r.result);
    r.onerror = () => no(r.error);
  });
}
async function deviceDo(mode, act) {
  const db = await deviceDb();
  try {
    return await new Promise((ok, no) => {
      const tx = db.transaction(DEVICE_STORE, mode);
      const r = act(tx.objectStore(DEVICE_STORE));
      tx.oncomplete = () => ok(r && r.result);
      tx.onerror = () => no(tx.error);
      tx.onabort = () => no(tx.error);
    });
  } finally { db.close(); }
}
async function deviceSlot(info) {
  const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(info.data_pubkey));
  return b64urlEncode(new Uint8Array(hash).slice(0, 12));
}
// Whether this browser can keep a key at all (a private window often can't, for good).
export async function deviceAvailable() {
  try {
    const key = await crypto.subtle.generateKey({ name: 'AES-GCM', length: 256 }, false, ['encrypt', 'decrypt']);
    await deviceDo('readwrite', s => s.put(key, 'probe'));
    await deviceDo('readwrite', s => s.delete('probe'));
    return true;
  } catch { return false; }
}
export async function rememberDevice() {
  if (!udk) return;
  const info = await keyless();
  const key = await crypto.subtle.generateKey({ name: 'AES-GCM', length: 256 }, false, ['encrypt', 'decrypt']);
  const blob = await encryptBlob(key, udk);
  const slot = await deviceSlot(info);
  await deviceDo('readwrite', s => s.put({ key, blob }, slot));
}
// Open the keys this device holds, if it holds any. Returns the data private key, or null.
export async function restoreDevice() {
  try {
    const info = await keyless();
    if (!isSetUp(info)) return null;
    const slot = await deviceSlot(info);
    const entry = await deviceDo('readonly', s => s.get(slot));
    if (!entry) return null;
    udk = await decryptBlob(entry.key, entry.blob);
    return await openDataKey(info);
  } catch { clearUdk(); return null; }
}
// "Remove keys from this browser": for a shared computer. Only sensible with a recovery phrase.
export async function forgetDevice() {
  const info = await keyless();
  const slot = await deviceSlot(info);
  await deviceDo('readwrite', s => s.delete(slot));
  await lock();
}

// ── a recovery phrase as a file ──────────────────────────────────────────────────────────
export function saveRecoveryFile(phrase) {
  const text = 'n3xu5 recovery phrase (' + location.host + ')\n\n' + phrase +
    '\n\nThis opens your encrypted files and mail on a new device, or if this browser loses them.\n' +
    'Keep it offline. Anyone with it and your account can read your data.\n';
  const url = URL.createObjectURL(new Blob([text], { type: 'text/plain' }));
  const a = document.createElement('a');
  a.href = url; a.download = 'n3xu5-recovery.txt'; a.click();
  setTimeout(() => URL.revokeObjectURL(url), 60000);
}

// ── unlock once per session (Proton's "persisted session") ───────────────────────────────
// The browser keeps the UDK encrypted under a key the server holds on this session's row.
// Neither half opens it alone; signing out (or "lock now") deletes the server half.
const SLOT = 'n3xu5-udk';
function store(stay) {
  try { return stay ? localStorage : sessionStorage; } catch { return null; }
}
async function sessionKey() {
  const r = await fetch('/api/account/session-key', { cache: 'no-store' });
  const j = r.ok ? await r.json() : {};
  if (!j.key) throw new Error('no session key');
  return await crypto.subtle.importKey('raw', b64urlDecode(j.key), { name: 'AES-GCM' }, false, ['encrypt', 'decrypt']);
}
// Keep this unlock for the session: in this tab (sessionStorage), or on this device until
// sign-out (localStorage) when the member chose "stay unlocked on this device".
export async function remember(stay) {
  if (!udk) return;
  const blob = toB64(await encryptBlob(await sessionKey(), udk));
  for (const s of [store(false), store(true)]) { try { s && s.removeItem(SLOT); } catch {} }
  try { store(stay).setItem(SLOT, blob); } catch {}
}
// Restore a remembered unlock. Returns the data private key, or null (nothing kept, the
// session changed, or it was locked) without prompting.
export async function restore() {
  let blob = null;
  for (const s of [store(false), store(true)]) { try { blob = blob || (s && s.getItem(SLOT)); } catch {} }
  if (!blob) return null;
  let key, info;
  try { key = await sessionKey(); info = await keyless(); } catch (e) {
    // No answer, as when the person leaves the page now: what is kept here is still good.
    if (e.name === 'TypeError' || e.name === 'AbortError') return null;
  }
  try {
    udk = await decryptBlob(key, fromB64(blob));
    return await openDataKey(info);
  } catch {
    clearUdk();
    for (const s of [store(false), store(true)]) { try { s && s.removeItem(SLOT); } catch {} }
    return null;
  }
}
// "Lock now": drop the key here, and the server half so no other tab or device copy opens.
export async function lock() {
  clearUdk();
  for (const s of [store(false), store(true)]) { try { s && s.removeItem(SLOT); } catch {} }
  await fetch('/api/account/session-key/forget', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: '{}' });
}
