import { decrypt, readMessage } from '/openpgp.min.mjs';
import { renderMarkdown } from '/md.mjs';
import { loadPrivateKey, ensureUdk, rewrapUdk, unlockWithPassphrase } from '/udk.mjs';
let privKey = null;
const unlocked = [];   // every key we can try: the data key (passphrase) and/or a pasted PGP key
const keyInput = document.getElementById('pgp-key');
const passInput = document.getElementById('pgp-pass');
const loadBtn = document.getElementById('pgp-load');
const status = document.getElementById('pgp-status');
const pgpPanel = document.getElementById('pgp-panel');
const msgRead = document.getElementById('msg-read');
const msgSubj = document.getElementById('msg-subj');
const msgMeta = document.getElementById('msg-meta');
const msgBody = document.getElementById('msg-body');
async function loadKey() {
  const armored = keyInput.value.trim();
  if (!armored) { status.textContent = 'paste your key first'; status.className = 'err'; return; }
  status.textContent = 'loading key...'; status.className = 'hint';
  try {
    privKey = await loadPrivateKey(armored, passInput ? passInput.value : '');
    unlocked.push(privKey);
    if (passInput) passInput.value = '';
    status.textContent = 'key loaded — decrypting inbox...'; status.className = 'ok';
    // Round 5.1: unlock (or create) the user data key. Non-fatal for mail — the
    // UDK is what files and future services encrypt to, and reading mail needs
    // only the loaded PGP key — so an unlock failure is reported, not thrown.
    try {
      await ensureUdk(privKey, await (await fetch('/auth/session')).json());
      status.textContent = 'key loaded · data key unlocked — decrypting inbox...';
    } catch (e) {
      status.textContent = e.rotation
        ? 'key loaded, but your data key is wrapped to a previous key.'
        : 'key loaded, but the data key failed to unlock: ' + e.message;
      status.className = 'err';
      if (e.rotation) {
        const rw = document.createElement('button');
        rw.textContent = 're-wrap data key to current key →';
        rw.addEventListener('click', async () => {
          try {
            await rewrapUdk(privKey);
            status.textContent = 'data key re-wrapped to your current key.'; status.className = 'ok';
            rw.remove();
          } catch (e2) { status.textContent = 're-wrap failed: ' + e2.message; status.className = 'err'; }
        });
        status.parentElement.appendChild(rw);
      }
    }
    const dr = await decryptList();
    pgpPanel.textContent = '';
    const p1 = document.createElement('p');
    p1.className = dr.ok === dr.total ? 'ok' : 'err';
    p1.textContent = 'key loaded (in memory only). ' + (dr.total
      ? (dr.ok === dr.total ? 'decrypted ' + dr.ok + ' subject' + (dr.ok === 1 ? '' : 's') + '. '
        : dr.ok === 0 ? 'could not decrypt any subjects on this page — is this the right key? '
        : 'decrypted ' + dr.ok + ' of ' + dr.total + ' subjects; the rest are not encrypted to this key. ') : '');
    const clr1 = document.createElement('button');
    clr1.id = 'pgp-clear';
    clr1.textContent = 'clear key';
    p1.appendChild(clr1);
    pgpPanel.appendChild(p1);
    clr1.addEventListener('click', () => { privKey = null; location.reload(); });
  } catch (e) { status.textContent = 'key error: ' + e.message; status.className = 'err'; }
}
loadBtn.addEventListener('click', loadKey);
const ksGo = document.getElementById('ks-go');
if (ksGo) ksGo.addEventListener('click', async () => {
  const ks = document.getElementById('ks-status'), pw = document.getElementById('ks-pass');
  if (!pw.value.trim()) { ks.textContent = 'enter your passphrase'; ks.className = 'err'; return; }
  ksGo.disabled = true; ks.textContent = 'unlocking (a second or two)...'; ks.className = 'hint';
  try {
    unlocked.push(await unlockWithPassphrase(pw.value));
    pw.value = '';
    ks.className = 'ok';
    const dr = await decryptList();
    ks.textContent = 'unlocked' + (dr.total ? ' · decrypted ' + dr.ok + ' of ' + dr.total + ' subjects' + (dr.ok < dr.total ? ' — older mail needs your PGP key (see below)' : '') : '');
  } catch (e) { ks.textContent = e.message; ks.className = 'err'; ksGo.disabled = false; }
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
  const prog = document.getElementById('ks-status') || status;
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
