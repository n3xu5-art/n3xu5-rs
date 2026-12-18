// Sneakernet drops: a seeded store-carry-forward simulation (SNEAKERNET-DROPS.md §8).
// One file for the page (window.SneakSim) and for the batch run (node run-sim.mjs).
// Counts bundles, not bytes: every bundle is one slot. Nothing here is the protocol; it tests the
// carry and eviction rules the design proposes, against free riders and flooders.
(function (root) {
  'use strict';

  function rng(seed) {
    let a = seed >>> 0;
    return function () {
      a = (a + 0x6d2b79f5) >>> 0;
      let t = a;
      t = Math.imul(t ^ (t >>> 15), t | 1);
      t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
      return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
    };
  }

  const DEFAULTS = {
    seed: 1,
    size: 100,          // world is size x size
    drops: 24,          // dumb drops: a stick in a wall, an NFC tag, a card
    towers: 4,          // powered: more room, can sync each other by radio
    couriers: 30,       // people with a handheld; each is also a user with a mailbox
    dropCap: 30,        // bundles a drop holds
    towerCap: 200,
    deviceCap: 20,      // bundles a handheld carries for others
    rate: 2,            // honest messages made per tick, whole world
    life: 300,          // ticks before a bundle expires
    speed: 2,
    policy: 'scarcity', // 'scarcity' | 'random'
    freeRiders: 0,      // share of couriers who carry only their own
    flooders: 0,        // share of couriers who dump junk at every drop
    junkPerVisit: 8,
    stamps: true,       // postage: junk is unstamped (or costs work); eviction and carry prefer stamped
    stampCost: 0.05,    // with stamps on, a flooder manages this share of junkPerVisit
    tombstones: true,   // recipients release a delivery tag; holders drop the bundle
    backhaul: 0,        // bundles per tick each tower can pull from the other towers (radio)
    wipers: 0,          // share of couriers who erase a drop they visit (towers are kiosks and can't be erased)
    wipeChance: 0.5,    // chance a wiper erases the drop at each visit
    watched: 0,         // share of drops with a watcher who records every bundle and tag that appears there
    tagDelay: 0,        // 0: the delivery tag is released at the drop where the bundle was opened; k: at the k-th stop after
    ticks: 2000,
  };

  function create(opts) {
    const o = Object.assign({}, DEFAULTS, opts || {});
    const R = rng(o.seed);
    const sites = [];
    for (let i = 0; i < o.drops + o.towers; i++) {
      const tower = i >= o.drops;
      sites.push({
        i, tower, x: 5 + R() * (o.size - 10), y: 5 + R() * (o.size - 10),
        cap: tower ? o.towerCap : o.dropCap, has: new Set(), tomb: new Set(), visits: 0,
      });
    }
    const near = (x, y, k) => sites.map(s => [s, (s.x - x) ** 2 + (s.y - y) ** 2])
      .sort((a, b) => a[1] - b[1]).slice(0, k).map(p => p[0]);
    const nFree = Math.round(o.couriers * o.freeRiders);
    const nFlood = Math.round(o.couriers * o.flooders);
    const nWipe = Math.round(o.couriers * o.wipers);
    const nWatched = Math.round(o.drops * o.watched);
    for (const s of sites) s.watched = !s.tower && s.i < nWatched;
    const couriers = [];
    for (let i = 0; i < o.couriers; i++) {
      const home = sites[Math.floor(R() * o.drops)];
      const role = i < nFree ? 'free' : i < nFree + nFlood ? 'flood' : i < nFree + nFlood + nWipe ? 'wipe' : 'carry';
      couriers.push({
        i, role, x: home.x, y: home.y, at: home, target: home,
        fav: near(home.x, home.y, 4), dev: new Set(), out: new Set(), seen: new Map(), tomb: new Set(), pending: new Map(),
      });
    }
    const st = {
      o, R, sites, couriers, bundles: new Map(), t: 0, nextId: 1,
      made: 0, delivered: 0, latSum: 0, lats: [], junkMade: 0, series: [], evicted: 0, lost: 0, wipes: 0,
    };
    return st;
  }

  function alive(st, b) { return b && st.t - b.born < st.o.life; }

  function newBundle(st, src, dst, junk) {
    const b = { id: st.nextId++, src, dst, born: st.t, junk, stamped: !junk, done: false };
    st.bundles.set(b.id, b);
    if (junk) st.junkMade++; else st.made++;
    return b;
  }

  // Lower is better: what a courier carries and what a full drop keeps.
  function score(st, c, b) {
    const stampBad = st.o.stamps && !b.stamped ? 1e6 : 0;
    if (st.o.policy === 'random') return stampBad + st.R();
    const seen = c ? (c.seen.get(b.id) || 0) : 0;
    return stampBad + seen * 1000 + (st.t - b.born);
  }

  function knowsDead(st, set, id, b) {
    return !alive(st, b) || (st.o.tombstones && set.has(id));
  }

  // Make room in a site for one more bundle; false if nothing may go.
  function makeRoom(st, s, incoming) {
    if (s.has.size < s.cap) return true;
    let worst = null, ws = -Infinity;
    for (const id of s.has) {
      const b = st.bundles.get(id);
      if (knowsDead(st, s.tomb, id, b)) { s.has.delete(id); return true; }
      // A drop knows only what it can see: stamped or not, and the day. Oldest goes first.
      const sc = (st.o.stamps && !b.stamped ? 1e6 : 0) + (st.t - b.born);
      if (sc > ws) { ws = sc; worst = b; }
    }
    const inc = (st.o.stamps && !incoming.stamped ? 1e6 : 0) + (st.t - incoming.born);
    if (inc >= ws) return false;
    s.has.delete(worst.id);
    st.evicted++;
    return true;
  }

  function deliver(st, c, b, s) {
    if (b.done) return;
    b.done = true;
    b.pickup = s.i;
    st.delivered++;
    const lat = st.t - b.born;
    st.latSum += lat;
    st.lats.push(lat);
    if (!st.o.tombstones) return;
    if (st.o.tagDelay > 0) c.pending.set(b.id, st.o.tagDelay);
    else { c.tomb.add(b.id); tagAt(st, s, b.id); }
  }

  // A tag written to a site for the first time anywhere is what a watcher there could see.
  function tagAt(st, s, id) {
    if (s.tomb.has(id)) return;
    s.tomb.add(id);
    const b = st.bundles.get(id);
    if (b.tagSite === undefined) b.tagSite = s.i;
  }

  function sync(st, c, s) {
    const o = st.o;
    s.visits++;
    // Tombstones travel both ways; they are tiny and never evicted.
    if (o.tombstones) {
      for (const [id, k] of c.pending) {
        if (k <= 1) { c.pending.delete(id); c.tomb.add(id); } else c.pending.set(id, k - 1);
      }
      for (const id of c.tomb) tagAt(st, s, id);
      for (const id of s.tomb) c.tomb.add(id);
    }
    for (const id of [...s.has]) if (knowsDead(st, s.tomb, id, st.bundles.get(id))) s.has.delete(id);
    for (const id of [...c.dev]) if (knowsDead(st, c.tomb, id, st.bundles.get(id))) c.dev.delete(id);
    // Count where each bundle has been seen (the courier's own estimate of how common it is).
    for (const id of s.has) c.seen.set(id, (c.seen.get(id) || 0) + 1);
    // 1. Take what is mine.
    for (const id of s.has) {
      const b = st.bundles.get(id);
      if (b.dst === c.i) deliver(st, c, b, s);
    }
    // 2. Leave what the site lacks: my own outgoing always; others' unless I am a free rider.
    const give = [...c.out, ...(c.role === 'free' || c.role === 'wipe' ? [] : c.dev)];
    give.sort((a, b) => score(st, c, st.bundles.get(a)) - score(st, c, st.bundles.get(b)));
    for (const id of give) {
      if (s.has.has(id)) continue;
      const b = st.bundles.get(id);
      if (makeRoom(st, s, b)) {
        s.has.add(id);
        if (b.first === undefined) b.first = s.i;
        c.out.delete(id);
      }
    }
    // Junk from flooders.
    if (c.role === 'flood') {
      const n = o.stamps ? (st.R() < o.junkPerVisit * o.stampCost ? 1 : 0) : o.junkPerVisit;
      for (let k = 0; k < n; k++) {
        const j = newBundle(st, c.i, -1, true);
        if (o.stamps) j.stamped = true; // they paid for this one
        if (makeRoom(st, s, j)) s.has.add(j.id);
      }
    }
    // A wiper erases the drop (not a tower: a kiosk's disk isn't theirs to reach).
    if (c.role === 'wipe' && !s.tower && st.R() < o.wipeChance) { s.has.clear(); st.wipes++; }
    // 3. Choose what to carry from everything here and everything held.
    if (c.role !== 'free' && c.role !== 'wipe') {
      const pool = new Set([...c.dev, ...s.has]);
      const ranked = [...pool].filter(id => {
        const b = st.bundles.get(id);
        return !b.done && b.dst !== c.i && !knowsDead(st, c.tomb, id, b);
      }).sort((a, b) => score(st, c, st.bundles.get(a)) - score(st, c, st.bundles.get(b)));
      c.dev = new Set(ranked.slice(0, o.deviceCap));
    }
  }

  function towerBackhaul(st) {
    const k = st.o.backhaul;
    if (!k) return;
    const towers = st.sites.filter(s => s.tower);
    for (const t of towers) {
      if (st.o.tombstones) for (const u of towers) for (const id of u.tomb) t.tomb.add(id);
      let n = 0;
      for (const u of towers) {
        if (u === t) continue;
        for (const id of u.has) {
          if (n >= k) break;
          if (t.has.has(id)) continue;
          const b = st.bundles.get(id);
          if (knowsDead(st, t.tomb, id, b)) continue;
          if (st.o.stamps && !b.stamped) continue;
          if (makeRoom(st, t, b)) { t.has.add(id); n++; }
        }
      }
    }
  }

  function step(st) {
    const o = st.o, R = st.R;
    st.t++;
    // New honest messages: written on the sender's handheld, left at their next stop.
    let m = o.rate;
    while (m > 0) {
      if (R() < Math.min(1, m)) {
        const a = Math.floor(R() * o.couriers);
        let b = Math.floor(R() * (o.couriers - 1));
        if (b >= a) b++;
        st.couriers[a].out.add(newBundle(st, a, b, false).id);
      }
      m -= 1;
    }
    for (const c of st.couriers) {
      const dx = c.target.x - c.x, dy = c.target.y - c.y, d = Math.hypot(dx, dy);
      if (d <= o.speed) {
        c.x = c.target.x; c.y = c.target.y;
        c.at = c.target;
        sync(st, c, c.target);
        c.target = R() < 0.1 ? st.sites[Math.floor(R() * st.sites.length)] : c.fav[Math.floor(R() * c.fav.length)];
      } else {
        c.x += dx / d * o.speed; c.y += dy / d * o.speed; c.at = null;
      }
    }
    towerBackhaul(st);
    if (st.t % 20 === 0) st.series.push(snapshot(st));
  }

  function snapshot(st) {
    let used = 0, junk = 0, copies = 0;
    for (const s of st.sites) for (const id of s.has) {
      used++;
      if (st.bundles.get(id).junk) junk++;
    }
    for (const c of st.couriers) copies += c.dev.size;
    // Delivery ratio of messages old enough to have had a fair chance (made > life/2 ago).
    let fair = 0, fairDone = 0;
    const cut = st.t - st.o.life / 2;
    for (const b of st.bundles.values()) {
      if (b.junk || b.born > cut) continue;
      fair++;
      if (b.done) fairDone++;
    }
    return {
      t: st.t,
      deliveredPct: fair ? 100 * fairDone / fair : 0,
      medianLat: median(st.lats),
      junkPct: used ? 100 * junk / used : 0,
      stored: used,
      carried: copies,
    };
  }

  function median(a) {
    if (!a.length) return 0;
    const s = [...a].sort((x, y) => x - y);
    return s[Math.floor(s.length / 2)];
  }

  // Fate of honest bundles' fate, split by recipient role: do free riders get their mail as well as carriers?
  function byRole(st) {
    const r = {};
    const cut = st.t - st.o.life;
    for (const b of st.bundles.values()) {
      if (b.junk || b.born > cut) continue;
      const role = st.couriers[b.dst].role;
      r[role] = r[role] || { n: 0, done: 0 };
      r[role].n++;
      if (b.done) r[role].done++;
    }
    for (const k in r) r[k].pct = 100 * r[k].done / r[k].n;
    return r;
  }

  // What watchers at some drops learn from delivery tags. Linked: the drop a bundle was first left at and the drop its tag first
  // appeared at are both watched (so "someone who uses A wrote to someone who uses B"). Pinpointed: the tag appeared, watched, at the
  // very drop where the recipient opened the bundle, so the watcher saw the moment of pickup.
  function watch(st) {
    let n = 0, linked = 0, pinned = 0;
    const w = i => st.sites[i] && st.sites[i].watched;
    for (const b of st.bundles.values()) {
      if (b.junk || !b.done) continue;
      n++;
      if (b.tagSite !== undefined && b.first !== undefined && w(b.first) && w(b.tagSite)) linked++;
      if (b.tagSite !== undefined && b.tagSite === b.pickup && w(b.tagSite)) pinned++;
    }
    return { linkedPct: n ? 100 * linked / n : 0, pinnedPct: n ? 100 * pinned / n : 0 };
  }

  function run(opts) {
    const st = create(opts);
    while (st.t < st.o.ticks) step(st);
    const last = snapshot(st);
    return Object.assign(last, { byRole: byRole(st), evicted: st.evicted, made: st.made, junkMade: st.junkMade, wipes: st.wipes }, watch(st));
  }

  const api = { DEFAULTS, create, step, snapshot, run, byRole, watch };
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.SneakSim = api;
})(typeof globalThis !== 'undefined' ? globalThis : this);
