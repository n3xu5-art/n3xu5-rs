#!/usr/bin/env node
// Keeps docs/design/WEB-AND-APP.md honest: what the website serves and what the app asks for must
// each be on a line of its tables, so nobody adds a feature to one side without saying what the
// other side does.
//
// It also looks at names: a shared one (crates/core/src/words.rs) is used by both sides or is on a
// line, and a button with a name of its own is in the document, in quotes.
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

export const wordsIn = (source) => new Set([...source.matchAll(/^ {4}([A-Z][A-Z0-9_]*) = "/gm)].map((m) => m[1]));

/// The names that `source` takes from the shared ones: `words::NAME` in Rust, `w.NAME` or an import in a script.
export const usedIn = (source) => new Set([...source.matchAll(/\b(?:words::|w\.)([A-Z][A-Z0-9_]*)|import \{ ([\w, ]+) \} from '\/words\.mjs'/g)]
  .flatMap((m) => (m[1] ?? m[2]).split(', ')).filter((name) => name === name.toUpperCase()));

/// The buttons with a name of their own.
export const ownButtons = (source) => new Set([
  /\b(?:menu_)?button\((?:ui, )?"([^"]+)"/g, // The app: ui.button("lock"), main_button(ui, "make it").
  /<button[^>]*>([^<{]+)</g, // The website's pages.
  /^\s+(?:const list = |newItems\.push\()?\[+'([^']+)', /gm, // Drive's menus.
].flatMap((r) => [...source.matchAll(r)].map((m) => m[1].replace(/^[+← ]+|[ →…]+$/g, '')))
  .filter((name) => /[a-z]{2}/.test(name)));

export function names(doc, words, web, app) {
  const wrong = [];
  const [inWeb, inApp] = [usedIn(web), usedIn(app)];
  for (const name of words) {
    const [w, a] = [inWeb.has(name), inApp.has(name)];
    if (w === a && w) continue;
    if (!w && !a) wrong.push(`the word ${name} is not used`);
    else if (!doc.includes('`' + name + '`')) wrong.push(`only the ${w ? 'website' : 'app'} uses the word ${name}, and no line names it`);
  }
  for (const [side, source] of [['website', web], ['app', app]]) {
    for (const name of ownButtons(source)) {
      if (!doc.includes('"' + name + '"')) wrong.push(`the ${side} has a button "${name}", and the document does not name it`);
    }
  }
  return wrong;
}

/// Buttons and fields whose name starts with a capital letter (Nova, 2026-12-30: small letters). A question is a
/// sentence and keeps its capital.
export const capitals = (source) => [
  /<(?:button|summary|label)\b[^>]*>([A-Z][^<{]*)/g,
  /type=\\?"submit\\?"[^>]*?value=\\?"([A-Z][^"\\]*)/g,
].flatMap((r) => [...source.matchAll(r)].map((m) => m[1])).filter((name) => !/^(I|PGP|TV)\b|^Type |\?/.test(name));

/** Places in a style that name the left or the right. `start` and `end` turn around with the language. */
export const sides = (css) => css.split('\n').filter((l) => !l.includes('.fta>')) // A game board stays as it is.
  .flatMap((l) => [
    ...(l.match(/(?:(?:margin|padding|border)-|text-align: ?|float: ?|(?<=[;{ ]))(?:left|right)\b(?!-)/g) || []),
    ...[...l.matchAll(/(?:margin|padding):[^\s;}]+ ([^\s;}]+) [^\s;}]+ ([^\s;}]+)[;}]/g)].filter((m) => m[1] !== m[2]).map((m) => m[0]),
  ]);

