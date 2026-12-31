import { b64urlEncode, decryptBlob, encryptBlob } from '/udk.mjs';
// A member's podcast lists, sealed in this browser (`apps/podcast_lists.rs`, PODCASTS.md §6). The
// format is public: docs/formats/podcast-lists.
const PAD = 4096;
const UNDER_KEY = ['library', 'favorites', 'places', 'heard'];
const bytes = s => Uint8Array.from(atob(s.replace(/-/g, '+').replace(/_/g, '/')), c => c.charCodeAt(0));
// What the seal says about itself, so that one record doesn't open as another.
const label = name => `n3xu5 podcasts-${name} v1`;

export async function sealRecord(key, name, record) {
  const json = new TextEncoder().encode(JSON.stringify(record));
  const padded = new Uint8Array(Math.ceil(json.length / PAD) * PAD).fill(32);
  padded.set(json);
  return b64urlEncode(await encryptBlob(key, padded, label(name)));
}
export async function openRecord(key, name, body) {
  const open = await decryptBlob(key, bytes(body), label(name)).catch(() => { throw new Error('your podcast lists won\'t open with your key'); });
  return JSON.parse(new TextDecoder().decode(open));
}
const useKey = raw => crypto.subtle.importKey('raw', raw, 'AES-GCM', false, ['encrypt', 'decrypt']);
// A copy of /udk.mjs from before it knew labels would leave them out, and say nothing.
if (encryptBlob.length < 3 || decryptBlob.length < 3) throw new Error('this page is older than its parts: load it again');

// ── changes ──────────────────────────────────────────────────────────────────────────────
// A change is a small step, so that it can be done again on what another device saved meanwhile.
// `in` names a list or a map of the record; what a step doesn't know, it leaves as it is.
const idOf = x => (typeof x === 'string' ? x : x?.id);
const at = (all, id) => all.findIndex(x => idOf(x) === id);
const STEPS = {
  // Nothing if it is there already. Past `max`, the ones at the other end go.
  add(all = [], { item, first, max = Infinity }) {
    if (at(all, idOf(item)) >= 0) return all;
    return first ? [item, ...all].slice(0, max) : [...all, item].slice(-max);
  },
  // Only the `fields` that it names. Nothing if the item is gone.
  edit: (all = [], { id, fields }) => all.map(x => (idOf(x) === id && typeof x === 'object' ? { ...x, ...fields } : x)),
  // The same, but a number only grows.
  most: (all = [], { id, fields }) => all.map(x => (idOf(x) === id && typeof x === 'object' ? { ...x, ...Object.fromEntries(Object.entries(fields).map(([f, n]) => [f, Math.max(n, x[f] ?? 0)])) } : x)),
  drop: (all = [], { id }) => all.filter(x => idOf(x) !== id),
  // Before the item `before`, or to the end if that one is gone.
  move(all = [], { id, before }) {
    const it = all[at(all, id)];
    if (!it || id === before) return all;
    const rest = all.filter(x => x !== it);
    const to = at(rest, before);
    return to < 0 ? [...rest, it] : rest.toSpliced(to, 0, it);
  },
  // A value in a map; `null` takes it out.
  set(all = {}, { id, value }) {
    const { [id]: _, ...rest } = all;
    return value === null ? rest : { ...rest, [id]: value };
  },
};
export const change = (record, steps) => steps.reduce((r, s) => ({ ...r, [s.in]: STEPS[s.do](r[s.in], s) }), record);

// ── the member's records ─────────────────────────────────────────────────────────────────
// `whose`: `keysOf()` of the data key that seals.
export const server = whose => async (path, body) => {
  const headers = { 'X-Keys-Of': whose, ...(body && { 'Content-Type': 'application/json' }) };
  const r = await fetch('/api/podcasts/records' + path, { headers, cache: 'no-store', ...(body && { method: 'PUT', body: JSON.stringify(body) }) });
  // An answer that breaks off in the middle is an error too, whatever it began with.
  const j = await r.json().catch(() => { if (r.ok) throw new Error('the answer of the server broke off: try again'); return {}; });
  if (r.ok) return j;
  throw Object.assign(new Error(j.error || 'the server refused (' + r.status + ')'), { status: r.status });
};

