import { Lists, server } from '/podcast-lists.mjs';
import { keysOf, udkAesGcm } from '/udk.mjs';
// The member's own podcasts: "Follow", "Favorite" and "Add to queue" on the pages of shows, and the
// page /podcasts/my (`apps/podcast_mine.rs`, PODCASTS.md §2). What is in the lists: docs/formats.

// ── what the lists mean ──────────────────────────────────────────────────────────────────
export const HEARD_MAX = 10000;
const EPISODES = { in: 'episodes' };
export const steps = {
  // The show's own name, or the other one if a different show in the list has it.
  follow(shows = [], { show, alt, feed, title, newest }) {
    const id = shows.some(s => s.id === show && s.feed !== feed) ? alt : show;
    return { library: [{ do: 'add', in: 'shows', item: { id, feed, title, seen: +newest } }] };
  },
  unfollow: id => ({ library: [{ do: 'drop', in: 'shows', id }] }),
  seen: (id, seen) => ({ library: [{ do: 'edit', in: 'shows', id, fields: { seen } }] }),
  favorite: item => ({ favorites: [{ do: 'add', ...EPISODES, item, first: true }] }),
  unfavorite: id => ({ favorites: [{ do: 'drop', ...EPISODES, id }] }),
  queue: item => ({ library: [{ do: 'add', in: 'queue', item }] }),
  unqueue: id => ({ library: [{ do: 'drop', in: 'queue', id }] }),
  before: (id, before) => ({ library: [{ do: 'move', in: 'queue', id, before }] }),
  // Finished: not new, not next, and no place to go on from.
  heard: id => ({
    heard: [{ do: 'add', ...EPISODES, item: id, first: true, max: HEARD_MAX }],
    places: [{ do: 'set', in: 'at', id, value: null }],
    library: [{ do: 'drop', in: 'queue', id }],
  }),
};
// docs/formats/podcast-lists, "Names".
export async function episodeId(show, guid) {
  const texts = ['n3xu5 episode v1', show, guid].flatMap(t => {
    const text = new TextEncoder().encode(t), size = new Uint8Array(8);
    new DataView(size.buffer).setUint32(4, text.length);
    return [size, text];
  });
  const hash = await crypto.subtle.digest('SHA-256', await new Blob(texts).arrayBuffer());
  return Array.from(new Uint8Array(hash, 0, 8), b => b.toString(16).padStart(2, '0')).join('');
}
// An episode as the favorites and the queue keep it.
export const kept = (show, e) => ({ id: e.id, show: show.id, feed: show.feed, title: e.title, show_title: show.title });
// The followed show with this feed.
export const followed = (shows = [], feed) => shows.find(s => s.feed === feed);

// The new episodes of all shows, the newest first. `feeds`: what the server gave, by the show's id.
export function fresh(shows = [], heard = [], feeds) {
  const done = new Set(heard);
  return shows
    .flatMap(show => (feeds.get(show.id)?.episodes || [])
      .filter(e => e.published > (show.seen ?? 0) && !done.has(e.id))
      .map(e => ({ ...e, item: kept(show, e) })))
    .sort((a, b) => b.published - a.published);
}

