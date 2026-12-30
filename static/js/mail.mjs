import { decrypt, readMessage } from '/openpgp.min.mjs';
import { renderMarkdown } from '/md.mjs';
import { whenUnlocked } from '/unlock.mjs';
import { NO_SUBJECT, SAVE } from '/words.mjs';
const unlocked = [];   // the data private key, once the shared unlock prompt (/unlock.mjs) opens it
const msgRead = document.getElementById('msg-read');
const msgSubj = document.getElementById('msg-subj');
const msgMeta = document.getElementById('msg-meta');
const msgBody = document.getElementById('msg-body');
whenUnlocked().then(async dataKey => {
  unlocked.push(dataKey);
  const dr = await decryptList();
  const note = document.getElementById('unlock');
  if (note && dr.total && dr.ok < dr.total) {
    const p = document.createElement('p');
    p.className = 'hint';
    p.textContent = 'decrypted ' + dr.ok + ' of ' + dr.total + ' subjects on this page.';
    note.appendChild(p);
  }
});
async function decryptMeta(encB64) {
  if (!encB64 || !unlocked.length) return null;
  try {
    const bytes = Uint8Array.from(atob(encB64), c => c.charCodeAt(0));
    const armored = new TextDecoder().decode(bytes);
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
      const cell = tr.querySelector('.subj-col');
      const a = document.createElement('a');
      a.href = '/mail/dl?id=' + tr.getAttribute('data-id');
      a.textContent = meta.subject || NO_SUBJECT;
      const sm = document.createElement('div');
      sm.className = 'hint';
      sm.textContent = (meta.from || 'unknown') + ' · ' + cell.textContent;
      cell.textContent = '';
      cell.append(a, sm);
      const dl = tr.querySelector('td:last-child a');
      if (dl) dl.textContent = 'open →';
    }));
  }
  return { ok, total: trs.length };
}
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
let curBody = '';
const fmtBtn = document.getElementById('msg-fmt');
const msgMd = document.getElementById('msg-md');
function showFormat(md) {
  fmtBtn.setAttribute('aria-pressed', md ? 'true' : 'false');
  fmtBtn.textContent = md ? 'show plain text' : 'render Markdown';
  msgBody.hidden = md;
  msgMd.hidden = !md;
  // renderMarkdown() escapes all input first and emits a fixed tag set, so this is safe.
  if (md) msgMd.innerHTML = renderMarkdown(curBody);
}
fmtBtn.addEventListener('click', () => showFormat(fmtBtn.getAttribute('aria-pressed') !== 'true'));
async function openMsg(id) {
  openId = id;
  msgRead.hidden = false;
  msgSubj.textContent = 'loading...';
  msgMeta.textContent = '';
  msgBody.textContent = '';
  msgRead.scrollIntoView({ block: 'start' });
  msgRead.focus();
  try {
    const res = await fetch('/api/mail/obj?id=' + encodeURIComponent(id));
    if (!res.ok) throw new Error(res.status === 410 ? 'the stored message is missing (410)' : res.status === 404 ? 'message not found' : 'server error ' + res.status);
    const bin = new Uint8Array(await res.arrayBuffer());
    const decrypted = await decrypt({ message: await readMessage({ binaryMessage: bin }), decryptionKeys: unlocked });
    const m = parseMsg(decrypted.data);
    msgSubj.textContent = m.subj || NO_SUBJECT;
    msgMeta.textContent = (m.from ? 'from: ' + m.from + ' · ' : '') + (m.date || '');
    msgBody.textContent = m.body;
    curBody = m.body;
    showFormat(false);
    const addr = (m.from.match(/<([^>]+)>/) || [])[1] || m.from;
    document.getElementById('rp-to').value = addr;
    document.getElementById('rp-subject').value = /^re:/i.test(m.subj) ? m.subj : 'Re: ' + m.subj;
    document.getElementById('rp-body').value = '\n\n' + (m.from ? m.from : 'they') + ' wrote:\n' + m.body.split('\n').map(l => '> ' + l).join('\n');
    document.querySelectorAll('.rp-id').forEach(i => { i.value = id; });
    showAttachments(id);
    await fetch('/api/mail/read', { method: 'POST', headers: {'Content-Type':'application/json'}, body: JSON.stringify({id}) });
    const tr = document.querySelector('tr[data-id="'+id+'"]');
    if (tr) { tr.classList.remove('unread'); const nc = tr.querySelector('.ok'); if (nc) nc.remove(); }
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
  const tr = document.querySelector('tr[data-id="'+openId+'"]');
  const a = tr && tr.querySelector('a');
  if (a) { a.scrollIntoView({ block: 'center' }); a.focus(); }
});
