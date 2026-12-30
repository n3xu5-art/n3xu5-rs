import { decrypt, readMessage } from '/openpgp.min.mjs';
import { renderMarkdown } from '/md.mjs';
import { showTimes } from '/datefmt.mjs';
import { whenUnlocked } from '/unlock.mjs';
import { NO_SUBJECT, RENDER_MARKDOWN, SAVE, SHOW_PLAIN_TEXT, splitLinks } from '/words.mjs';
const unlocked = [];   // the data private key, once the shared unlock prompt (/unlock.mjs) opens it
const mail = document.getElementById('mail');
const msgRead = document.getElementById('msg-read');
const msgSubj = document.getElementById('msg-subj');
const msgMeta = document.getElementById('msg-meta');
const msgBody = document.getElementById('msg-body');
const ready = whenUnlocked().then(async dataKey => {
  unlocked.push(dataKey);
  const dr = await decryptList();
  if (find) find.hidden = false;
  if (listed) mail.className = 'open'; // From here a message opens in the page: beside the list, or in its place.
  const note = document.getElementById('unlock');
  if (note && dr.total && dr.ok < dr.total) {
    const p = document.createElement('p');
    p.className = 'hint';
    p.textContent = 'decrypted ' + dr.ok + ' of ' + dr.total + ' subjects on this page.';
    note.appendChild(p);
  }
});
const decryptMeta = (encB64) => openMeta(encB64 && new TextDecoder().decode(Uint8Array.from(atob(encB64), c => c.charCodeAt(0))));
async function openMeta(armored) {
  if (!armored || !unlocked.length) return null;
  try {
    const msg = await decrypt({ message: await readMessage({ armoredMessage: armored }), decryptionKeys: unlocked });
    return JSON.parse(msg.data);
  } catch { return null; }
}
async function decryptList() {
  const prog = document.getElementById('unlock-status') || { set textContent(_) {} };
  const trs = [...document.querySelectorAll('tr[data-id]')].filter(tr => tr.getAttribute('data-enc') && !tr.dataset.done);
  let done = 0, ok = 0;
  for (let i = 0; i < trs.length; i += 5) {
    await Promise.all(trs.slice(i, i + 5).map(async tr => {
      const meta = await decryptMeta(tr.getAttribute('data-enc'));
      done++;
      prog.textContent = 'decrypting ' + done + '/' + trs.length + '...';
      if (!meta) return;
      ok++;
      tr.dataset.done = '1';
      tr.querySelector('.subj-col').replaceChildren(nameOf(tr.getAttribute('data-id'), meta));
      tr.querySelector('td:last-child').textContent = ''; // The name opens it now.
    }));
  }
  const heading = document.querySelector('table.stack th:last-child');
  if (heading && ok && ok === trs.length) heading.textContent = '';
  return { ok, total: trs.length };
}
// Who wrote, then what about, as in the desktop app. Both are one link.
function nameOf(id, meta) {
  const a = document.createElement('a');
  a.className = 'mail-name';
  a.href = '/mail/dl?id=' + id;
  const from = document.createElement('strong');
  from.dir = 'auto';
  from.textContent = (meta.from || 'unknown').replace(/\s*<[^<>]*>$/, '').replace(/^"(.*)"$/, '$1') || meta.from;
  const subject = document.createElement('span');
  subject.dir = 'auto';
  subject.textContent = meta.subject || NO_SUBJECT;
  a.append(from, ' ', subject);
  return a;
}

