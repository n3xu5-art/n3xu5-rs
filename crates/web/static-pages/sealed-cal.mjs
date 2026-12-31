import * as w from '/words.mjs';
import { b64urlEncode, decryptBlob, encryptBlob, udkAesGcm } from '/udk.mjs';
// A member's own calendar, sealed in this browser (`apps/sealed_cal.rs`, OPERATOR-BLIND.md §3).
// An event is JSON with its times and repeats inside, padded, and encrypted under the member's
// data key exactly as file names are.
const PAD = 512;
const FIELDS = ['title', 'descr', 'location', 'starts_at', 'ends_at', 'chat_url', 'type', 'duration_minutes', 'recurrence'];
const bytes = s => Uint8Array.from(atob(s.replace(/-/g, '+').replace(/_/g, '/')), c => c.charCodeAt(0));

export async function sealEvent(key, ev) {
  const json = new TextEncoder().encode(JSON.stringify(ev));
  const padded = new Uint8Array(Math.ceil(json.length / PAD) * PAD).fill(32);
  padded.set(json);
  return b64urlEncode(await encryptBlob(key, padded));
}
export async function openEvent(key, body) {
  const open = await decryptBlob(key, bytes(body)).catch(() => { throw new Error('it won\'t open with your key'); });
  return JSON.parse(new TextDecoder().decode(open));
}
export const kept = ev => Object.fromEntries(FIELDS.filter(f => ev[f] != null && ev[f] !== '').map(f => [f, ev[f]]));

// What a clock in `zone` shows at a moment, both in seconds, as if that clock were UTC.
function clock(zone) {
  const f = new Intl.DateTimeFormat('en-US-u-ca-gregory-nu-latn', {
    timeZone: zone, hourCycle: 'h23', year: 'numeric', month: 'numeric', day: 'numeric', hour: 'numeric', minute: 'numeric', second: 'numeric',
  });
  return at => {
    const p = Object.fromEntries(f.formatToParts(at * 1000).map(x => [x.type, Number(x.value)]));
    return Date.UTC(p.year, p.month - 1, p.day, p.hour, p.minute, p.second) / 1000;
  };
}
// The moment when it shows that. A time that the clocks jump over is an hour later, and of two the
// first counts (`crates/core/src/when.rs`).
function moment(shows, u) {
  const off = at => shows(at) - at;
  const before = off(u - 86400), after = off(u + 86400);
  return off(u - before) !== before && off(u - after) === after ? u - after : u - before;
}
const HERE = () => Intl.DateTimeFormat().resolvedOptions().timeZone;

// Every time `ev` happens that overlaps [from, to], in seconds. Each repeat follows from the one
// before, as on /cal, and keeps its clock time in `zone`, summer and winter.
export function occurrences(ev, from, to, zone = HERE()) {
  const lasts = Math.max(0, (ev.ends_at || ev.starts_at) - ev.starts_at);
  const step = { daily: [0, 0, 1], weekly: [0, 0, 7], monthly: [0, 1, 0], 'full-moon': [0, 1, 0], 'new-moon': [0, 1, 0], yearly: [1, 0, 0] }[ev.recurrence];
  const shows = clock(zone);
  const day = new Date(shows(ev.starts_at) * 1000);
  const out = [];
  for (let at = ev.starts_at; at <= to;) {
    if (at + lasts >= from) out.push({ ...ev, starts_at: at, ends_at: ev.ends_at ? at + lasts : null });
    if (!step) break;
    day.setUTCFullYear(day.getUTCFullYear() + step[0], day.getUTCMonth() + step[1], day.getUTCDate() + step[2]);
    at = moment(shows, day / 1000);
  }
  return out;
}