// ── the feeds, without the sign-in ───────────────────────────────────────────────────────
// A hundred such requests with it would tell the server the whole list of one member. The pass is the
// same for all members.
const POST = body => ({ method: 'POST', cache: 'no-store', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
const answer = async r => {
  const j = await r.json().catch(() => ({}));
  if (!r.ok) throw Object.assign(new Error(j.error || 'the server refused (' + r.status + ')'), { status: r.status });
  return j;
};
export function feedReader(wait = ms => new Promise(ok => setTimeout(ok, ms))) {
  let pass = null;
  const newPass = () => (pass = fetch('/api/podcasts/pass', POST({})).then(answer).then(j => j.pass));
  return async function read(want) {
    for (let tries = 1; ; tries++) {
      const mine = pass || newPass();
      try {
        return await answer(await fetch('/api/podcasts/feeds', { ...POST({ pass: await mine, ...want }), credentials: 'omit' }));
      } catch (e) {
        if (tries > 5) throw e;
        // An old pass: the first who notices gets a new one, for all.
        if (e.status === 401) { if (pass === mine) pass = null; }
        else if (e.status === 429) await wait(1000 * tries);
        else throw e;
      }
    }
  };
}
// Three at a time, so that one more tab still gets answers.
export async function each(all, act, atATime = 3) {
  const left = [...all];
  await Promise.all(Array.from({ length: atATime }, async () => { while (left.length) await act(left.shift()); }));
}

// ── the page ─────────────────────────────────────────────────────────────────────────────
const byId = id => document.getElementById('pod-' + id);
const el = (tag, text, cls) => { const e = document.createElement(tag); if (text) e.textContent = text; if (cls) e.className = cls; return e; };
const day = s => new Date(s * 1000).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' });
const long = s => (s < 60 ? s + ' s' : (s >= 3600 ? Math.floor(s / 3600) + ' h ' : '') + Math.floor(s % 3600 / 60) + ' min');
// `what` it acts on is in its name for a screen reader, after the word that everybody sees.
function button(text, what, act) {
  const b = el('button', text);
  b.type = 'button';
  if (what) b.setAttribute('aria-label', `${text}: ${what}`);
  b.addEventListener('click', act);
  return b;
}

async function start() {
  const { whenUnlocked } = await import('/unlock.mjs');
  await whenUnlocked();
  const lists = new Lists(await udkAesGcm(), server(await keysOf()));
  const read = feedReader();
  const state = byId('state');
  const mine = { library: {}, favorites: {}, heard: {} };
  let draw = () => {};

  // What the member did, until it is saved. If a save fails, it stays here, and nothing is forgotten.
  const todo = [];
  let saving = false;
  addEventListener('beforeunload', e => { if (todo.length) e.preventDefault(); });
  const say = (text, cls = 'ok', ...more) => { state.className = cls; state.replaceChildren(text, ...more); };
  async function flush() {
    if (saving) return;
    saving = true;
    try {
      while (todo.length) {
        const [what, said] = todo[0];
        // From the newest list, since another device can have changed it.
        Object.assign(mine, await lists.change(typeof what === 'function' ? what(await lists.read('library')) : what));
        todo.shift();
        say(said);
      }
    } catch (e) { failed(e, flush); }
    saving = false;
    await draw();
  }
  const save = (what, said) => { todo.push([what, said]); return flush(); };
  function failed(e, again) {
    const lost = e.record && button('Start that list again, empty', '', async () => {
      const which = e.record === 'key' ? 'all your podcast lists except private shows' : 'the list "' + e.record + '"';
      if (!confirm(`Nobody can open it any more. Delete ${which} and start again?`)) return;
      try { await lists.startAgain(e.record); await again(); } catch (x) { failed(x, again); }
    });
    say((todo.length ? 'Not saved yet: ' : '') + e.message + ' ', 'err', button('Try again', '', again), ...(lost ? [' ', lost] : []));
  }
  async function load(...names) {
    for (const name of names) mine[name] = await lists.read(name);
  }

  const page = { lists, mine, save, say, read, failed, load, onChange: f => { draw = f; } };
  const on = byId('act') ? showPage : myPage;
  const go = async () => { try { await on(page); } catch (e) { failed(e, go); } };
  await go();
}

// The buttons on the page of a show or an episode.
async function showPage({ mine, save, load, onChange }) {
  const box = byId('act'), d = box.dataset;
  await load('library', 'favorites');
  const draw = async () => {
    const show = followed(mine.library.shows, d.feed);
    const one = (is, text, act) => { const b = button(text, '', act); b.dataset.is = is; return b; };
    const all = [show
      ? one('follow', 'Stop following', () => save(steps.unfollow(show.id), 'You don\'t follow this show any more.'))
      : one('follow', 'Follow', () => save(library => steps.follow(library.shows, d), 'You follow this show.'))];
    if (d.guid) {
      // A show can have another name in the member's lists than here, and then its episodes too.
      const name = show?.id ?? d.show;
      const item = { id: await episodeId(name, d.guid), show: name, feed: d.feed, title: d.episodeTitle, show_title: d.title };
      const has = async all => {
        for (const e of all || []) if (e.feed === d.feed && e.id === await episodeId(e.show, d.guid)) return e.id;
      };
      const [favorite, queued] = [await has(mine.favorites.episodes), await has(mine.library.queue)];
      all.push(
        favorite
          ? one('favorite', 'Remove from favorites', () => save(steps.unfavorite(favorite), 'Removed from your favorites.'))
          : one('favorite', 'Favorite', () => save(steps.favorite(item), 'Added to your favorites.')),
        queued
          ? one('queue', 'Remove from queue', () => save(steps.unqueue(queued), 'Removed from your queue.'))
          : one('queue', 'Add to queue', () => save(steps.queue(item), 'Added to your queue.')));
    }
    const had = box.contains(document.activeElement) && document.activeElement.dataset.is;
    box.replaceChildren(...all.flatMap(b => [b, ' ']));
    // The button that was pressed has a new name now, and stays where the keyboard was.
    if (had) box.querySelector(`[data-is="${had}"]`)?.focus();
  };
  onChange(draw);
  await draw();
}

const HEADS = { new: 'New episodes', queue: 'Queue', favorites: 'Favorites', shows: 'Shows' };
async function myPage({ mine, save, say, read, load, onChange }) {
  const list = byId('list'), more = byId('more'), tabs = byId('tabs');
  const feeds = new Map(), wrong = new Map();
  let left = 0, see = HEADS[location.hash.slice(1)] ? location.hash.slice(1) : 'new';
  await load('library', 'favorites', 'heard');
  byId('my').hidden = false;

  // Favorites and the queue keep no address of a page: the numbers of shows change. So it is found
  // when somebody opens one.
  async function open(item, e) {
    e.preventDefault();
    say('Opening…', 'hint');
    try {
      const got = await read({ feed: item.feed, show: item.show, episode: item.id });
      if (!got.episodes.length) throw new Error('the show does not list this episode any more');
      location.href = got.episodes[0].page;
    } catch (x) { say(x.message, 'err'); }
  }
  function episode(item, page, facts, ...buttons) {
    const li = el('li'), a = el('a', item.title || 'Episode');
    li.dataset.id = item.id;
    a.href = page || '#';
    if (!page) a.addEventListener('click', e => open(item, e));
    li.append(a, el('p', [item.show_title, ...facts].filter(Boolean).join(' · '), 'hint'), ...buttons.filter(Boolean).flatMap(b => [b, ' ']));
    return li;
  }
  const has = (all, id) => (all || []).some(e => e.id === id);
  const toQueue = item => !has(mine.library.queue, item.id) && button('Add to queue', item.title, () => save(steps.queue(item), 'Added to your queue.'));
  const toFavorites = item => !has(mine.favorites.episodes, item.id) && button('Favorite', item.title, () => save(steps.favorite(item), 'Added to your favorites.'));

  const views = {
    new() {
      const all = fresh(mine.library.shows, mine.heard.episodes, feeds);
      const bad = (mine.library.shows || []).filter(s => wrong.has(s.id)).length;
      more.textContent = left ? `Reading your shows: ${left} left…` : bad ? `Some of your shows can't be read now: ${bad}. See "Shows".` : '';
      if (!all.length) return !left && [el('li', (mine.library.shows || []).length ? 'Nothing new.' : 'You follow no shows yet. Search for one, open it, and press "Follow".')];
      const rows = all.map(e => episode(e.item, e.page, [day(e.published), e.duration && long(e.duration), e.explicit && 'explicit'],
        toQueue(e.item), toFavorites(e.item), button('Done', e.title, () => save(steps.heard(e.id), 'Done.'))));
      if (left) return rows;
      const li = el('li');
      li.append(button('Mark all as seen', '', () => {
        // The newest one of each show: the last to be put in the map.
        const newest = new Map(all.toReversed().map(e => [e.item.show, e.published]));
        return save({ library: [...newest].flatMap(([id, seen]) => steps.seen(id, seen).library) }, 'All marked as seen.');
      }));
      return [...rows, li];
    },
    queue() {
      const all = mine.library.queue || [];
      if (!all.length) return [el('li', 'Your queue is empty.')];
      return all.map((item, i) => episode(item, null, [],
        i > 0 && button('Up', item.title, () => save(steps.before(item.id, all[i - 1].id), `Now number ${i}.`)),
        i < all.length - 1 && button('Down', item.title, () => save(steps.before(item.id, all[i + 2]?.id ?? null), `Now number ${i + 2}.`)),
        button('Remove', item.title, () => save(steps.unqueue(item.id), 'Removed from your queue.'))));
    },
    favorites() {
      const all = mine.favorites.episodes || [];
      if (!all.length) return [el('li', 'No favorites yet.')];
      return all.map(item => episode(item, null, [], toQueue(item), button('Remove', item.title, () => save(steps.unfavorite(item.id), 'Removed from your favorites.'))));
    },
    shows() {
      const all = [...(mine.library.shows || [])].sort((a, b) => a.title.localeCompare(b.title));
      if (!all.length) return [el('li', 'You follow no shows yet.')];
      return all.map(show => {
        const li = el('li'), got = feeds.get(show.id), a = el(got ? 'a' : 'span', show.title);
        li.dataset.id = show.id;
        if (got) a.href = got.page;
        li.append(a);
        const why = wrong.get(show.id) || (got?.old && 'This is an old copy: we couldn\'t read a newer one.');
        if (why) li.append(el('p', why, 'hint'));
        li.append(el('br'), button('Stop following', show.title, () => save(steps.unfollow(show.id), `You don't follow ${show.title} any more.`)));
        return li;
      });
    },
  };
  function draw() {
    byId('head').textContent = HEADS[see];
    for (const b of tabs.querySelectorAll('button')) b.setAttribute('aria-pressed', b.dataset.list === see);
    more.textContent = '';
    // The row and the button that the keyboard is on, for after.
    const was = document.activeElement, row = [...list.children].findIndex(li => li.contains(was));
    const id = list.children[row]?.dataset.id;
    const which = row >= 0 ? [...list.children[row].querySelectorAll('a,button')].indexOf(was) : -1;
    list.replaceChildren(...(views[see]() || []));
    if (row < 0) return;
    // The same item if it is still there, else the one that took its place.
    const same = [...list.children].find(li => id && li.dataset.id === id);
    const stops = [...((same || list.children[Math.min(row, list.children.length - 1)])?.querySelectorAll('a,button') || [])];
    (stops[Math.min(which, stops.length - 1)] || byId('head')).focus();
  }
  onChange(draw);
  tabs.addEventListener('click', e => {
    if (!e.target.dataset.list) return;
    see = e.target.dataset.list;
    history.replaceState(null, '', '#' + see);
    draw();
  });
  draw();

  const shows = mine.library.shows || [];
  left = shows.length;
  if (left) draw();
  // Drawn once a second at most, because a list that changes all the time can't be read.
  let soon = null;
  await each(shows, async show => {
    try { feeds.set(show.id, await read({ feed: show.feed, show: show.id })); }
    catch (e) { wrong.set(show.id, e.message); }
    left--;
    soon ??= setTimeout(() => { soon = null; draw(); }, left ? 1000 : 0);
  });
  clearTimeout(soon);
  draw();
}

if (globalThis.document && (byId('act') || byId('my'))) start();
