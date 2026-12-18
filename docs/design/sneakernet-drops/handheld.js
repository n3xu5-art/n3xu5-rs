// The courier app's screens as a state machine (SNEAKERNET-DROPS.md §6.4), for the page (window.Courier) and for the
// ease-of-use tests (node test-handheld.mjs). Five buttons: up, down, left, right, ok; back is the sixth key; "hold" is Back held
// for three seconds. A state is plain JSON; step(state, key) gives the next one; view(state) gives what the 128 x 64 screen shows,
// as a title and up to five lines, which the page draws and the tests measure.
(function (root) {
  'use strict';

  const MAX_CHARS = 20; // Silkscreen at 8 px is 6 px a character: 20 fit in 128 px with a margin

  const MAIL = [
    { kind: 'note', title: 'note  from Sam', body: ['Well at the mill', 'is clean again.', 'Bring jugs Fri.'] },
    { kind: 'pub', title: 'pub   water map', body: ['Public, signed by', '"Ward 4 water"', '(not met). Map', 'on a real screen.'] },
    { kind: 'circ', title: 'circ  school wk3', body: ['Circle: teachers.', 'Lessons for week', '3, 12 pages.', 'Open on a screen.'] },
    { kind: 'file', title: 'file  plan.pdf 2M', body: ['From Ana (met).', 'plan.pdf, 2 MB.', 'Open on a real', 'screen.'] },
  ];
  const HOME = ['Read', 'Room for others', 'Profile', 'About this device'];
  const ROOM = ['All my room', 'Fair share', 'Only mine'];
  const PROFILES = ['Everyday', 'Watched', 'Seized-risk'];

  function start(over) {
    return Object.assign({
      screen: 'home', sel: 0, mode: 'reader', room: 1, profile: 0, keys: true,
      carrying: 142, forYou: 3, drop: null, synced: false, warning: false, open: 0,
    }, over || {});
  }

  // A drop is plugged in or tapped: the app goes to it, whatever was on the screen.
  function attach(state, drop) {
    return Object.assign({}, state, { screen: 'found', sel: 0, drop: drop || 'USB', synced: false });
  }

  const wrap = (n, len) => (n + len) % len;

  function step(s0, key) {
    const s = Object.assign({}, s0);
    const list = (len) => { if (key === 'up') s.sel = wrap(s.sel - 1, len); if (key === 'down') s.sel = wrap(s.sel + 1, len); };
    if (key === 'hold') {
      if (!s.keys) return s;
      return Object.assign(s, { screen: 'forgot', keys: false, mode: 'courier', forYou: 0, sel: 0 });
    }
    switch (s.screen) {
      case 'home':
        list(HOME.length);
        if (key === 'ok' || key === 'right') {
          if (s.sel === 0) Object.assign(s, { screen: s.keys ? 'read' : 'nokeys', sel: 0 });
          else if (s.sel === 1) Object.assign(s, { screen: 'room', sel: s.room });
          else if (s.sel === 2) Object.assign(s, { screen: 'profile', sel: s.profile });
          else Object.assign(s, { screen: 'about', sel: 0 });
        }
        break;
      case 'found':
        if (key === 'ok') s.screen = 'before';
        if (key === 'back' || key === 'left') Object.assign(s, { screen: 'home', drop: null, sel: 0 });
        break;
      case 'before':
        if (key === 'ok') Object.assign(s, { screen: 'after', synced: true, carrying: s.carrying + (s.room === 2 ? 0 : 41) - 12, forYou: s.keys ? s.forYou + 2 : 0, warning: true });
        if (key === 'back' || key === 'left') s.screen = 'found';
        break;
      case 'after':
        if (key === 'ok' || key === 'right') Object.assign(s, { screen: s.warning ? 'warning' : 'home', sel: 0 });
        // A revocation seen on this drop is shown before anything else, whichever way the person leaves this screen (the first
        // ease-of-use run, 12-17, found Left skipped it).
        if (key === 'back' || key === 'left') Object.assign(s, { screen: s.warning ? 'warning' : 'home', drop: null, sel: 0 });
        break;
      case 'warning':
        if (key === 'ok' || key === 'back' || key === 'left' || key === 'right') Object.assign(s, { screen: s.keys ? 'read' : 'home', warning: false, sel: 0 });
        break;
      case 'read':
        list(MAIL.length);
        if (key === 'ok' || key === 'right') Object.assign(s, { screen: 'item', open: s.sel });
        if (key === 'back' || key === 'left') Object.assign(s, { screen: 'home', sel: 0 });
        break;
      case 'item':
        if (key === 'back' || key === 'left' || key === 'ok') Object.assign(s, { screen: 'read', sel: s.open });
        break;
      case 'room':
        list(ROOM.length);
        if (key === 'ok') Object.assign(s, { room: s.sel, screen: s.sel === 2 ? 'roomcost' : 'home', sel: s.sel === 2 ? 0 : 1 });
        if (key === 'back' || key === 'left') Object.assign(s, { screen: 'home', sel: 1 });
        break;
      case 'roomcost':
        if (key === 'ok' || key === 'back' || key === 'left') Object.assign(s, { screen: 'home', sel: 1 });
        break;
      case 'profile':
        list(PROFILES.length);
        if (key === 'ok') {
          if (s.sel === 2 && s.keys) Object.assign(s, { screen: 'confirm', sel: 1 });
          else Object.assign(s, { profile: s.sel, screen: 'home', sel: 2 });
        }
        if (key === 'back' || key === 'left') Object.assign(s, { screen: 'home', sel: 2 });
        break;
      case 'confirm':
        list(2);
        if (key === 'ok') {
          if (s.sel === 0) Object.assign(s, { profile: 2, keys: false, mode: 'courier', forYou: 0, screen: 'home', sel: 2 });
          else Object.assign(s, { screen: 'profile', sel: s.profile });
        }
        if (key === 'back' || key === 'left') Object.assign(s, { screen: 'profile', sel: s.profile });
        break;
      case 'nokeys': case 'about': case 'forgot':
        if (key === 'ok' || key === 'back' || key === 'left') Object.assign(s, { screen: 'home', sel: 0 });
        break;
    }
    return s;
  }

  const L = (text, inv) => ({ text, inv: !!inv });
  const menu = (items, sel, marks) => items.map((t, i) => L((i === sel ? '>' : ' ') + (marks ? (marks[i] ? '(o)' : '( )') : '') + ' ' + t, i === sel));

  function view(s) {
    switch (s.screen) {
      case 'home': return { title: s.mode === 'reader' ? 'COURIER  reader' : 'COURIER  courier', lines: [
        L(`carrying ${s.carrying}`), L(s.keys ? `${s.forYou} for you` : 'no keys: carry only'),
        ...menu(HOME, s.sel).slice(Math.max(0, s.sel - 2), Math.max(0, s.sel - 2) + 3)] };
      case 'found': return { title: s.drop === 'TOWER' ? 'TOWER: PLUGGED IN' : `${s.drop} DROP`, lines: [L('311 bundles'), L('asks postage 20'), L(''), L('OK sync  < leave', false)], hint: 'OK syncs. Back leaves without touching it.' };
      case 'before': return { title: 'SYNC', lines: [L(s.keys ? 'yours 2  public 14' : 'no keys: carry only'), L('circle 3 sealed 292'), L(`take ${s.room === 2 ? 0 : 41}  leave 87`), L(s.room === 2 ? 'room: only mine' : 'room: fair share'), L('OK go   < back')] };
      case 'after': return { title: 'DONE', lines: [L(`took ${s.room === 2 ? 0 : 41}  left 87`), L('dropped 12 expired'), L('tags 3 new'), L('drop full:'), L('9 left behind')] };
      case 'warning': return { title: '! REVOKED KEY SEEN', lines: [L('stop writing to'), L('Sam (old key).'), L('Sam\'s new key'), L('comes by contact.'), L('OK understood')] };
      case 'read': return { title: `READ  ${MAIL.length}`, lines: MAIL.map((m, i) => L((i === s.sel ? '>' : ' ') + m.title.slice(0, MAX_CHARS - 1), i === s.sel)) };
      case 'item': return { title: MAIL[s.open].title.split(/\s+/)[0].toUpperCase(), lines: MAIL[s.open].body.map(t => L(t)) };
      case 'room': return { title: 'ROOM FOR OTHERS', lines: menu(ROOM, s.sel, ROOM.map((_, i) => i === s.room)).map(l => L(l.text.slice(0, MAX_CHARS), l.inv)) };
      case 'roomcost': return { title: 'ONLY MINE', lines: [L('Your mail still'), L('comes. Everyone\'s'), L('is ~11 pts slower'), L('to arrive. OK')] };
      case 'profile': return { title: 'PROFILE', lines: menu(PROFILES, s.sel, PROFILES.map((_, i) => i === s.profile)) };
      case 'confirm': return { title: 'SEIZED-RISK', lines: [L('Forgets keys here.'), L('Read on another'), L('device after.'), ...menu(['Forget keys', 'Cancel'], s.sel)] };
      case 'nokeys': return { title: 'NO KEYS HERE', lines: [L('This device only'), L('carries. Read on'), L('your phone or'), L('laptop. OK')] };
      case 'about': return { title: 'ABOUT', lines: [L('courier 0.1'), L('keys: ' + (s.keys ? 'X25519' : 'none')), L('not post-quantum'), L('OK back')] };
      case 'forgot': return { title: 'KEYS FORGOTTEN', lines: [L('Now a courier:'), L('carries, reads'), L('nothing. OK')] };
      default: return { title: '?', lines: [] };
    }
  }

  const KEYS = ['up', 'down', 'left', 'right', 'ok', 'back'];

  // Each task: where it starts, how to tell it's done, and whether the shortest way must use the hold gesture.
  const TASKS = [
    { id: 'pickup', name: 'Pick up your mail at a drop and read the note from Sam', from: () => attach(start(), 'USB'), done: s => s.screen === 'item' && s.open === 0 && s.synced },
    { id: 'leave', name: 'A drop feels wrong: leave without touching it', from: () => attach(start(), 'USB'), done: s => s.screen === 'home' && !s.synced && !s.drop },
    { id: 'room', name: 'Carry only your own bundles', from: () => start(), done: s => s.room === 2 && s.screen === 'home' },
    { id: 'watched', name: 'Switch to the Watched profile', from: () => start(), done: s => s.profile === 1 && s.screen === 'home' },
    { id: 'seized', name: 'Switch to Seized-risk (forgets keys, with a confirmation)', from: () => start(), done: s => s.profile === 2 && !s.keys },
    { id: 'duress', name: 'Forget keys now, from any screen', from: () => step(step(start(), 'ok'), 'down'), done: s => !s.keys, hold: true },
    { id: 'file', name: 'Find the file Ana sent', from: () => start(), done: s => s.screen === 'item' && s.open === 3 },
  ];

  const key = s => JSON.stringify(s);
  // Fewest presses from a task's start to done (breadth-first over every key; "hold" counts as one press).
  function shortest(task, maxDepth) {
    const s0 = task.from();
    const keys = task.hold ? [...KEYS, 'hold'] : KEYS;
    let frontier = [[s0, []]];
    const seen = new Set([key(s0)]);
    for (let d = 0; d <= (maxDepth || 14); d++) {
      const next = [];
      for (const [s, path] of frontier) {
        if (task.done(s)) return path;
        for (const k of keys) {
          const t = step(s, k);
          const id = key(t);
          if (!seen.has(id)) { seen.add(id); next.push([t, [...path, k]]); }
        }
      }
      frontier = next;
    }
    return null;
  }

  // Every state reachable from home and from an attached drop, for the checks that hold everywhere.
  function reachable() {
    const out = new Map();
    const queue = [start(), attach(start(), 'USB'), attach(start(), 'NFC'), attach(start({ keys: false, mode: 'courier', forYou: 0 }), 'USB')];
    while (queue.length) {
      const s = queue.shift();
      const id = key(s);
      if (out.has(id)) continue;
      out.set(id, s);
      if (out.size > 20000) break;
      for (const k of [...KEYS, 'hold']) queue.push(step(s, k));
    }
    return [...out.values()];
  }

  const api = { MAX_CHARS, MAIL, KEYS, TASKS, start, attach, step, view, shortest, reachable };
  if (typeof module === 'object' && module.exports) module.exports = api;
  else root.Courier = api;
})(typeof globalThis !== 'undefined' ? globalThis : this);