// Search. The server can't read who wrote or what about, so this opens the list here, up to 200
// messages at a time, and looks in what is open.
const find = document.getElementById('mail-find');
const search = document.getElementById('mail-search');
const foundLine = document.getElementById('mail-found');
const older = document.getElementById('mail-older');
const listed = document.querySelector('table.stack');
const opened = []; // { id, read, received_at, meta }, newest first
let more = true;
let results = null;
async function openMore() {
  const q = new URLSearchParams(find.dataset.trash ? { view: 'trash' } : {});
  if (opened.length) q.set('before', opened.at(-1).id);
  const res = await fetch('/api/mail/list?' + q);
  if (!res.ok) throw new Error('server error ' + res.status);
  const rows = await res.json();
  more = rows.length === 200;
  for (const m of rows) opened.push({ ...m, meta: (await openMeta(m.enc_meta)) || {} });
}
function found() {
  const words = search.value.toLowerCase().split(/\s+/).filter(Boolean);
  results?.remove();
  results = null;
  listed.hidden = words.length > 0;
  // A box that nobody sees is not sent.
  listed.querySelectorAll('input').forEach((i) => { i.disabled = words.length > 0; });
  document.querySelector('.pager')?.toggleAttribute('hidden', words.length > 0);
  older.hidden = !words.length || !more;
  foundLine.textContent = '';
  if (!words.length) return;
  const hits = opened.filter((m) => (!find.dataset.unread || !m.read)
    && words.every((w) => ((m.meta.from || '') + ' ' + (m.meta.subject || '')).toLowerCase().includes(w)));
  foundLine.textContent = (hits.length ? hits.length + ' found' : 'nothing found') + ' in ' + (more ? 'the newest ' + opened.length : 'all ' + opened.length) + ' messages.';
  results = listed.cloneNode(false);
  for (const m of hits) {
    const tr = document.createElement('tr');
    tr.dataset.id = m.id;
    if (!m.read) tr.className = 'unread';
    const box = Object.assign(document.createElement('input'), { type: 'checkbox', name: 'id', value: m.id });
    box.setAttribute('aria-label', 'select ' + (m.meta.subject || NO_SUBJECT));
    const time = document.createElement('time');
    time.dataset.unix = m.received_at;
    time.dataset.short = '';
    for (const [name, what] of [['chk', box], ['subj-col', nameOf(m.id, m.meta)], ['', time]]) {
      const td = document.createElement('td');
      td.className = name;
      td.append(what);
      tr.append(td);
    }
    results.append(tr);
  }
  showTimes(results);
  results.hidden = false;
  listed.after(results);
}
async function look(again) {
  try {
    if (search.value.trim() && (again || !opened.length)) {
      foundLine.textContent = 'Opening your messages…';
      older.disabled = true;
      await openMore();
    }
    found();
  } catch (e) { foundLine.textContent = 'The search did not work: ' + e.message; }
  older.disabled = false;
}
let looking = ready; // One at a time, so no page of the list opens twice.
search?.addEventListener('input', () => { looking = looking.then(() => look(false)); });
older?.addEventListener('click', () => { looking = looking.then(() => look(true)); });