async function call(path, body) {
  const r = await fetch(path, body && { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
  const j = await r.json().catch(() => ({}));
  if (!r.ok) throw new Error(j.error || 'the server refused (' + r.status + ')');
  return j;
}
const byId = id => document.getElementById('sc-' + id);
const el = (tag, text, cls) => { const e = document.createElement(tag); if (text) e.textContent = text; if (cls) e.className = cls; return e; };

async function start() {
  // Before the key, since this is for someone who has lost it.
  byId('drop')?.addEventListener('click', async () => {
    if (!confirm('Delete every sealed event for good, and stop sealing?')) return;
    try { await call('/api/cal/sealed/turn', { on: false, drop: true }); location.reload(); }
    catch (e) { byId('state').textContent = e.message; }
  });
  const { whenUnlocked } = await import('/unlock.mjs');
  await whenUnlocked();
  const key = await udkAesGcm();
  const now = new Date();
  // The month of /cal gives the month that it showed.
  const asked = /^#(\d{4})-(\d\d?)$/.exec(location.hash);
  let y = asked ? Number(asked[1]) : now.getFullYear(), m = asked ? asked[2] - 1 : now.getMonth();
  let mine = new Map();
  let editing = null;
  let warn = '';
  const state = byId('state');
  // One at a time, in the order asked.
  let last = Promise.resolve();
  const run = act => last = last.then(async () => {
    state.className = 'hint'; state.textContent = '...';
    try { const said = await act(); state.textContent = warn || said || ''; state.className = warn ? 'err' : 'ok'; }
    catch (e) { state.textContent = e.message; state.className = 'err'; }
  });
  const month = () => [new Date(y, m, 1) / 1000, new Date(y, m + 1, 1) / 1000 - 1];
  const load = () => { const [from, to] = month(); return call(`/api/cal/sealed?from=${from}&to=${to}`); };

  // Finish what a closed browser left half done: in the open while on, or sealed while off. One
  // that won't go stays where it is, and the rest go on.
  async function settle(got) {
    const stuck = [];
    for (const x of got.on ? got.open : got.sealed) {
      try {
        if (got.on) await call('/api/cal/sealed/put', { body: await sealEvent(key, kept(x.event)), was: { id: x.event.id, seen: x.seen } });
        else await call('/api/cal/sealed/out', { id: x.id, event: await openEvent(key, x.body) });
      } catch (e) { stuck.push(e); }
    }
    return stuck;
  }
  const button = (text, act) => { const b = el('button', text); b.type = 'button'; b.addEventListener('click', act); return b; };
  const remove = (id, what) => { if (confirm(`Delete ${what}?`)) run(async () => { await call('/api/cal/sealed/out', { id }); await show(); return 'deleted'; }); };
  const events = n => n + (n === 1 ? ' event' : ' events');
  async function show() {
    let got = await load();
    const stuck = await settle(got);
    if ((got.on ? got.open : got.sealed).length) got = await load();
    byId('off').hidden = got.on; byId('on').hidden = !got.on;
    warn = stuck.length && (`${events(stuck.length)} couldn't be ${got.on ? 'sealed and is still stored as typed' : 'moved back and is still sealed'}. Open the page again to retry. (${stuck[0].message})`);
    if (!got.on) return;
    mine = new Map();
    const lost = [];
    for (const { id, body } of got.sealed) await openEvent(key, body).then(ev => mine.set(id, ev), () => { lost.push(id); });
    const [from, to] = month();
    const all = [...mine].flatMap(([id, ev]) => occurrences(ev, from, to).map(o => ({ ...o, id, badge: 'sealed' })))
      .concat(got.open.flatMap(({ event }) => occurrences(event, from, to).map(o => ({ ...o, id: 0, badge: 'not sealed yet' }))), got.others);
    all.sort((a, b) => a.starts_at - b.starts_at);
    byId('month').textContent = new Date(y, m, 1).toLocaleDateString(undefined, { month: 'long', year: 'numeric' });
    byId('zone').textContent = 'Times are this browser\'s, ' + Intl.DateTimeFormat().resolvedOptions().timeZone + '. Sealed events are marked; the rest are your projects\', public or shared.';
    const list = byId('list');
    list.textContent = '';
    for (const id of lost) {
      const p = el('p', 'One event won\'t open with your key. ', 'err');
      p.append(button('delete it', () => remove(id, 'an event that won\'t open')));
      list.append(p);
    }
    if (!all.length) list.append(el('p', 'nothing this month.', 'hint'));
    let day = '';
    for (const o of all) {
      const at = new Date(o.starts_at * 1000), end = o.ends_at && new Date(o.ends_at * 1000);
      const d = at.toLocaleDateString(undefined, { weekday: 'long', day: 'numeric', month: 'long' });
      if (d !== day) list.append(el('h2', day = d));
      const card = el('div', '', 'panel event-card');
      const head = el('div', '', 'event-head');
      head.append(el('strong', o.title), ' ', el('span', o.badge || o.calendar || 'not sealed', 'badge'));
      const time = x => x.toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' });
      const until = end ? ' – ' + (end.toDateString() === at.toDateString() ? '' : end.toLocaleDateString() + ' ') + time(end) : '';
      card.append(head, el('span', time(at) + until + (o.location ? ' · ' + o.location : '') + (o.recurrence ? ' · ' + o.recurrence : ''), 'hint'));
      if (o.descr) { const p = el('p', o.descr); p.style.whiteSpace = 'pre-wrap'; card.append(p); }
      if (/^https?:\/\//i.test(o.chat_url)) { const a = el('a', 'join chat →'); a.href = o.chat_url; a.rel = 'noreferrer'; const p = el('p'); p.append(a); card.append(p); }
      if (o.badge === 'sealed') {
        const p = el('p');
        p.append(button(w.CHANGE, () => edit(o.id)), ' ', button(w.DELETE, () => remove(o.id, `"${o.title}"${o.recurrence ? ' and all its repeats' : ''}`)));
        card.append(p);
      }
      list.append(card);
    }
  }
  const local = s => { const d = new Date(s * 1000); return new Date(d - d.getTimezoneOffset() * 60000).toISOString().slice(0, 16); };
  function edit(id) {
    editing = id;
    const ev = mine.get(id) || {};
    byId('form-head').textContent = id ? w.CHANGE : w.NEW_EVENT;
    for (const f of ['title', 'location', 'descr']) byId(f).value = ev[f] || '';
    byId('chat').value = ev.chat_url || '';
    byId('starts').value = ev.starts_at ? local(ev.starts_at) : '';
    byId('ends').value = ev.ends_at ? local(ev.ends_at) : '';
    const repeats = byId('repeats');
    if (ev.recurrence && ![...repeats.options].some(o => o.value === ev.recurrence)) repeats.append(new Option(ev.recurrence));
    repeats.value = ev.recurrence || '';
    byId('form').hidden = false;
    byId('title').focus();
  }
  byId('form').addEventListener('submit', e => {
    e.preventDefault();
    run(async () => {
      if (byId('form').hidden) return 'saved, sealed'; // pressed twice
      const secs = f => byId(f).value ? Math.floor(new Date(byId(f).value) / 1000) : null;
      const ev = kept({ ...mine.get(editing), title: byId('title').value, location: byId('location').value, descr: byId('descr').value, chat_url: byId('chat').value, starts_at: secs('starts'), ends_at: secs('ends'), recurrence: byId('repeats').value });
      if (ev.ends_at && ev.ends_at < ev.starts_at) throw new Error('it ends before it starts');
      await call('/api/cal/sealed/put', { body: await sealEvent(key, ev), ...(editing ? { id: editing } : {}) });
      byId('form').hidden = true;
      const at = new Date(ev.starts_at * 1000);
      if (!editing) { y = at.getFullYear(); m = at.getMonth(); }
      await show();
      return 'saved, sealed';
    });
  });
  const go = by => run(async () => { const d = new Date(y, m + by, 1); y = d.getFullYear(); m = d.getMonth(); await show(); });
  byId('back').addEventListener('click', () => go(-1));
  byId('next').addEventListener('click', () => go(1));
  byId('new').addEventListener('click', () => edit(null));
  byId('cancel').addEventListener('click', () => { byId('form').hidden = true; });
  byId('on-go').addEventListener('click', () => run(async () => { await call('/api/cal/sealed/turn', { on: true }); await show(); return 'Your calendar is sealed.'; }));
  byId('off-go').addEventListener('click', () => run(async () => { await call('/api/cal/sealed/turn', { on: false }); await show(); return 'Your calendar is the ordinary one again.'; }));
  await run(show);
}

// The member's sealed events in the month of /cal, each in its day, in that page's time zone.
export function place(events, days, to, zone) {
  return events.flatMap(ev => occurrences(ev, days[0], to, zone))
    .filter(o => o.starts_at >= days[0])
    .map(o => ({ title: o.title, at: o.starts_at, day: days.findLastIndex(d => d <= o.starts_at) }));
}
async function inMonth(box) {
  const { zone, month, to } = box.dataset;
  const its = (a, at) => {
    const d = new Date(clock(zone)(at) * 1000);
    a.href = `/cal/sealed#${d.getUTCFullYear()}-${d.getUTCMonth() + 1}`;
    return a;
  };
  const say = (text, cls) => {
    const a = its(el('a', 'open your sealed calendar →'), Number(month));
    box.replaceChildren(text + ' ', a);
    box.className = cls; box.hidden = false;
  };
  try {
    const { whenUnlocked } = await import('/unlock.mjs');
    await whenUnlocked();
    const key = await udkAesGcm();
    const heads = [...document.querySelectorAll('.cal-grid .dn')];
    const days = heads.map(h => Number(h.dataset.unix));
    const { sealed } = await call(`/api/cal/sealed?from=${days[0]}&to=${days[0]}`);
    const open = await Promise.all(sealed.map(x => openEvent(key, x.body).catch(() => null)));
    const lost = open.filter(ev => !ev).length;
    for (const { title, at, day } of place(open.filter(Boolean), days, Number(to), zone)) {
      const cell = heads[day].parentElement;
      const a = its(el('a', title, 'de'), at);
      a.dir = 'auto'; a.title = title; a.dataset.at = at;
      cell.insertBefore(a, [...cell.querySelectorAll('.de')].find(e => e.dataset.at > at) || null);
    }
    if (lost) say(lost + (lost === 1 ? ' sealed event does' : ' sealed events do') + ' not open with your key.', 'err');
    else say('Your sealed events are in this month too. This server cannot read them.', 'note');
  } catch (e) { say('Your sealed events are not on this page: ' + e.message + '.', 'err'); }
}
if (typeof document !== 'undefined') {
  if (byId('state')) start();
  const box = document.getElementById('cal-sealed');
  if (box) inMonth(box);
}
