#!/usr/bin/env node
// Keeps docs/design/WEB-AND-APP.md honest: what the website serves and what the app asks for must
// each be on a line of its tables, so nobody adds a feature to one side without saying what the
// other side does.
//
//   node scripts/web-and-app.mjs              exit 1 and say what is missing
//   node scripts/web-and-app.mjs --self-test  the rules, on small samples
import fs from 'node:fs';

const root = new URL('..', import.meta.url);
const read = (file) => fs.readFileSync(new URL(file, root), 'utf8');

const MEMBER = /^\/(api\/)?(mail|cal|drive|files|groups|settings|share)(\/|$)|^\/theme\.css$/;
// Signing in and out, scripts, and the catch-all of a page that is on a line already.
const NOT_A_FEATURE = /\/(login|logout)$|\.mjs$|\/\{\*rest\}$/;
const STATES = ['same', 'on purpose', 'gap'];

export function routesIn(table) {
  const all = [...table.matchAll(/^\| [A-Z]+ \| `([^`]+)` \|.*\| site \|$/gm)].map((m) => m[1].replace(/(.)\/$/, '$1'));
  return new Set(all.filter((r) => MEMBER.test(r) && !NOT_A_FEATURE.test(r)));
}

export function asksIn(source) {
  const body = /pub enum Ask \{\n([\s\S]*?)\n\}/.exec(source)?.[1] ?? '';
  return new Set([...body.matchAll(/^ {4}([A-Z]\w*)/gm)].map((m) => 'Ask::' + m[1]));
}

export function check(doc, routes, asks) {
  const wrong = [];
  const named = new Set();
  const lines = doc.split('\n').filter((l) => l.startsWith('| ') && l.split('|').length === 8);
  for (const l of lines) {
    const [what, web, app, state, next, code] = l.split('|').slice(1, 7).map((c) => c.trim());
    if (state === 'State') continue;
    if (!STATES.includes(state)) wrong.push(`"${what}": the state is "${state}", not one of: ${STATES.join(', ')}`);
    if (state !== 'same' && !next) wrong.push(`"${what}" is "${state}" and does not say what is next, or why`);
    if (state === 'same' && [web, app].some((s) => !s || s === 'none')) wrong.push(`"${what}" is "same", but one side has nothing`);
    for (const [, name] of code.matchAll(/`([^`]+)`/g)) {
      named.add(name);
      if (!routes.has(name) && !asks.has(name)) wrong.push(`"${what}" names ${name}, which is not there`);
    }
  }
  if (!lines.length) wrong.push('there are no tables');
  for (const name of [...routes, ...asks]) {
    if (!named.has(name)) wrong.push(`${name} is on no line: add it, and say what the other side does`);
  }
  return wrong;
}

function selfTest() {
  const head = '| | Website | App | State | Next, or why | Code |';
  const doc = (...rows) => [head, ...rows].join('\n');
  const routes = routesIn([
    '| ANY | `/mail/` | `web` | `x.rs:1` | site |', '| GET | `/mail/login` | `l` | `x.rs:2` | site |',
    '| GET | `/games` | `g` | `x.rs:3` | site |', '| GET | `/mail` | `web` | `x.rs:4` | idp |',
  ].join('\n'));
  const asks = asksIn('pub enum Ask {\n    /// Words.\n    Send {\n        to: String,\n    },\n    Letter(i64),\n}\n');
  const good = '| Mail | yes | yes | same | | `/mail` `Ask::Send` `Ask::Letter` |';
  const cases = [
    [[good], 0],
    [[], 4], // No table, and three names on no line.
    [[good.replace('`/mail` ', '')], 1],
    [[good.replace('same | |', 'nearly | W-1 |')], 1],
    [[good.replace('same', 'gap')], 1],
    [[good.replace('same | |', 'gap | W-1 |')], 0],
    [[good.replace('| yes | yes |', '| yes | none |')], 1],
    [[good, '| Old | yes | yes | same | | `/mail/old` `Ask::Old` |'], 2],
  ];
  for (const [i, [rows, count]] of cases.entries()) {
    const wrong = check(rows.length ? doc(...rows) : '', routes, asks);
    if (wrong.length !== count) throw new Error(`case ${i}: expected ${count}, got ${JSON.stringify(wrong)}`);
  }
  console.log(`web-and-app: ${cases.length} cases pass`);
}

if (process.argv.includes('--self-test')) selfTest();
else {
  const routes = routesIn(read('docs/ROUTES-RS.md'));
  const asks = asksIn(read('bins/n3xu5-app/src/work.rs'));
  if (!routes.size || !asks.size) throw new Error('found no routes or no Ask: the sources moved');
  const wrong = check(read('docs/design/WEB-AND-APP.md'), routes, asks);
  for (const w of wrong) console.error('web-and-app: ' + w);
  if (wrong.length) process.exit(1);
  console.log(`web-and-app: ${routes.size} routes and ${asks.size} things that the app asks for are all on a line`);
}
