import { readKey, encrypt, decrypt, createMessage, readMessage } from '/openpgp.min.mjs';
import { encryptBlob, decryptBlob, b64urlEncode } from '/udk.mjs';
// Group keys (docs/design/GROUPS.md): a key shared by a group, which the server only ever holds
// wrapped to each member. Everything here runs in the browser. `dataKey` is the member's unlocked
// data private key, from whenUnlocked() in /unlock.mjs.

const b64urlDecode = s => Uint8Array.from(atob(s.replace(/-/g, '+').replace(/_/g, '/') + '=='.slice(0, (4 - (s.length % 4)) % 4)), c => c.charCodeAt(0));

async function api(path, body) {
  const r = await fetch(path, body === undefined ? {} : {
    method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body),
  });
  const j = await r.json().catch(() => ({}));
  if (!r.ok) throw new Error(j.error || 'server refused (' + r.status + ')');
  return j;
}

const newKey = () => crypto.getRandomValues(new Uint8Array(32));
const aesKey = raw => crypto.subtle.importKey('raw', raw, { name: 'AES-GCM' }, false, ['encrypt', 'decrypt']);

// A group key, encrypted to one member's public key. The server keeps the result.
async function wrapFor(armoredPublicKey, raw) {
  return await encrypt({
    message: await createMessage({ binary: raw }),
    encryptionKeys: await readKey({ armoredKey: armoredPublicKey }),
    format: 'armored',
  });
}
async function unwrap(wrapped, dataKey) {
  const { data } = await decrypt({
    message: await readMessage({ armoredMessage: wrapped }), decryptionKeys: dataKey, format: 'binary',
  });
  return new Uint8Array(data);
}

// All the versions of a group's key this member holds: version → { raw, key }.
export async function openKeys(group, dataKey) {
  const ring = new Map();
  for (const { version, wrapped } of group.keys) {
    const raw = await unwrap(wrapped, dataKey);
    ring.set(version, { raw, key: await aesKey(raw) });
  }
  return ring;
}
function current(ring, group) {
  const k = ring.get(group.key_version);
  if (!k) throw new Error('you do not hold the current key for this group');
  return k;
}

// Bytes ⇄ ciphertext under a key version. Each item stores the version that sealed it.
export const sealBytes = (ring, group, bytes) => encryptBlob(current(ring, group).key, bytes);
export async function openBytes(ring, version, ct) {
  const k = ring.get(version);
  if (!k) throw new Error('you do not hold that key version');
  return await decryptBlob(k.key, ct);
}
export const sealText = async (ring, group, text) =>
  b64urlEncode(await sealBytes(ring, group, new TextEncoder().encode(text)));
export const openText = async (ring, version, ct) =>
  new TextDecoder().decode(await openBytes(ring, version, b64urlDecode(ct)));

export const listGroups = async kind => (await api('/api/groups')).groups.filter(g => !kind || g.kind === kind);
export const groupDetail = id => api('/api/groups/' + id);
export const lookUp = handle => api('/api/groups/pubkey?handle=' + encodeURIComponent(handle));

// A new group: the key is made here, and the first wrapped copy is the creator's.
export async function createGroup(kind, name, myPublicKey) {
  const raw = newKey();
  const key = await aesKey(raw);
  const name_ct = b64urlEncode(await encryptBlob(key, new TextEncoder().encode(name)));
  const { id } = await api('/api/groups', { kind, name_ct, wrapped: await wrapFor(myPublicKey, raw) });
  return id;
}

// Add a member with every version this browser holds, so they can read the history. The caller
// should show `member.fingerprint` so people can compare it out of band (GROUPS.md §3).
export async function addMember(group, ring, member) {
  const keys = [];
  for (const [version, { raw }] of ring) keys.push({ version, wrapped: await wrapFor(member.data_pubkey, raw) });
  await api('/api/groups/' + group.id + '/members', { user_id: member.user_id, keys });
}

// Remove a member and rotate: a new key, wrapped to everyone who stays. New content uses it; the
// removed member keeps only what they already had.
export async function removeMember(group, detail, userId) {
  const raw = newKey();
  const rekey = [];
  for (const m of detail.members) {
    if (m.user_id !== userId) rekey.push({ user_id: m.user_id, wrapped: await wrapFor(m.data_pubkey, raw) });
  }
  await api('/api/groups/' + group.id + '/members/remove', { user_id: userId, rekey });
}

export const leaveGroup = id => api('/api/groups/' + id + '/leave', {});
export const deleteGroup = id => api('/api/groups/' + id + '/delete', {});
export const groupApi = api;