export class Lists {
  #data; #ask; #key = null; #no = 0;
  // What the server had when we last looked: `{ version, record }`. It never leaves this class.
  #known = new Map();
  #seen = new Set();
  #last = Promise.resolve();
  // `data`: the member's data key. `ask`: `server(await keysOf())`.
  constructor(data, ask) { this.#data = data; this.#ask = ask; }

  // One at a time, in the order asked. One that fails stops none after it.
  #next(act) {
    const done = this.#last.then(act);
    this.#last = done.catch(() => {});
    return done;
  }
  // Again from the start while other devices change the lists between our reading and our saving.
  // After any other error too, the next one reads everything again: who knows what was saved.
  async #again(act) {
    for (let tries = 1; ; tries++) {
      try { return await act(); } catch (e) {
        this.#known.clear();
        this.#key = null;
        if (e.status !== 409 || tries > 12) throw e;
      }
      await new Promise(ok => setTimeout(ok, Math.random() * 40 * tries));
    }
  }

  async #fetch(name) {
    const got = await this.#ask('/' + name);
    // It was here before. We never put an empty list in the place of one that is only missing.
    if (got.body === null && this.#seen.has(name)) throw new Error('the server says that your podcast lists are gone: nothing was changed. Open the page again');
    if (got.body !== null) this.#seen.add(name);
    return got;
  }
  // `record` on the error: which one won't open, for `startAgain`.
  async #open(name, got) {
    try { return await openRecord(UNDER_KEY.includes(name) ? this.#key : this.#data, name, got.body); }
    catch (e) { throw Object.assign(e, { record: name }); }
  }
  async #readKey() {
    const got = await this.#fetch('key');
    if (got.body === null) return;
    const { key, no } = await this.#open('key', got);
    // An old one in a new place, or a server that gives back old records.
    const old = 'your podcast key is not the newest one: nothing was changed';
    if (no !== got.key_no) throw Object.assign(new Error(old), { record: 'key' });
    if (no < this.#no) throw new Error(old);
    this.#key = await useKey(bytes(key));
    this.#no = no;
    this.#known.set('key', { version: got.version });
  }
  async #read(name) {
    if (this.#known.has(name)) return this.#known.get(name);
    const got = await this.#fetch(name);
    // Another device changed the key after we read it.
    if (got.body !== null && UNDER_KEY.includes(name) && got.key_no !== this.#no) throw Object.assign(new Error('the podcast key changed'), { status: 409 });
    const now = { version: got.version, record: got.body === null ? {} : await this.#open(name, got) };
    this.#known.set(name, now);
    return now;
  }
  // `records`: the new content by name. All are saved, or none. `key`: the new podcast key, if
  // they come with one.
  async #save(records, key = this.#key) {
    const names = Object.keys(records);
    const sealed = await Promise.all(names.map(async name => ({
      name,
      was: this.#known.get(name)?.version ?? null,
      body: await sealRecord(UNDER_KEY.includes(name) ? key : this.#data, name, records[name]),
    })));
    const got = await this.#ask('', { key_no: this.#no, records: sealed });
    this.#key = key;
    this.#no = got.key_no;
    for (const name of names) {
      this.#seen.add(name);
      this.#known.set(name, { version: got.versions[name], record: records[name] });
    }
  }
  // `records`: all that the old key sealed.
  async #newKey(records) {
    const raw = crypto.getRandomValues(new Uint8Array(32));
    await this.#save({ ...records, key: { key: b64urlEncode(raw), no: this.#no + 1 } }, await useKey(raw));
  }
  async #ready() {
    if (!this.#key) await this.#readKey();
    if (!this.#key) await this.#newKey({});
  }

  // The newest content of a record: `{}` if there is none yet.
  read(name) {
    return this.#next(() => this.#again(async () => {
      await this.#ready();
      this.#known.delete(name);
      return structuredClone((await this.#read(name)).record);
    }));
  }
  // `{ library: [step, …], heard: [step, …] }`: does the steps and saves the records together.
  // Gives their new content. If it fails, nothing of it was kept here: the caller still has the
  // steps, and can ask again. All steps can be done twice.
  change(steps) {
    const mine = structuredClone(steps);
    return this.#next(() => this.#again(async () => {
      await this.#ready();
      const next = {};
      for (const name of Object.keys(mine)) next[name] = change((await this.#read(name)).record, mine[name]);
      await this.#save(next);
      return structuredClone(next);
    }));
  }
  // For "Disconnect" (§11): whoever has the old key opens nothing that is saved from now on.
  changeKey() {
    return this.#next(() => this.#again(async () => {
      this.#known.clear();
      await this.#readKey();
      await this.#ready();
      const records = {};
      for (const name of UNDER_KEY) {
        const { version, record } = await this.#read(name);
        if (version !== null) records[name] = record;
      }
      await this.#newKey(records);
    }));
  }
  // Put an empty record in the place of one that doesn't open (`error.record`), once the member said
  // yes to losing it. If the key is the one, that is all that it sealed. One that opens stays.
  startAgain(name) {
    return this.#next(() => this.#again(async () => {
      this.#known.clear();
      const got = await this.#fetch(name);
      if (got.body === null) return;
      if (name !== 'key') {
        await this.#ready();
        const opens = await this.#open(name, got).then(() => true, () => false);
        this.#known.set(name, { version: got.version });
        if (!opens) await this.#save({ [name]: {} });
        return;
      }
      if (await this.#readKey().then(() => true, e => { if (e.record) return false; throw e; })) return;
      this.#known.set('key', { version: got.version });
      this.#no = got.key_no;
      const records = {};
      for (const n of UNDER_KEY) {
        const { body, version } = await this.#fetch(n);
        if (body === null) continue;
        records[n] = {};
        this.#known.set(n, { version });
      }
      await this.#newKey(records);
    }));
  }
}
