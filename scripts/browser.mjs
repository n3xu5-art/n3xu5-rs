#!/usr/bin/env node
// Uses mail, Drive and the calendar in a real browser, as a member does (docs/design/WEB-AND-APP.md §4).
//
//   node scripts/browser.mjs <playground> <firefox|chrome> <on|off> [folder for pictures]
//
// `off` is a browser with scripts, web fonts and SVG off, near Tor Browser's "Safest" level.
// It speaks WebDriver itself, so it needs only Node, the browser and its driver
// (`geckodriver` or `chromedriver`). The playground is `cargo build -p n3xu5-app --example playground`.
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const [playground, browser, scripts, pictures] = process.argv.slice(2);
const SITE = 'http://127.0.0.2:8099';
const IDP = 'http://127.0.0.1:8099';
const HANDLE = 'carol';
const PASSWORD = 'correct-horse-battery';
const js = scripts === 'on';
const PORT = 9515;
const pause = (ms) => new Promise((done) => setTimeout(done, ms));
const children = [];
const start = (command, args) => {
  // Not in UTC, so a day in the wrong zone shows.
  const env = { ...process.env, TZ: 'America/New_York' };
  const child = spawn(command, args, { stdio: ['ignore', 'ignore', 'inherit'], env });
  child.on('error', (e) => { console.error(command, e.message); process.exit(1); });
  children.push(child);
};
process.on('exit', () => children.forEach((c) => c.kill()));

async function until(what, fn, seconds = 30) {
  let last;
  for (const end = Date.now() + seconds * 1000; Date.now() < end; await pause(200)) {
    try { const got = await fn(); if (got) return got; } catch (e) { last = e.message; }
  }
  throw new Error(`waited ${seconds} s for ${what}${last ? ': ' + last : ''}`);
}

// ── WebDriver ───────────────────────────────────────────────────────────────────────────

const FIREFOX = {
  // Test addresses on this computer count as safe, as `https` does.
  'dom.securecontext.allowlist': '127.0.0.1,127.0.0.2',
  ...(js ? {} : { 'javascript.enabled': false, 'gfx.downloadable_fonts.enabled': false, 'svg.disabled': true }),
};
const WANTED = browser === 'firefox'
  ? { browserName: 'firefox', 'moz:firefoxOptions': { args: ['-headless', '--width=1100', '--height=800'], prefs: FIREFOX } }
  : {
    browserName: 'chrome',
    'goog:chromeOptions': {
      args: ['--headless=new', '--window-size=1100,800'],
      prefs: js ? {} : { 'profile.managed_default_content_settings.javascript': 2 },
    },
  };
let session = '';
async function wd(method, at, body) {
  const r = await fetch(`http://127.0.0.1:${PORT}/session${session}${at}`, {
    method, body: method === 'POST' ? JSON.stringify(body ?? {}) : undefined, headers: { 'content-type': 'application/json' },
  });
  const { value } = await r.json();
  if (!r.ok) throw new Error(`${value.error}: ${value.message}`.split('\n')[0]);
  return value;
}
const ID = 'element-6066-11e4-a52e-4f735466cecf';
const all = async (css, inside = '') =>
  (await wd('POST', `${inside && '/element/' + inside}/elements`, { using: 'css selector', value: css })).map((e) => e[ID]);
const text = (id) => wd('GET', `/element/${id}/text`);
const shown = (id) => wd('GET', `/element/${id}/displayed`);
const name = (id) => wd('GET', `/element/${id}/computedlabel`);
const click = (id) => wd('POST', `/element/${id}/click`);
const type = (id, words) => wd('POST', `/element/${id}/value`, { text: words });
const go = (url) => wd('POST', '/url', { url });
const one = (css) => until(css, async () => { for (const e of await all(css)) if (await shown(e)) return e; });
const CONTROLS = 'button, a[href], summary, input[type=submit]';
/** The control that a person sees and that a screen reader calls `label`. */
const control = (label, css = CONTROLS) => until(`"${label}"`, async () => {
  for (const e of await all(css)) if (await shown(e) && (await name(e)).trim() === label) return e;
});
/** On a small screen, nothing is wider than the page or the dialog, so a person never scrolls sideways. */
const fits = async (css) => {
  const over = await wd('POST', '/execute/sync', { script: 'const e = document.querySelector(arguments[0]); return e.scrollWidth - e.clientWidth', args: [css] });
  if (over > 0) throw new Error(`${css} is ${over} pixels too wide`);
};
const press = async (label, css) => click(await control(label, css));
const sees = (words, css = 'body') => until(`the words "${words}"`, async () => {
  for (const e of await all(css)) if ((await text(e)).includes(words)) return true;
}).catch(async (e) => {
  // What was there in place of them says why, more often than not.
  const there = await Promise.all((await all('body')).map(text));
  throw new Error(`${e.message}. The page says: ${there.join(' ').replace(/\s+/g, ' ').slice(0, 600)}`);
});
/** With scripts, a page of the calendar opens again in the browser's own time zone. */
const zoned = async () => js && until('the time zone in the address', async () => (await wd('GET', '/url')).includes('tz=America%2FNew_York'));
const picture = async (what) => {
  if (!pictures) return;
  fs.mkdirSync(pictures, { recursive: true });
  fs.writeFileSync(path.join(pictures, `${browser}-${scripts}-${what}.png`), Buffer.from(await wd('GET', '/screenshot'), 'base64'));
};

