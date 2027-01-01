// The page of a link to a file (docs/design/SHARING.md §4.3). It gets the sealed file with the secret in the
// path, and opens it here with the key in the fragment, which the browser did not send.
import { open, openLink } from '/link-keys.mjs';
import * as w from '/words.mjs';

const $ = (id) => document.getElementById(id);
const get = $('linked-get');
get.textContent = w.DOWNLOAD;
const say = (text, bad) => {
  $('linked-status').textContent = text;
  $('linked-status').className = bad ? 'err' : 'hint';
};
const here = location.origin + location.pathname;
// The address without its key: that is all a report needs.
$('linked-report').href = '/report?where=' + encodeURIComponent(here);

/** A name can have characters that turn the text around, to hide what kind of file it is. */
const shown = (name) => name.replace(/[\u061C\u200E\u200F\u202A-\u202E\u2066-\u2069]/g, '');
async function ask(path) {
  const r = await fetch(here + path, { cache: 'no-store' }).catch(() => {
    throw new Error('There is no connection. Try again.');
  });
  if (!r.ok) throw new Error((await r.json().catch(() => ({}))).error || 'The server did not answer. Try again.');
  return r;
}

/** All bytes of an answer, with a word on how far it is. */
async function bytesOf(r, all) {
  const out = new Uint8Array(all);
  let at = 0;
  for (const reader = r.body.getReader(); ;) {
    const { done, value } = await reader.read();
    if (done) break;
    if (at + value.length > all) throw new Error('The server sent more than the file has. Load the page again.');
    out.set(value, at);
    at += value.length;
    say('Downloading: ' + Math.floor((at / all) * 100) + '%');
  }
  if (at !== all) throw new Error('The connection broke. Try again.');
  return out;
}

async function start() {
  const k = /^#k=([\w-]{43})$/.exec(location.hash)?.[1];
  const bad = 'This address is not complete, so the file does not open. Copy the full link and open it again.';
  if (!k) throw new Error(bad);
  const info = await (await ask('/info')).json();
  const linked = await openLink(k, info).catch(() => { throw new Error(bad); });
  const name = shown(linked.name) || 'file';
  const until = new Date(info.expires_at * 1000).toLocaleDateString(undefined, { dateStyle: 'long' });
  $('linked-name').textContent = name;
  $('linked-about').textContent = w.size(info.size - 28) + '. The link works until ' + until + '.';
  get.hidden = false;
  get.addEventListener('click', async () => {
    get.disabled = true;
    try {
      // Again, because the file can be a newer one now.
      const now = await (await ask('/info')).json();
      const { key } = await openLink(k, now).catch(() => { throw new Error('The file changed. Load the page again.'); });
      const sealed = await bytesOf(await ask('/file'), now.size);
      const plain = await open(key, sealed).catch(() => { throw new Error('The file is damaged, so it was not saved. Try again.'); });
      const url = URL.createObjectURL(new Blob([plain], { type: 'application/octet-stream' }));
      Object.assign(document.createElement('a'), { href: url, download: name }).click();
      setTimeout(() => URL.revokeObjectURL(url), 60000);
      say('Saved. Look in your downloads.');
    } catch (e) {
      say(e.message, true);
    }
    get.disabled = false;
  });
}

addEventListener('hashchange', () => location.reload());
start().catch((e) => say(e.message, true));
