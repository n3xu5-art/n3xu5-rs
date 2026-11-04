import { decrypt, readMessage } from '/openpgp.min.mjs';
import { renderMarkdown } from '/md.mjs';
import { whenUnlocked } from '/unlock.mjs';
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
      a.textContent = meta.subject || '(no subject)';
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
    msgSubj.textContent = m.subj || '(no subject)';
    msgMeta.textContent = (m.from ? 'from: ' + m.from + ' · ' : '') + (m.date || '');
    msgBody.textContent = m.body;
    curBody = m.body;
    showFormat(false);
    const addr = (m.from.match(/<([^>]+)>/) || [])[1] || m.from;
    document.getElementById('rp-to').value = addr;
    document.getElementById('rp-subject').value = /^re:/i.test(m.subj) ? m.subj : 'Re: ' + m.subj;
    document.getElementById('rp-body').value = '\n\n' + (m.from ? m.from : 'they') + ' wrote:\n' + m.body.split('\n').map(l => '> ' + l).join('\n');
    document.querySelectorAll('.rp-id').forEach(i => { i.value = id; });
    await fetch('/api/mail/read', { method: 'POST', headers: {'Content-Type':'application/json'}, body: JSON.stringify({id}) });
    const tr = document.querySelector('tr[data-id="'+id+'"]');
    if (tr) { tr.classList.remove('unread'); const nc = tr.querySelector('.ok'); if (nc) nc.remove(); }
  } catch (e) { msgSubj.textContent = 'could not open message'; msgBody.textContent = e.message; }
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