// ── What must be true ────────────────────────────────────────────────────────────────────

let failed = 0;
async function step(what, fn) {
  try {
    await fn();
    console.log(`  ok   ${what}`);
  } catch (e) {
    failed++;
    console.log(`  FAIL ${what}: ${e.message}`);
    // What the page is, and what it says: most failures are plain from this.
    const at = await wd('GET', '/url').catch((e) => e.message);
    const says = await all('main').then((m) => wd('GET', `/element/${m[0]}/text`)).catch((e) => e.message);
    console.log(`       at ${at}: ${says.replace(/\s+/g, ' ').slice(0, 600)}`);
    console.log(`::error title=${browser}, scripts ${scripts}::${what}: ${e.message.replaceAll('%', '%25')}`);
    await picture('fail-' + what.replace(/[^a-z]+/gi, '-')).catch(() => {});
  }
}
/** Each control on the page has a name that a screen reader can say. */
async function named(css) {
  const bare = [];
  for (const e of await all(css)) if (await shown(e) && !(await name(e)).trim()) bare.push(await wd('GET', `/element/${e}/property/outerHTML`));
  if (bare.length) throw new Error('no name for a screen reader: ' + bare.join(' '));
}

async function both() {
  await step('sign in', async () => {
    await go(IDP + '/login');
    await type(await one('#handle'), HANDLE);
    await type(await one('#password'), PASSWORD);
    await click(await one('form button[type=submit]'));
    await until('the account page', async () => !(await wd('GET', '/url')).endsWith('/login'));
    await go(SITE + '/mail/login');
    await sees('5 messages');
  });
  await step('compose has its fields', async () => {
    await go(SITE + '/mail/compose');
    await one('[name=to]');
    await one('[name=subject]');
    await one('[name=body]');
    await named(CONTROLS + ', input, textarea, select');
  });
  await step('make an event', async () => {
    await go(SITE + '/cal/?view=list');
    await zoned();
    await sees('Dinner with Rosa');
    await type(await one('[name=title]'), 'Tea with Sam');
    const soon = new Date(Date.now() + 3 * 864e5).toISOString().slice(0, 10);
    const [y, m, d] = soon.split('-');
    const starts = await one('[name=starts_at]');
    // Chrome takes a date as a person types it. Firefox's own date field drops a driver's keys, so there we set it.
    if (browser === 'chrome') await type(starts, `${m}${d}${y}\uE0040500PM`);
    else await wd('POST', '/execute/sync', { script: 'arguments[0].value = arguments[1]', args: [{ [ID]: starts }, soon + 'T17:00'] });
    const typed = await wd('GET', `/element/${starts}/property/value`);
    if (typed !== soon + 'T17:00') throw new Error(`the field for the start holds "${typed}"`);
    await click(await one('form[action="/cal/event"] input[type=submit]'));
    await zoned();
    await sees('Tea with Sam');
    await named(CONTROLS + ', input, textarea, select');
    await picture('calendar-list');
  });
  await step('change the event, then delete it', async () => {
    // The site shows the month now. An event there opens the list, where it can change.
    await press('Tea with Sam');
    await zoned();
    await press('change Tea with Sam');
    const title = await one('[name=title]');
    // The day and the time come back as they were typed, in the same zone.
    const starts = await wd('GET', `/element/${await one('[name=starts_at]')}/property/value`);
    if (!starts.endsWith('T17:00')) throw new Error(`the start came back as "${starts}"`);
    await wd('POST', `/element/${title}/clear`);
    await type(title, 'Coffee with Sam');
    await named(CONTROLS + ', input:not([type=hidden]), textarea, select');
    await click(await one('form[action="/cal/change"] input[type=submit]'));
    await zoned();
    await sees('Coffee with Sam');
    await press('change Coffee with Sam');
    await click(await one('form[action="/cal/delete"] input[type=submit]'));
    await sees('event deleted');
    if ((await text(await one('main'))).includes('Coffee with Sam')) throw new Error('the event is still there');
  });
  await step('the month', async () => {
    await go(SITE + '/cal');
    await zoned();
    await sees('Dinner with Rosa');
    await picture('calendar');
  });
  await step('settings', async () => {
    await go(SITE + '/settings');
    await named(CONTROLS + ', select');
    await picture('settings');
  });
}

