import { readPrivateKey, decryptKey, decrypt, readMessage, encrypt, createMessage, readKey, generateKey } from '/openpgp.min.mjs';
import { argon2idAsync } from '/argon2id.min.mjs';
import { WORDS } from '/eff-wordlist.mjs';

export let udk = null;
export function clearUdk() { udk = null; }
export async function loadPrivateKey(armored, passphrase) {
  const k = await readPrivateKey({ armoredKey: armored });
  // Keys are stored passphrase-protected; a pasted key may already be unlocked
  // (gpg-exported without a passphrase). decryptKey() throws "already decrypted"
  // when called with a passphrase on an unlocked key, so guard first.
  return k.isDecrypted() ? k : await decryptKey({ privateKey: k, passphrase: passphrase || '' });
}
async function wrapUdk(pub) {
  return await encrypt({ message: await createMessage({ binary: udk }), encryptionKeys: pub, format: 'armored' });
}
async function unwrapUdk(armoredBlob, privKey) {
  const { data } = await decrypt({ message: await readMessage({ armoredMessage: armoredBlob }), decryptionKeys: privKey, format: 'binary' });
  return new Uint8Array(data);
}
async function saveUdk(blob) {
  const r = await fetch('/api/account/udk', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ udk_wrapped: blob }) });
  if (!r.ok) throw new Error('server refused the wrapped data key');
}
// Unlock the UDK for this session, creating it on first use. 'me' is the
// /auth/session payload, used only for the member's own public key when wrapping.
// Throws {rotation:true} when the blob can't be opened by the loaded key — the
// normal cause is a key rotation whose re-wrap hasn't happened yet.
export async function ensureUdk(privKey, me) {
  if (udk) return true;
  const info = await (await fetch('/api/account/udk')).json();
  if (info.udk_wrapped) {
    try { udk = await unwrapUdk(info.udk_wrapped, privKey); return true; }
    catch (e) { const err = new Error('data key could not be unlocked with the loaded key'); err.rotation = true; throw err; }
  }
  if (!me || !me.pgp_pubkey) throw new Error('no public key on file to wrap a user data key to');
  udk = crypto.getRandomValues(new Uint8Array(32));
  const pub = await readKey({ armoredKey: me.pgp_pubkey });
  await saveUdk(await wrapUdk(pub));
  return true;
}
// Re-wrap the stored UDK to the CURRENT on-file public key, using a private key
// that can still open the old blob (i.e. the previous key after a rotation).
// This is the operation that keeps previously-encrypted data readable across
// key rotation — the UDK never changes, only its wrapper does.
export async function rewrapUdk(oldPrivKey) {
  const info = await (await fetch('/api/account/udk')).json();
  if (!info.udk_wrapped) return { ok: true, rewrapped: false };
  udk = await unwrapUdk(info.udk_wrapped, oldPrivKey);
  const me = await (await fetch('/auth/session')).json();
  if (!me.pgp_pubkey) throw new Error('no public key on file to wrap to');
  const pub = await readKey({ armoredKey: me.pgp_pubkey });
  await saveUdk(await wrapUdk(pub));
  return { ok: true, rewrapped: true };
}
// AES-GCM helpers for file bodies and names. Every ciphertext is self-describing
// as IV(12 bytes) || AES-GCM(key, plaintext) — IVs aren't secret and travel inline.
export async function udkAesGcm() {
  return await crypto.subtle.importKey('raw', udk, { name: 'AES-GCM' }, false, ['encrypt', 'decrypt']);
}
export async function encryptBlob(key, bytes) {
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const ct = new Uint8Array(await crypto.subtle.encrypt({ name: 'AES-GCM', iv }, key, bytes));
  const out = new Uint8Array(12 + ct.length);
  out.set(iv, 0); out.set(ct, 12);
  return out;
}
export async function decryptBlob(key, bytes) {
  return new Uint8Array(await crypto.subtle.decrypt({ name: 'AES-GCM', iv: bytes.slice(0, 12) }, key, bytes.slice(12)));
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
// ── keyless unlock: diceware passphrase → Argon2id → wraps the UDK ───────────
// The passphrase never leaves the browser. A random 16-byte salt and the Argon2id
// parameters travel with the blob so the cost can be raised later. 64 MiB / t=3 is
// roughly 1.5 s on a laptop; the diceware passphrase carries the security, not the KDF.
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
export const normPass = p => String(p).normalize('NFKC').trim().toLowerCase().replace(/[\s-]+/g, '-');
export async function passKey(passphrase, kdf) {
  const raw = await argon2idAsync(normPass(passphrase), fromB64(kdf.salt), { t: kdf.t, m: kdf.m, p: kdf.p, dkLen: 32 });
  return await crypto.subtle.importKey('raw', raw, { name: 'AES-GCM' }, false, ['encrypt', 'decrypt']);
}
// Set up passphrase unlock. The PGP key is needed ONCE, to open (or create) the UDK;
// after this the member never has to paste it to read new mail or chat. If a data key
// already exists it is kept (so mail already encrypted to it stays readable) and only
// the passphrase wrapper is replaced — that is also the "forgot my passphrase" recovery.
export async function enrollKeyless(pgpPrivKey, passphrase, me) {
  await ensureUdk(pgpPrivKey, me);
  const kdf = { ...KDF_DEFAULT, salt: toB64(crypto.getRandomValues(new Uint8Array(16))) };
  const wrapped = toB64(await encryptBlob(await passKey(passphrase, kdf), udk));
  const info = await (await fetch('/api/account/keyless')).json();
  let dataPub = info.data_pubkey, dataPriv = info.data_privkey_wrapped;
  if (!dataPub || !dataPriv) {
    const kp = await generateKey({ type: 'ecc', curve: 'curve25519', userIDs: [{ name: me.handle }], format: 'armored' });
    dataPub = kp.publicKey;
    dataPriv = toB64(await encryptBlob(await udkAesGcm(), new TextEncoder().encode(kp.privateKey)));
  }
  const r = await fetch('/api/account/keyless', { method: 'POST', headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ kdf, udk_pass_wrapped: wrapped, data_pubkey: dataPub, data_privkey_wrapped: dataPriv }) });
  if (!r.ok) throw new Error((await r.json().catch(() => ({}))).error || 'server refused (' + r.status + ')');
}
// Passphrase → UDK → data private key (returned as an unlocked openpgp key). Throws a
// plain 'wrong passphrase' on AES-GCM failure rather than leaking which step failed.
export async function unlockWithPassphrase(passphrase) {
  const info = await (await fetch('/api/account/keyless')).json();
  if (!info.udk_pass_wrapped || !info.kdf) throw new Error('passphrase unlock is not set up yet');
  try { udk = await decryptBlob(await passKey(passphrase, info.kdf), fromB64(info.udk_pass_wrapped)); }
  catch { throw new Error('wrong passphrase'); }
  const armored = new TextDecoder().decode(await decryptBlob(await udkAesGcm(), fromB64(info.data_privkey_wrapped)));
  return await readPrivateKey({ armoredKey: armored });
}
export async function decryptText(armored, privKey) {
  return (await decrypt({ message: await readMessage({ armoredMessage: armored }), decryptionKeys: privKey, format: 'utf8' })).data;
}
