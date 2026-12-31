// A small stand-in for a page and for our server, for the tests of /podcasts.mjs under Node.
class El {
  constructor(tag) { Object.assign(this, { tag, all: [], parent: null, dataset: {}, attrs: {}, on: {}, className: '' }); }
  get children() { return this.all.filter(c => c instanceof El); }
  remove() {
    if (this.contains(document.activeElement)) document.activeElement = document.body;
    if (this.parent) this.parent.all = this.parent.all.filter(c => c !== this);
    this.parent = null;
  }
  insertBefore(el, before) {
    el.remove();
    el.parent = this;
    this.all.splice(before ? this.all.indexOf(before) : this.all.length, 0, el);
  }
  append(...all) { for (const x of all) if (x instanceof El) this.insertBefore(x, null); else this.all.push(String(x)); }
  replaceChildren(...all) { this.children.forEach(c => c.remove()); this.all = []; this.append(...all); }
  set textContent(t) { this.replaceChildren(...(t ? [t] : [])); }
  get textContent() { return this.all.map(c => c.textContent ?? c).join(''); }
  setAttribute(k, v) { this.attrs[k] = String(v); }
  addEventListener(what, act, { once } = {}) { const run = once ? e => { this.on[what] = this.on[what].filter(a => a !== run); act(e); } : act; (this.on[what] ??= []).push(run); }
  contains(el) { for (; el; el = el.parent) if (el === this) return true; return false; }
  get inside() { return this.children.flatMap(c => [c, ...c.inside]); }
  querySelectorAll(s) { const is = s.match(/^\[data-is="(.*)"\]$/)?.[1]; return this.inside.filter(e => (is ? e.dataset.is === is : e.tag === s)); }
  querySelector(s) { return this.querySelectorAll(s)[0] || null; }
  look() { return JSON.stringify([this.tag, this.href, this.dataset, this.attrs, this.className, this.all.map(c => c.look?.() ?? c)]); }
  isEqualNode(el) { return this.look() === el.look(); }
  focus() { document.activeElement = this; }
  // Something that the browser does: 'change' after a new value, or an event of the sound.
  fire(what) { (this.on[what] || []).forEach(act => act({ target: this })); }
  choose(value) { this.value = value; this.fire('change'); }
  // As <audio>: `runs(60)` plays a minute.
  play() { if (this.blocked) return Promise.reject(Object.assign(new Error('no'), { name: 'NotAllowedError' })); this.meta(); this.paused = this.ended = false; this.fire('play'); return Promise.resolve(); }
  pause() { if (!this.paused) { this.paused = true; this.fire('pause'); } }
  get currentTime() { return this.now || 0; }
  // A new place, by a script or by the member.
  set currentTime(s) { if (this.fixed) s = 0; this.now = s; if (this.readyState) this.fire('seeked'); }
  meta() { if (this.readyState) return; this.readyState = 1; this.duration = 600; this.fire('loadedmetadata'); }
  runs(s) { this.now = this.currentTime + s; this.fire('timeupdate'); if (this.currentTime >= this.duration) { this.now = this.duration; this.ended = true; this.pause(); this.fire('ended'); } }
  set src(v) { Object.assign(this, { from: v, readyState: 0, now: 0, error: null, paused: true, ended: false, duration: NaN, playbackRate: this.defaultPlaybackRate }); }
  get src() { return this.from; }
  click() { const e = { target: this, preventDefault() {} }; for (let n = this; n; n = n.parent) (n.on.click || []).forEach(act => act(e)); }
}
const wait = (ms = 0) => new Promise(ok => setTimeout(ok, ms));
const digest = async s => Buffer.from(await crypto.subtle.digest('SHA-256', new TextEncoder().encode(s))).toString('hex');
// `fail(path, body)`: an answer to give in place of the right one, or 'net'.
const site = { records: {}, no: 0, feeds: {}, fail: () => null, asked: [], passes: 0 };
globalThis.fetch = async (path, init = {}) => {
  await wait();
  const give = (status, body) => new Response(JSON.stringify(body), { status });
  const body = init.body && JSON.parse(init.body), bad = site.fail(path, body);
  if (bad === 'net') throw new TypeError('no network');
  if (bad) return give(...bad);
  if (path.endsWith('/pass')) return give(200, { pass: 'p' + ++site.passes });
  if (path.endsWith('/feeds')) {
    site.asked.push(body);
    const feed = site.feeds[body.feed];
    if (!feed) return give(404, { error: 'not in our list' });
    return give(200, { ...feed, episodes: feed.episodes.filter(e => !body.episode || e.id === body.episode) });
  }
  if (init.method === 'PUT') {
    if (body.key_no !== site.no || body.records.some(r => (site.records[r.name]?.version ?? null) !== r.was)) return give(409, { error: 'changed' });
    if (body.records.some(r => r.name === 'key')) site.no++;
    for (const r of body.records) site.records[r.name] = { body: r.body, version: await digest(r.body), key_no: site.no };
    return give(200, { key_no: site.no, versions: Object.fromEntries(body.records.map(r => [r.name, site.records[r.name].version])) });
  }
  return give(200, site.records[path.split('/').pop()] || { body: null, version: null, key_no: null });
};
const { Lists, server } = await import('./podcast-lists.mjs');
const data = await crypto.subtle.importKey('raw', new Uint8Array(32).fill(7), 'AES-GCM', false, ['encrypt', 'decrypt']);
const device = () => new Lists(data, server('k'));
const phone = device(); // Another one of the same member.
const item = (id, show = 's', feed = 'f') => ({ id, show, feed, title: 'E' + id, show_title: 'S' });
const show = (id, feed, seen = 0) => ({ do: 'add', in: 'shows', item: { id, feed, title: feed.toUpperCase(), seen } });
const queued = (...ids) => ids.map(id => ({ do: 'add', in: 'queue', item: item(id) }));
const ep = (id, published) => ({ id, title: 'E' + id, published, duration: 60, explicit: false, page: '/podcasts/show/1/' + id, sound: `https://a.example/${id}.mp3`, video: false });
const feed = (...episodes) => ({ title: 'S', page: '/podcasts/show/1', old: false, episodes });