async function withScripts() {
  await step('open the keys with the password', async () => {
    await go(SITE + '/mail');
    await type(await one('#unlock-pass'), PASSWORD);
    await press(w.UNLOCK);
    await sees('Dinner on Friday?', 'tr[data-id]');
    await picture('mail');
  });
  await step('read a message', async () => {
    await press('Rosa Dinner on Friday?', 'tr[data-id] a');
    await sees('I found a new noodle place.', '#msg-body');
    await control(w.REPLY);
    await named(CONTROLS);
    await picture('message');
    // Beside the list on a wide screen, and in its place on a small one.
    const at = async (css) => wd('GET', `/element/${await one(css)}/rect`);
    const [list, read] = [await at('#mail-list'), await at('#msg-read')];
    if (read.x < list.x + list.width) throw new Error(`the message is not beside the list: ${JSON.stringify([list, read])}`);
    await wd('POST', '/window/rect', { width: 600, height: 800 });
    await until('the message alone', async () => !(await shown((await all('#mail-list'))[0])));
    await picture('message-small');
    await press('← back to list');
    await one('#mail-list');
    await wd('POST', '/window/rect', { width: 1100, height: 800 });
  });
  await step('search, and a link in a message', async () => {
    await go(SITE + '/mail');
    await type(await one('#mail-search'), 'library book');
    await sees('1 found in all 5 messages.', '#mail-found');
    await picture('search');
    await press('City Library A book you asked for is here', 'tr[data-id] a');
    await control('https://library.example/holds?id=7', '#msg-body a');
    await named(CONTROLS + ', input:not([type=hidden])');
  });
  await step('Drive shows the files', async () => {
    await go(SITE + '/drive');
    await sees('Lease 2027.pdf', '#drive-list');
    await sees('Photos', '#drive-list');
    await named(CONTROLS + ', input:not([type=file])');
    await picture('drive');
  });
  await step('upload a file, and see it', async () => {
    const file = path.join(os.tmpdir(), 'from this computer.txt');
    fs.writeFileSync(file, 'some words '.repeat(1000));
    await type((await all('#drive-files'))[0], file);
    await sees('Uploaded.', '#drive-status');
    await sees('from this computer.txt', '#drive-list');
  });
  await step('rename a file, move it to the trash, and restore it', async () => {
    await press('actions for notes.txt', '.drive-dots');
    await press(w.RENAME, '.drive-menu button');
    const field = await one('#drive-dialog input');
    await wd('POST', `/element/${field}/clear`);
    await type(field, 'Shopping.txt');
    await press('ok', '#drive-dialog button');
    await sees('Shopping.txt', '#drive-list');
    await press('actions for Shopping.txt', '.drive-dots');
    await press(w.MOVE_TO_TRASH, '.drive-menu button');
    await sees('to the trash.', '#drive-status');
    await press(w.UNDO, '#drive-status button');
    await sees('Shopping.txt', '#drive-list');
    await press('actions for Shopping.txt', '.drive-dots');
    await press(w.MOVE_TO_TRASH, '.drive-menu button');
    await sees('to the trash.', '#drive-status');
    await press(w.TRASH, '#go-trash');
    await press('actions for Shopping.txt', '.drive-dots');
    await press(w.RESTORE, '.drive-menu button');
    await press(w.MY_DRIVE, '#go-root');
    await sees('Shopping.txt', '#drive-list');
  });
  await step('make a link to a file, open it, and stop it', async () => {
    const file = 'Lease 2027.pdf';
    const share = async () => {
      await press('actions for ' + file, '.drive-dots');
      await press(w.SHARE, '.drive-menu button');
      await control(w.MAKE_A_LINK, '#drive-dialog button');
    };
    await share();
    await named('#drive-dialog button, #drive-dialog input, #drive-dialog select');
    await type((await all('#drive-dialog input'))[0], 'for Rosa');
    await press(w.MAKE_A_LINK, '#drive-dialog button');
    await sees('The link is ready.', '#drive-dialog');
    await sees('for Rosa', '.drive-links');
    await control(w.COPY_LINK, '#drive-dialog button');
    await named('#drive-dialog button, #drive-dialog input, #drive-dialog select');
    await picture('link-made');
    const field = await one('.drive-links input');
    const address = await wd('GET', `/element/${field}/property/value`);
    if (!address.startsWith(SITE + '/s/') || !address.includes('#k=')) throw new Error(`the field has "${address}"`);
    await wd('POST', '/window/rect', { width: 500, height: 800 });
    await fits('#drive-dialog');
    await picture('link-made-small');
    await press(w.CLOSE, '#drive-dialog button');
    await sees(w.HAS_A_LINK, '#drive-list');
    // It still opens for the member, with its own key now.
    await press('actions for ' + file, '.drive-dots');
    await press(w.DOWNLOAD, '.drive-menu button');
    await until('the end of the download', async () => (await text((await all('#drive-status'))[0])) === '');
    await pause(500);
    const problem = await text((await all('#drive-status'))[0]);
    if (problem) throw new Error(problem);

    await go(address);
    await sees(file, '#linked-name');
    await named(CONTROLS);
    await fits('html');
    await picture('link-small');
    await press(w.DOWNLOAD, '#linked button');
    await sees('Saved.', '#linked-status');
    // An address that lost its end in a message.
    await go('about:blank');
    await go(address.slice(0, -3));
    await sees('This address is not complete', '#linked-status');
    await picture('link-not-complete');

    await wd('POST', '/window/rect', { width: 1100, height: 800 });
    await go(SITE + '/share');
    await sees('a file in your drive');
    await go(SITE + '/drive');
    await sees(file, '#drive-list');
    await share();
    // The address is there again, for the member only.
    if (await wd('GET', `/element/${await one('.drive-links input')}/property/value`) !== address) throw new Error('another address');
    await press(w.STOP, '#drive-dialog button');
    await sees('Stopped.', '#drive-dialog');
    await press(w.CLOSE, '#drive-dialog button');
    await go(address);
    await sees("This link doesn't work.");
    await go(SITE + '/drive');
    await sees(file, '#drive-list');
  });
  // The last one, because the calendar stays sealed.
  await step('seal the calendar, and see its events in the month', async () => {
    await go(SITE + '/cal/sealed');
    await press('seal my calendar →');
    await sees('Your calendar is sealed.', '#sc-state');
    await go(SITE + '/cal');
    await zoned();
    await sees('Your sealed events are in this month too.', '#cal-sealed');
    await sees('Band practice', '.cal-grid');
    await picture('calendar-sealed');
    await press('open your sealed calendar →', '#cal-sealed a');
    await sees('Band practice', '#sc-list');
  });
}

