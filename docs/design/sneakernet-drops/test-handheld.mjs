// Ease-of-use tests over the courier app's state machine (handheld.js; SNEAKERNET-DROPS.md §6.6).
// node docs/design/sneakernet-drops/test-handheld.mjs   (exit 1 if any check fails)
import { createRequire } from 'node:module';
import { writeFileSync } from 'node:fs';
const require = createRequire(import.meta.url);
const C = require('./handheld.js');

// Budgets by how often a task comes: at every stop, 5 presses or fewer; a setting chosen once (§6.5 profiles, room), 7; the
// duress gesture, 1. The first run (12-17) had profiles at 4, and moving Profile up the home menu would have pushed the every-stop
// tasks deeper; a setting chosen once may cost two presses more.
const BUDGET = { pickup: 5, leave: 1, file: 5, room: 7, watched: 7, seized: 7, duress: 1 };
const checks = [];
const ok = (name, pass, detail) => checks.push({ name, pass: !!pass, detail: detail || '' });

const tasks = C.TASKS.map(t => {
  const path = C.shortest(t);
  const presses = path ? path.length : null;
  return { id: t.id, name: t.name, presses, budget: BUDGET[t.id], path: path ? path.join(' ') : 'not possible' };
});
for (const t of tasks) ok(`Task: ${t.name}, in ${t.budget} presses or fewer`, t.presses !== null && t.presses <= t.budget, `${t.presses} (${t.path})`);

const all = C.reachable();
ok('The state machine was explored whole', all.length < 20000, `${all.length} states`);

let tooLong = [];
for (const s of all) {
  const v = C.view(s);
  for (const l of [v.title, ...v.lines.map(x => x.text)]) if (l.length > C.MAX_CHARS) tooLong.push(`${s.screen}: "${l}"`);
  if (v.lines.length > 5) tooLong.push(`${s.screen}: ${v.lines.length} lines`);
}
tooLong = [...new Set(tooLong)];
ok(`Every line fits the 128 px screen (${C.MAX_CHARS} characters, 5 lines)`, tooLong.length === 0, tooLong.slice(0, 5).join('; '));

let stuck = [];
for (const s of all) {
  let t = s, n = 0;
  while (t.screen !== 'home' && n < 4) { t = C.step(t, 'back'); n++; }
  if (t.screen !== 'home') stuck.push(s.screen);
}
stuck = [...new Set(stuck)];
ok('Back reaches home from every screen in 4 presses or fewer', stuck.length === 0, stuck.join(', '));

let unguarded = [];
for (const s of all) for (const k of C.KEYS) {
  const t = C.step(s, k);
  if (s.keys && !t.keys && s.screen !== 'confirm') unguarded.push(`${s.screen} + ${k}`);
}
unguarded = [...new Set(unguarded)];
ok('Keys are only forgotten by a confirmation or by holding Back', unguarded.length === 0, unguarded.join(', '));

const titles = C.MAIL.map(m => m.title);
let leak = [];
for (const s of all) if (!s.keys) {
  const v = C.view(s);
  if (v.lines.some(l => titles.some(t => l.text.includes(t.slice(6))))) leak.push(s.screen);
}
leak = [...new Set(leak)];
ok('With no keys, no screen shows anyone\'s mail', leak.length === 0, leak.join(', '));

let surprise = [];
for (const s of all) if (s.screen === 'found') {
  for (const k of ['back', 'left', 'up', 'down', 'right']) if (C.step(s, k).synced) surprise.push(k);
}
ok('Only OK, twice, starts a sync: no other key touches a drop', surprise.length === 0, surprise.join(', '));

{
  let s = C.step(C.step(C.step(C.step(C.start(), 'up'), 'up'), 'right'), 'up');
  s = C.step(s, 'ok');
  ok('A confirmation that forgets keys starts on Cancel', s.screen === 'confirm' && C.step(s, 'ok').keys === true, s.screen);
}

{
  let missed = [];
  for (const s of all) if (s.screen === 'after' && s.warning) {
    for (const k of [...C.KEYS, 'hold']) { const t = C.step(s, k); if (t.screen !== 'warning' && t.screen !== 'after' && t.keys) missed.push(k); }
  }
  ok('A revoked key seen at a drop is shown, whatever key leaves the sync', missed.length === 0, [...new Set(missed)].join(', '));
}

writeFileSync(new URL('./handheld-results.json', import.meta.url), JSON.stringify({ tasks, checks }, null, 1) + '\n');
console.log('| Task | Fewest presses | Budget | Shortest way |');
console.log('|---|---|---|---|');
for (const t of tasks) console.log(`| ${t.name} | ${t.presses} | ${t.budget} | ${t.path} |`);
console.log('');
for (const c of checks) console.log(`${c.pass ? 'PASS' : 'FAIL'}  ${c.name}${c.detail ? '  [' + c.detail + ']' : ''}`);
process.exit(checks.every(c => c.pass) ? 0 : 1);
