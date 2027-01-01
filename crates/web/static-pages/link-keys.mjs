// The keys of files and of the links to them (docs/design/SHARING.md §4.3). Drive, the files page and the page
// of a link use this. It loads nothing else, because a person who opens a link has no account.
//
// A file with a link has a key of its own, which seals its name and its body. The member's data key seals that
// key (`key_ct`). A link has a secret, which finds it at the server, and a key, which seals the file's key
// (`key_wrapped`). The link's key is in the fragment of the address, and a browser does not send a fragment.
//
// A seal is IV (12 bytes) || AES-GCM. Each kind of thing has its own label, so that the server cannot give one
// as another. The body of a file has no label, as in Drive.
const FILE_KEY = 'n3xu5 file key v1';
const FILE_NAME = 'n3xu5 file name v1';
const LINK = 'n3xu5 link v1';
const OWN_LINK = 'n3xu5 own link v1';

const utf8 = (s) => new TextEncoder().encode(s);
const text = (b) => new TextDecoder().decode(b);
const random = (n) => crypto.getRandomValues(new Uint8Array(n));
const aes = (raw) => crypto.subtle.importKey('raw', raw, { name: 'AES-GCM' }, false, ['encrypt', 'decrypt']);
const gcm = (iv, label) => ({ name: 'AES-GCM', iv, ...(label && { additionalData: utf8(label) }) });

export const toB64url = (bytes) => btoa(String.fromCharCode(...bytes)).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
export const fromB64url = (s) => Uint8Array.from(atob(s.replace(/-/g, '+').replace(/_/g, '/')), (c) => c.charCodeAt(0));

export async function seal(key, bytes, label) {
  const iv = random(12);
  const body = new Uint8Array(await crypto.subtle.encrypt(gcm(iv, label), key, bytes));
  const out = new Uint8Array(12 + body.length);
  out.set(iv);
  out.set(body, 12);
  return out;
}
export const open = async (key, sealed, label) =>
  new Uint8Array(await crypto.subtle.decrypt(gcm(sealed.subarray(0, 12), label), key, sealed.subarray(12)));

// ── a file's own key ────────────────────────────────────────────────────────────────────

/** A new key for a file: `key` seals, `raw` goes into links, and `key_ct` is for the server. */
export async function newFileKey(dataKey) {
  const raw = random(32);
  return { raw, key: await aes(raw), key_ct: toB64url(await seal(dataKey, raw, FILE_KEY)) };
}
export async function openFileKey(dataKey, key_ct) {
  const raw = await open(dataKey, fromB64url(key_ct), FILE_KEY);
  return { raw, key: await aes(raw), key_ct };
}
/** What opens the body of `file`, a row of the server's list. */
export const bodyKey = async (dataKey, file) => (file.key_ct ? (await openFileKey(dataKey, file.key_ct)).key : dataKey);

/** `own`: the file's own key, or nothing if the data key seals it. */
export const sealName = async (dataKey, name, own) =>
  toB64url(await (own ? seal(own.key, utf8(name), FILE_NAME) : seal(dataKey, utf8(name))));
export async function openName(dataKey, file) {
  const sealed = fromB64url(file.name_ct);
  return text(await (file.key_ct
    ? open(await bodyKey(dataKey, file), sealed, FILE_NAME)
    : open(dataKey, sealed)));
}

/** A file name as it is safe to show: nothing that hides, or turns around, what kind of file it is. */
export const cleanName = (name) => name
  .replace(/\s+/gu, ' ')
  .replace(/[\p{Cc}\u00AD\u061C\u200B\u200E\u200F\u202A-\u202E\u2060-\u206F\uFEFF]/gu, '').trim();
/** The same for one line of a page: a long name keeps its end, which says what kind of file it is. */
export const shortName = (name) => (name.length > 120 ? name.slice(0, 80) + ' … ' + name.slice(-37) : name);

// ── links ───────────────────────────────────────────────────────────────────────────────

const BASE32 = 'abcdefghijklmnopqrstuvwxyz234567';
function base32(bytes) {
  let [out, acc, bits] = ['', 0, 0];
  for (const b of bytes) {
    acc = (acc << 8) | b;
    for (bits += 8; bits >= 5;) out += BASE32[(acc >> (bits -= 5)) & 31];
    acc &= (1 << bits) - 1;
  }
  return bits ? out + BASE32[(acc << (5 - bits)) & 31] : out;
}

export const address = ({ secret, k }) => location.origin + '/s/' + secret + '#k=' + k;

/** A new link to the file that `own` opens. `label` says whom it is for: only the member can read it. */
export async function newLink(dataKey, own, label) {
  const [secret, raw] = [base32(random(16)), random(32)];
  const link = { secret, k: toB64url(raw), label };
  const hash = new Uint8Array(await crypto.subtle.digest('SHA-256', utf8(secret)));
  return {
    link,
    sealed: {
      secret_hash: [...hash].map((b) => b.toString(16).padStart(2, '0')).join(''),
      key_wrapped: toB64url(await seal(await aes(raw), own.raw, LINK)),
      owner_ct: toB64url(await seal(dataKey, utf8(JSON.stringify(link)), OWN_LINK)),
      key_ct: own.key_ct,
    },
  };
}
/** The member's own copy of a link that they made. */
export const openOwnLink = async (dataKey, owner_ct) => JSON.parse(text(await open(dataKey, fromB64url(owner_ct), OWN_LINK)));

/** For a person with the link: the name of the file, and what opens its body. `k` is from the fragment. */
export async function openLink(k, info) {
  const key = await aes(await open(await aes(fromB64url(k)), fromB64url(info.key_wrapped), LINK));
  return { key, name: text(await open(key, fromB64url(info.name_ct), FILE_NAME)) };
}
