import { Lists, server } from '/podcast-lists.mjs';
import { keysOf, udkAesGcm } from '/udk.mjs';
// The member's own podcasts: "Follow", "Favorite" and "Add to queue" on the pages of shows, and the
// page /podcasts/my (`apps/podcast_mine.rs`, PODCASTS.md §2). What is in the lists: docs/formats.

// ── what the lists mean ──────────────────────────────────────────────────────────────────
export const HEARD_MAX = 10000;
const EPISODES = { in: 'episodes' };
export const steps = {
  follow: (lists, d) => ({ library: [{ do: 'add', in: 'shows', item: { id: nameIn(lists, d), feed: d.feed, title: d.title, seen: +d.newest } }] }),
  unfollow: id => ({ library: [{ do: 'drop', in: 'shows', id }] }),
  // All of these, the newest first. One with a date in the future is heard: `seen` never goes past
  // today, because then the show would have nothing new until that day.
  allSeen(all, now) {
    const newest = new Map(all.toReversed().map(e => [e.item.show, Math.min(e.published, now)]));
    return {
      library: [...newest].map(([id, seen]) => ({ do: 'most', in: 'shows', id, fields: { seen } })),
      heard: all.filter(e => e.published > now).map(e => ({ do: 'add', ...EPISODES, item: e.id, first: true, max: HEARD_MAX })),
    };
  },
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
// The name of a show in the member's lists. Its other name (`alt`), if a different show has the first.
export function nameIn({ library = {}, favorites = {} }, { show, alt, feed }) {
  const mine = followed(library.shows, feed);
  if (mine) return mine.id;
  const others = [...(library.shows || []).map(s => [s.id, s.feed]), ...[...(library.queue || []), ...(favorites.episodes || [])].map(e => [e.show, e.feed])];
  return others.some(([id, from]) => id === show && from !== feed) ? alt : show;
}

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
  // `noPass` on the error: no other show can be read now either.
  const newPass = () => {
    const mine = fetch('/api/podcasts/pass', POST({})).then(answer).then(j => j.pass).catch(e => {
      if (pass === mine) pass = null;
      throw Object.assign(new Error(e.message), { noPass: true });
    });
    return (pass = mine);
  };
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
// Three at a time, so that one more tab still gets answers. `act` can put one back: `left.push(it)`.
export async function each(all, act, atATime = 3) {
  const left = [...all];
  await Promise.all(Array.from({ length: atATime }, async () => { while (left.length) await act(left.shift(), left); }));
}

// ── the page ─────────────────────────────────────────────────────────────────────────────
const byId = id => document.getElementById('pod-' + id);
const el = (tag, text, cls) => { const e = document.createElement(tag); if (text) e.textContent = text; if (cls) e.className = cls; return e; };
const day = s => new Date(s * 1000).toLocaleDateString(undefined, { day: 'numeric', month: 'short', year: 'numeric' });
const long = s => (s < 60 ? s + ' s' : (s >= 3600 ? Math.floor(s / 3600) + ' h ' : '') + Math.floor(s % 3600 / 60) + ' min');
// `is` finds the button again after the page is drawn again. `what` it acts on is in its name for a
// screen reader, after the word that everybody sees.
function button(is, text, act, what) {
  const b = el('button', text);
  b.type = 'button';
  b.dataset.is = is;
  if (what) b.setAttribute('aria-label', `${text}: ${what}`);
  b.addEventListener('click', act);
  return b;
}
const spaced = all => all.filter(Boolean).flatMap(b => [b, ' ']);
const the = (box, is) => box.querySelector(`[data-is="${is}"]`);

const LISTS = { library: 'your shows and your queue', favorites: 'your favorites', heard: 'the episodes that you finished', places: 'your places in episodes', key: 'all your podcast lists except private shows' };
// `lists`: the member's sealed lists. The page is one of the two below.
export async function start(lists, read = feedReader()) {
  const state = byId('state');
  const page = { lists, read, say, failed, save, load, broken: new Set(), library: {}, favorites: {}, heard: {} };
  const view = (byId('act') ? showPage : myPage)(page);

  function say(text, cls = 'ok', ...more) {
    const had = state.contains(document.activeElement);
    state.className = cls;
    state.replaceChildren(text, ...spaced(more));
    // What was pressed here is gone. The keyboard stays in this place.
    if (had) (state.querySelector('button') || state).focus();
  }
  function failed(e, again) {
    say(e.message + ' ', 'err', again && button('again', 'Try again', again), e.record && button('empty', 'Start that list again, empty', async () => {
      if (!confirm(`Nobody can open it any more. Delete ${LISTS[e.record]} and start again?`)) return;
      try { await lists.startAgain(e.record); } catch (x) { return failed(x, again); }
      await go();
    }));
  }
  // One that doesn't open doesn't close the others.
  async function load(...names) {
    let bad = null;
    page.broken.clear();
    for (const name of names) {
      try { page[name] = await lists.read(name); } catch (e) {
        if (!e.record) throw e;
        bad ??= e;
        page.broken.add(name);
        page[name] = {};
      }
    }
    if (bad) failed(bad, go);
  }

  // What the member did, until it is saved. If a save fails, it stays here, and nothing is forgotten.
  const todo = [];
  let saving = false;
  addEventListener('beforeunload', e => { if (todo.length) e.preventDefault(); });
  async function flush() {
    if (saving) return;
    saving = true;
    let refused = null;
    try {
      while (todo.length) {
        const [what, said] = todo[0];
        try {
          // From the newest list, since another device can have changed it.
          if (typeof what === 'function') page.library = await lists.read('library');
          Object.assign(page, await lists.change(typeof what === 'function' ? await what(page) : what));
          say(said);
        } catch (e) {
          // Another try can't change this answer, and it must not stop the steps after it.
          if (![400, 413].includes(e.status) && !e.record) throw e;
          refused = e;
        }
        todo.shift();
      }
      if (refused) failed(Object.assign(refused, { message: 'Not saved: ' + refused.message }));
    } catch (e) { failed(Object.assign(e, { message: 'Not saved yet: ' + e.message }), flush); }
    saving = false;
    await view.draw();
  }
  // `what`: the steps, or a function that makes them from the lists.
  function save(what, said) { todo.push([what, said]); return flush(); }

  async function go() {
    say('');
    try { await view.open(); } catch (e) { failed(e, go); }
  }
  state.tabIndex = -1;
  await go();
}

// The buttons on the page of a show or an episode.
function showPage(page) {
  const box = byId('act'), d = box.dataset;
  // The episode, under the name that its show has in the member's lists.
  const item = async lists => {
    const show = nameIn(lists, d);
    return { id: await episodeId(show, d.guid), show, feed: d.feed, title: d.episodeTitle, show_title: d.title };
  };
  // Its name in one of the lists, if it is there.
  async function has(all) {
    for (const e of all || []) if (e.feed === d.feed && e.id === await episodeId(e.show, d.guid)) return e.id;
  }
  async function draw() {
    const show = followed(page.library.shows, d.feed);
    const all = [show
      ? button('follow', 'Stop following', () => page.save(steps.unfollow(show.id), 'You don\'t follow this show any more.'))
      : button('follow', 'Follow', () => page.save(lists => steps.follow(lists, d), 'You follow this show.'))];
    if (d.guid) {
      const favorite = await has(page.favorites.episodes), queued = await has(page.library.queue);
      all.push(
        favorite
          ? button('favorite', 'Remove from favorites', () => page.save(steps.unfavorite(favorite), 'Removed from your favorites.'))
          : button('favorite', 'Favorite', () => page.save(async lists => steps.favorite(await item(lists)), 'Added to your favorites.')),
        queued
          ? button('queue', 'Remove from queue', () => page.save(steps.unqueue(queued), 'Removed from your queue.'))
          : button('queue', 'Add to queue', () => page.save(async lists => steps.queue(await item(lists)), 'Added to your queue.')));
    }
    const had = box.contains(document.activeElement) && document.activeElement.dataset.is;
    box.replaceChildren(...spaced(all));
    // The button that was pressed has a new name now, and stays where the keyboard was.
    if (had) the(box, had)?.focus();
  }
  return { draw, open: async () => { await page.load('library', 'favorites'); await draw(); } };
}

const HEADS = { new: 'New episodes', queue: 'Queue', favorites: 'Favorites', shows: 'Shows' };
// More rows than these make a browser slow, and nobody reads them.
const ROWS = 300;
function myPage(page) {
  const list = byId('list'), more = byId('more'), tabs = byId('tabs');
  const feeds = new Map(), wrong = new Map();
  const { save, say, broken } = page;
  let left = 0, see = location.hash.slice(1);
  if (!Object.hasOwn(HEADS, see)) see = 'new';
  const shows = () => page.library.shows || [], queue = () => page.library.queue || [], favorites = () => page.favorites.episodes || [];

  // Favorites and the queue keep no address of a page: the numbers of shows change. So it is found
  // when somebody opens one.
  async function open(item, e) {
    e.preventDefault();
    say('Opening…', 'hint');
    try {
      const got = await page.read({ feed: item.feed, show: item.show, episode: item.id });
      if (!got.episodes.length) throw new Error('the show does not list this episode any more');
      location.href = got.episodes[0].page;
    } catch (x) { page.failed(x); }
  }
  function row(id, name, href, text, ...buttons) {
    const li = el('li'), a = el(href ? 'a' : 'span', name);
    li.dataset.id = id;
    if (href) { a.href = href; a.dataset.is = 'open'; }
    li.append(a, el(text ? 'p' : 'br', text, 'hint'), ...spaced(buttons));
    return li;
  }
  function episode(item, href, facts, ...buttons) {
    const li = row(item.id, item.title || 'Episode', href || '#', [item.show_title, ...facts].filter(Boolean).join(' · '), ...buttons);
    if (!href) the(li, 'open').addEventListener('click', e => open(item, e));
    return li;
  }
  const only = text => [el('li', text)];
  const DAMAGED = 'This list doesn\'t open.';
  const has = (all, id) => all.some(e => e.id === id);
  const toQueue = item => !has(queue(), item.id) && button('queue', 'Add to queue', () => save(steps.queue(item), 'Added to your queue.'), item.title);
  const toFavorites = item => !has(favorites(), item.id) && button('favorite', 'Favorite', () => save(steps.favorite(item), 'Added to your favorites.'), item.title);
  // One place up (-1) or down (1), from where it is when the button is pressed.
  function move(id, by) {
    const all = queue(), to = all.findIndex(e => e.id === id) + by;
    if (to >= 0 && to < all.length) save(steps.before(id, all[by < 0 ? to : to + 1]?.id ?? null), `Now number ${to + 1}.`);
  }
  const news = () => fresh(shows(), page.heard.episodes, feeds);

  const views = {
    new() {
      if (broken.has('library')) return only(DAMAGED);
      const all = news(), bad = shows().filter(s => wrong.has(s.id)).length;
      if (left) more.replaceChildren(`Reading your shows: ${left} left…`);
      else if (bad) more.replaceChildren(`Some of your shows can't be read now: ${bad}. See "Shows". `, button('again', 'Try again', readFeeds));
      if (!all.length) return left ? [] : only(shows().length ? 'Nothing new.' : 'You follow no shows yet. Search for one, open it, and press "Follow".');
      const rows = all.slice(0, ROWS).map(e => episode(e.item, e.page, [day(e.published), e.duration && long(e.duration), e.explicit && 'explicit'],
        toQueue(e.item), toFavorites(e.item), button('done', 'Done', () => save(steps.heard(e.id), 'Done.'), e.title)));
      if (left) return rows;
      const last = row('all', all.length > ROWS ? `The newest ${ROWS} of ${all.length} are here.` : '', '', '', button('seen', 'Mark all as seen', () => save(steps.allSeen(news(), Math.floor(Date.now() / 1000)), 'All marked as seen.')));
      return [...rows, last];
    },
    queue() {
      if (broken.has('library')) return only(DAMAGED);
      const all = queue();
      if (!all.length) return only('Your queue is empty.');
      return all.map((item, i) => episode(item, '', [],
        i > 0 && button('up', 'Up', () => move(item.id, -1), item.title),
        i < all.length - 1 && button('down', 'Down', () => move(item.id, 1), item.title),
        button('remove', 'Remove', () => save(steps.unqueue(item.id), 'Removed from your queue.'), item.title)));
    },
    favorites() {
      if (broken.has('favorites')) return only(DAMAGED);
      if (!favorites().length) return only('No favorites yet.');
      return favorites().map(item => episode(item, '', [], toQueue(item),
        button('remove', 'Remove', () => save(steps.unfavorite(item.id), 'Removed from your favorites.'), item.title)));
    },
    shows() {
      if (broken.has('library')) return only(DAMAGED);
      if (!shows().length) return only('You follow no shows yet.');
      return [...shows()].sort((a, b) => a.title.localeCompare(b.title)).map(show => {
        const got = feeds.get(show.id);
        const why = wrong.get(show.id) || (got?.old && 'This is an old copy: we couldn\'t read a newer one.');
        return row(show.id, show.title, got?.page, why, button('unfollow', 'Stop following', () => save(steps.unfollow(show.id), `You don't follow ${show.title} any more.`), show.title));
      });
    },
  };
  function draw() {
    byId('head').textContent = HEADS[see];
    for (const b of tabs.querySelectorAll('button')) b.setAttribute('aria-pressed', b.dataset.list === see);
    // Where the keyboard is, for after.
    const was = document.activeElement, before = [...list.children], at = before.findIndex(li => li.contains(was));
    const id = before[at]?.dataset.id, is = was?.dataset?.is, inMore = more.contains(was);
    more.replaceChildren();
    // A row that didn't change stays on the page, so that a press on it is never lost.
    const old = new Map(before.map(li => [li.dataset.id, li]));
    const rows = views[see]().map(li => (old.get(li.dataset.id)?.isEqualNode(li) ? old.get(li.dataset.id) : li));
    for (const li of before) if (!rows.includes(li)) li.remove();
    rows.forEach((li, i) => { if (list.children[i] !== li) list.insertBefore(li, list.children[i] || null); });
    if (inMore) byId('head').focus();
    if (at < 0 || list.contains(document.activeElement)) return;
    // The same button of the same row, or of the row that took its place. Never one that does
    // something else: the member can press it before they notice.
    const now = rows.find(li => id && li.dataset.id === id) || rows[Math.min(at, rows.length - 1)];
    (the(now, is) || the(now, 'open') || byId('head')).focus();
  }

  let soon = null;
  // Drawn once a second at most, because a list that changes all the time can't be read.
  async function readFeeds() {
    if (left) return;
    const ask = shows().filter(s => !feeds.has(s.id));
    left = ask.length;
    wrong.clear();
    draw();
    let noPass = null;
    await each(ask, async (show, others) => {
      try {
        if (noPass) throw noPass;
        feeds.set(show.id, await page.read({ feed: show.feed, show: show.id }));
      } catch (e) {
        // The server has no place for us now: after the others.
        if (e.status === 429) return void others.push(show);
        if (e.noPass) noPass = e;
        wrong.set(show.id, e.message);
      }
      left--;
      soon ??= setTimeout(() => { soon = null; draw(); }, 1000);
    });
    clearTimeout(soon);
    soon = null;
    draw();
  }
  tabs.addEventListener('click', e => {
    if (!e.target.dataset.list) return;
    see = e.target.dataset.list;
    history.replaceState(null, '', '#' + see);
    list.replaceChildren(); // A row that looks the same in another list does something else.
    draw();
  });
  return {
    draw,
    async open() {
      await page.load('library', 'favorites', 'heard');
      byId('my').hidden = false;
      await readFeeds();
    },
  };
}

if (globalThis.document && (byId('act') || byId('my'))) {
  const { whenUnlocked } = await import('/unlock.mjs');
  await whenUnlocked();
  await start(new Lists(await udkAesGcm(), server(await keysOf())));
}