async function withoutScripts() {
  const says = 'Scripts are off in this browser';
  await step('mail says what to do, and gives each message as a file', async () => {
    await go(SITE + '/mail');
    await sees(says);
    if ((await all('tr[data-id] a[href^="/mail/dl"]')).length !== 5) throw new Error('no download for each message');
    await picture('mail');
  });
  await step('Drive says what to do, and the plain page opens', async () => {
    await go(SITE + '/drive');
    await sees(says);
    await picture('drive');
    await press('files', 'a[href="/files"]');
    if (!(await all('a[href*="/api/files/dl"]')).length) throw new Error('no file to download');
    await picture('files');
  });
}

start(playground, []);
if (browser === 'firefox') start('geckodriver', ['--port', String(PORT)]);
else start('chromedriver', [`--port=${PORT}`]);
let w;
try {
  const words = await until('the site', async () => { const r = await fetch(SITE + '/words.mjs'); return r.ok && r.text(); });
  w = await import('data:text/javascript,' + encodeURIComponent(words));
  const made = await until('the browser', () => wd('POST', '', { capabilities: { alwaysMatch: WANTED } }), 60);
  session = '/' + made.sessionId;
  console.log(`${made.capabilities.browserName} ${made.capabilities.browserVersion}, scripts ${scripts}`);
  await both();
  await (js ? withScripts : withoutScripts)();
  await wd('DELETE', '');
} catch (e) {
  failed++;
  console.log('::error::' + e.message);
}
process.exit(failed ? 1 : 0);