export function check(doc, routes, asks, words = new Set()) {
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
      if (!routes.has(name) && !asks.has(name) && !words.has(name)) wrong.push(`"${what}" names ${name}, which is not there`);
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
  const words = wordsIn('words! {\n    SAVE = "save";\n    SEND = "send";\n}\n');
  const same = 'words::SAVE words::SEND';
  const byName = [
    ['', same, "import { SAVE, size } from '/words.mjs'; w.SEND", 0],
    ['', same, 'words::SAVE', 1],
    ['`SEND`', same, 'words::SAVE', 0],
    ['', 'words::SAVE', 'w.SAVE', 1],
    ['', same + ' <button id="x">+ sort</button>', same + ' ui.button("lock")', 2],
    ['"sort" "lock" "leave"', same + " <button>sort →</button>\n  ['leave', x]", same + ' main_button(ui, "lock")', 0],
  ];
  for (const [i, [text, web, app, count]] of byName.entries()) {
    const wrong = names(text, words, web, app);
    if (wrong.length !== count) throw new Error(`name case ${i}: expected ${count}, got ${JSON.stringify(wrong)}`);
  }
  const loud = capitals('<button>Save</button><label for="a">PGP key</label><summary>Who is it for?</summary><input type="submit" value="Go"><button>send</button>');
  if (loud.join() !== 'Save,Go') throw new Error('capitals: ' + loud);
  const turned = sides('a{margin-left:1em;left:0}b{text-align: right;margin:0 0 1em 2em}\nc{margin-inline-start:1em;margin:0 1em 2em 1em;text-align:start}.fta>ol{left:0}');
  if (turned.length !== 4) throw new Error('sides: ' + turned.join('|'));
  console.log(`web-and-app: ${cases.length + byName.length + 2} cases pass`);
}

if (process.argv.includes('--self-test')) selfTest();
else {
  const routes = routesIn(read('docs/ROUTES-RS.md'));
  const asks = asksIn(read('bins/n3xu5-app/src/work.rs'));
  if (!routes.size || !asks.size) throw new Error('found no routes or no Ask: the sources moved');
  const words = wordsIn(read('crates/core/src/words.rs'));
  if (!words.size) throw new Error('found no words: the source moved');
  const doc = read('docs/design/WEB-AND-APP.md');
  const all = (...files) => files.map(read).join('\n');
  const web = all('crates/web/templates/app/base.html', 'crates/web/templates/app/signin.html', ...['mail', 'mail_send', 'calendar', 'sealed_cal', 'drive', 'mod'].map((f) => `crates/web/src/apps/${f}.rs`),
    ...['drive', 'sealed-cal'].map((f) => `crates/web/static-pages/${f}.mjs`), 'static/js/mail.mjs');
  const app = all('bins/n3xu5-app/src/app.rs', ...['mod', 'start', 'mail', 'calendar', 'files'].map((f) => `bins/n3xu5-app/src/view/${f}.rs`));
  const wrong = [...check(doc, routes, asks, words), ...names(doc, words, web, app)];
  // Every page of ours; the sign-in button that we add to Jellyfin's own page follows Jellyfin.
  for (const dir of ['crates/web/src', 'crates/web/templates', 'crates/web/static-pages', 'static/js']) {
    for (const file of fs.readdirSync(new URL(dir, root), { recursive: true })) {
      if (!/\.(rs|html|m?js)$/.test(file) || /min\.m?js$/.test(file) || file.endsWith('media/signin.rs')) continue;
      for (const name of capitals(read(`${dir}/${file}`))) wrong.push(`${dir}/${file}: "${name}" starts with a capital letter; names use small letters`);
    }
  }
  for (const file of ['crates/web/templates/app/style.css', 'crates/web/templates/idp/base.html']) {
    for (const side of sides(read(file))) wrong.push(`${file}: "${side}" does not turn around for a language that reads from right to left; use start and end`);
  }
  for (const w of wrong) console.error('web-and-app: ' + w);
  if (wrong.length) process.exit(1);
  console.log(`web-and-app: ${routes.size} routes and ${asks.size} things that the app asks for are all on a line, and ${words.size} words have their place`);
}
