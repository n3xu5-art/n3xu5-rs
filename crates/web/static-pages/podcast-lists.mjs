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

// ── changes ──────────────────────────────────────────────────────────────────────────────
// A change is a small step, so that it can be done again on what another device saved meanwhile.
// `in` names a list or a map of the record; what a step doesn't know, it leaves as it is.
const idOf = x => (typeof x === 'string' ? x : x.id);
const STEPS = {
  // Add an item, or replace the one with its id where it stands. Past `max`, the last ones go.
  put(all = [], { item, first, max }) {
    const at = all.findIndex(x => idOf(x) === idOf(item));
    const next = at >= 0 ? all.with(at, item) : first ? [item, ...all] : [...all, item];
    return max ? next.slice(0, max) : next;
  },
  drop: (all = [], { id }) => all.filter(x => idOf(x) !== id),
  // Before the item `before`, or to the end if that one is gone.
  move(all = [], { id, before }) {
    const it = all.find(x => idOf(x) === id);
    if (!it || id === before) return all;
    const rest = all.filter(x => x !== it);
    const at = rest.findIndex(x => idOf(x) === before);
    return at < 0 ? [...rest, it] : rest.toSpliced(at, 0, it);
  },
  // A value in a map; `null` takes it out.
  set(all = {}, { id, value }) {
    const { [id]: _, ...rest } = all;
    return value === null ? rest : { ...rest, [id]: value };
  },
};
export const change = (record, steps) => steps.reduce((r, s) => ({ ...r, [s.in]: STEPS[s.do](r[s.in], s) }), record);

// ── the member's records ─────────────────────────────────────────────────────────────────
async function server(path, body) {
  const r = await fetch('/api/podcasts/records' + path, body && { method: 'PUT', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
  const j = await r.json().catch(() => ({}));
  if (r.ok) return j;
  throw Object.assign(new Error(j.error || 'the server refused (' + r.status + ')'), { status: r.status });
}

export class Lists {
  #data; #ask; #key = null; #no = 0;
  #known = new Map();
  #seen = new Set();
  #last = Promise.resolve();
  // `data`: the member's data key.
  constructor(data, ask = server) { this.#data = data; this.#ask = ask; }

  // One at a time, in the order asked. One that fails stops none after it.
  #next(act) {
    const done = this.#last.then(act);
    this.#last = done.catch(() => {});
    return done;
  }
  // Again from the start while other devices change the lists between our reading and our saving.
  async #again(act) {
    for (let left = 8; ; left--) {
      try { return await act(); } catch (e) { if (e.status !== 409 || !left) throw e; }
      this.#known.clear();
      await this.#readKey();
      await new Promise(ok => setTimeout(ok, Math.random() * 50));
    }
  }

  async #fetch(name) {
    const got = await this.#ask('/' + name);
    // It was here before. We never put an empty list in the place of one that is only missing.
    if (got.body === null && this.#seen.has(name)) throw new Error('the server says that your podcast lists are gone: nothing was changed. Open the page again');
    if (got.body !== null) this.#seen.add(name);
    return got;
  }
  async #readKey() {
    const got = await this.#fetch('key');
    if (got.body === null) return;
    const { key, no } = await openRecord(this.#data, 'key', got.body);
    // An old one can only come from a server that gives back old records.
    if (no !== got.key_no || no < this.#no) throw new Error('your podcast key is not the newest one: nothing was changed');
    this.#key = await useKey(bytes(key));
    this.#no = no;
    this.#known.set('key', { version: got.version });
  }
  #keyFor(name) { return UNDER_KEY.includes(name) ? this.#key : this.#data; }

  async #read(name) {
    if (this.#known.has(name)) return this.#known.get(name);
    const got = await this.#fetch(name);
    // Another device changed the key after we read it.
    if (got.body !== null && UNDER_KEY.includes(name) && got.key_no !== this.#no) throw Object.assign(new Error('the podcast key changed'), { status: 409 });
    const now = { version: got.version, record: got.body === null ? {} : await openRecord(this.#keyFor(name), name, got.body) };
    this.#known.set(name, now);
    return now;
  }
  // `records`: the new content by name. All are saved, or none.
  async #save(records, key = null) {
    const names = Object.keys(records);
    const sealed = await Promise.all(names.map(async name => ({
      name,
      was: this.#known.get(name)?.version ?? null,
      body: await sealRecord(UNDER_KEY.includes(name) && key || this.#keyFor(name), name, records[name]),
    })));
    const got = await this.#ask('', { key_no: this.#no, records: sealed });
    if (key) { this.#key = key; this.#no = got.key_no; }
    for (const name of names) {
      this.#seen.add(name);
      this.#known.set(name, { version: got.versions[name], record: records[name] });
    }
  }
  // A new key, with all records that the old one sealed.
  async #newKey() {
    const records = {};
    for (const name of UNDER_KEY) {
      const { version, record } = await this.#read(name);
      if (version !== null) records[name] = record;
    }
    const raw = crypto.getRandomValues(new Uint8Array(32));
    await this.#save({ ...records, key: { key: b64urlEncode(raw), no: this.#no + 1 } }, await useKey(raw));
  }
  async #ready() {
    if (!this.#key) await this.#readKey();
    if (!this.#key) await this.#newKey();
  }

  // The newest content of a record: `{}` if there is none yet.
  read(name) {
    return this.#next(() => this.#again(async () => {
      await this.#ready();
      this.#known.delete(name);
      return (await this.#read(name)).record;
    }));
  }
  // `{ library: [step, …], heard: [step, …] }`: does the steps and saves the records together.
  // Gives their new content.
  change(steps) {
    return this.#next(() => this.#again(async () => {
      await this.#ready();
      const next = {};
      for (const name of Object.keys(steps)) next[name] = change((await this.#read(name)).record, steps[name]);
      await this.#save(next);
      return next;
    }));
  }
  // For "Disconnect" (§11): whoever has the old key opens nothing that is saved from now on.
  changeKey() {
    return this.#next(() => this.#again(async () => {
      await this.#ready();
      this.#known.clear();
      await this.#readKey();
      await this.#newKey();
    }));
  }
}