// Opens a page. `ids`: its places, `[id, tag, data]`.
async function open(ids, hash = '', read = undefined) {
  const body = new El('body'), at = {}, on = {};
  globalThis.document = { body, activeElement: body, getElementById: id => at[id] || null, createElement: tag => new El(tag), addEventListener: (what, act) => { on[what] = act; } };
  globalThis.location = { hash, href: '' };
  globalThis.history = { replaceState() {} };
  globalThis.confirm = () => true;
  globalThis.addEventListener = (what, act) => { on[what] = act; };
  for (const [id, tag, data] of ids) { at[id] = new El(tag); Object.assign(at[id].dataset, data); body.append(at[id]); if (tag === 'audio') at[id].src = 'its.mp3'; }
  await t.start(device(), read);
  const state = at['pod-state'], list = at['pod-list'] || at['pod-act'];
  const p = {
    at, state, list, sound: at['pod-media'],
    // The page goes out of view.
    hide: () => { document.visibilityState = 'hidden'; on.visibilitychange(); document.visibilityState = 'visible'; },
    field: name => at['pod-player'].inside.find(e => e.tag === 'label' && e.textContent.startsWith(name)).children[0],
    closes: () => { let asks = false; on.beforeunload({ preventDefault() { asks = true; } }); return !asks; },
    text: () => list.children.map(c => c.textContent.trim()),
    ids: () => list.children.map(c => c.dataset.id).join(''),
    // Everything that is under way is done after this.
    done: () => wait(120),
    find: (text, row) => (row === undefined ? list : list.children[row]).querySelectorAll('button').concat(state.querySelectorAll('button'), at['pod-more']?.querySelectorAll('button') ?? []).find(b => b.textContent === text),
    press: async (text, row) => { const b = p.find(text, row); b.focus(); b.click(); await p.done(); },
    // Enter, on what has the focus.
    enter: async () => { document.activeElement.click(); await p.done(); },
    focus: () => { const e = document.activeElement; return e === body ? 'nowhere' : e.attrs['aria-label'] || (e.dataset.is === 'open' ? 'link ' : '') + (e.textContent || e.tag); },
    tab: name => at['pod-tabs'].children.find(b => b.dataset.list === name).click(),
  };
  return p;
}
const phoneButtons = {};
Object.defineProperty(globalThis, 'navigator', { value: { mediaSession: { setActionHandler: (name, act) => { phoneButtons[name] = act; } } }, configurable: true });
globalThis.MediaMetadata = class { constructor(all) { Object.assign(this, all); } };
async function mine(hash, read) {
  const p = open([['pod-state', 'p'], ['pod-my', 'div'], ['pod-tabs', 'div'], ['pod-head', 'h2'], ['pod-more', 'div'], ['pod-list', 'ul'], ['pod-now', 'section'], ['pod-title', 'h2'], ['pod-show', 'p'], ['pod-media', 'audio'], ['pod-player', 'div']], hash, read);
  for (const l of ['new', 'queue', 'favorites', 'shows']) { const b = new El('button'); b.dataset.list = l; b.append(l); document.getElementById('pod-tabs').append(b); }
  return p;
}
const its = data => open([['pod-state', 'p'], ['pod-act', 'div', { show: 'g', alt: 'alt', title: 'S', newest: '5', ...data }], ...(data.guid ? [['pod-media', 'audio'], ['pod-player', 'div']] : [])]);