function parseMsg(text) {
  const lines = text.split(/\r?\n/);
  let subj = '', from = '', date = '', bodyStart = 0;
  for (let i = 0; i < lines.length; i++) {
    if (lines[i].startsWith('Subject:')) subj = lines[i].slice(8).trim();
    else if (lines[i].startsWith('From:')) from = lines[i].slice(5).trim();
    else if (lines[i].startsWith('Date:')) date = lines[i].slice(5).trim();
    else if (lines[i].trim() === '') { bodyStart = i + 1; break; }
  }
  return { subj, from, date, body: lines.slice(bodyStart).join('\n') };
}
let openId = null;
// The line of the open message, in the search when there is one.
const chosen = () => (results || document).querySelector('tr[data-id="' + openId + '"]');
let curBody = '';
const fmtBtn = document.getElementById('msg-fmt');
const msgMd = document.getElementById('msg-md');
function showFormat(md) {
  fmtBtn.setAttribute('aria-pressed', md ? 'true' : 'false');
  fmtBtn.textContent = md ? SHOW_PLAIN_TEXT : RENDER_MARKDOWN;
  msgBody.hidden = md;
  msgMd.hidden = !md;
  // renderMarkdown() escapes all input first and emits a fixed tag set, so this is safe.
  if (md) msgMd.innerHTML = renderMarkdown(curBody);
}
fmtBtn.addEventListener('click', () => showFormat(fmtBtn.getAttribute('aria-pressed') !== 'true'));
async function openMsg(id) {
  openId = id;
  msgRead.hidden = false;
  mail.classList.add('reading');
  document.querySelectorAll('tr[aria-current]').forEach((tr) => tr.removeAttribute('aria-current'));
  chosen()?.setAttribute('aria-current', 'true');
  msgSubj.textContent = 'loading...';
  msgMeta.textContent = '';
  msgBody.textContent = '';
  msgRead.focus({ preventScroll: true });
  if (msgRead.getBoundingClientRect().top < 0) msgRead.scrollIntoView({ block: 'start' });
  try {
    const res = await fetch('/api/mail/obj?id=' + encodeURIComponent(id));
    if (!res.ok) throw new Error(res.status === 410 ? 'the stored message is missing (410)' : res.status === 404 ? 'message not found' : 'server error ' + res.status);
    const bin = new Uint8Array(await res.arrayBuffer());
    const decrypted = await decrypt({ message: await readMessage({ binaryMessage: bin }), decryptionKeys: unlocked });
    const m = parseMsg(decrypted.data);
    msgSubj.textContent = m.subj || NO_SUBJECT;
    msgMeta.textContent = m.from ? 'from: ' + m.from : '';
    const came = document.querySelector('tr[data-id="' + id + '"] time')?.cloneNode(true);
    if (came) {
      came.removeAttribute('data-short');
      msgMeta.append(' · ', came);
      showTimes(msgMeta);
    }
    msgBody.replaceChildren(...splitLinks(m.body).map((part, i) => {
      if (i % 2 === 0) return part;
      return Object.assign(document.createElement('a'), { href: part, textContent: part, target: '_blank', rel: 'noopener noreferrer' });
    }));
    curBody = m.body;
    showFormat(false);
    const addr = (m.from.match(/<([^>]+)>/) || [])[1] || m.from;
    document.getElementById('rp-to').value = addr;
    document.getElementById('rp-subject').value = /^re:/i.test(m.subj) ? m.subj : 'Re: ' + m.subj;
    document.getElementById('rp-body').value = '\n\n' + (m.from ? m.from : 'they') + ' wrote:\n' + m.body.split('\n').map(l => '> ' + l).join('\n');
    document.querySelectorAll('.rp-id').forEach(i => { i.value = id; });
    showAttachments(id);
    await fetch('/api/mail/read', { method: 'POST', headers: {'Content-Type':'application/json'}, body: JSON.stringify({id}) });
    for (const tr of document.querySelectorAll('tr[data-id="'+id+'"]')) { tr.classList.remove('unread'); tr.querySelector('.ok')?.remove(); }
    for (const m of opened) if (m.id === Number(id)) m.read = 1;
  } catch (e) { msgSubj.textContent = 'could not open message'; msgBody.textContent = e.message; }
}
// Attachments come as their own encrypted objects. Each is decrypted here, only when asked for,
// and saved as a download, never shown inline.
async function showAttachments(id) {
  let box = document.getElementById('msg-atts');
  if (!box) { box = document.createElement('div'); box.id = 'msg-atts'; msgBody.after(box); }
  box.textContent = '';
  const res = await fetch('/api/mail/attachments?id=' + encodeURIComponent(id));
  const list = res.ok ? await res.json() : [];
  if (!list.length || openId !== id) return;
  const head = document.createElement('p'); head.className = 'hint'; head.textContent = 'attachments:';
  box.append(head);
  for (const a of list) {
    let meta = { name: 'attachment' };
    try {
      const d = await decrypt({ message: await readMessage({ armoredMessage: a.enc_meta }), decryptionKeys: unlocked });
      meta = JSON.parse(d.data);
    } catch {}
    const label = (meta.name || 'attachment') + ' (' + Math.ceil(a.size / 1024) + ' KB)';
    const b = document.createElement('button'); b.type = 'button'; b.textContent = SAVE + ' ' + label;
    b.addEventListener('click', async () => {
      b.disabled = true;
      try {
        const r = await fetch('/api/mail/obj?id=' + encodeURIComponent(a.id));
        if (!r.ok) throw new Error(String(r.status));
        const bin = new Uint8Array(await r.arrayBuffer());
        const out = await decrypt({ message: await readMessage({ binaryMessage: bin }), decryptionKeys: unlocked, format: 'binary' });
        const url = URL.createObjectURL(new Blob([out.data], { type: 'application/octet-stream' }));
        const link = document.createElement('a'); link.href = url; link.download = meta.name || 'attachment'; link.click();
        setTimeout(() => URL.revokeObjectURL(url), 60000);
      } catch { b.textContent = 'could not open ' + label; }
      b.disabled = false;
    });
    box.append(b, ' ');
  }
}
document.addEventListener('click', e => {
  const a = e.target.closest ? e.target.closest('tr[data-id] a[href^="/mail/dl"]') : null;
  if (!a || !unlocked.length) return;
  e.preventDefault();
  openMsg(a.closest('tr').getAttribute('data-id'));
});
document.getElementById('msg-back').addEventListener('click', () => {
  msgRead.hidden = true;
  mail.classList.remove('reading');
  const a = chosen()?.querySelector('a');
  if (a) { a.scrollIntoView({ block: 'center' }); a.focus(); }
});
