// MailCraft on n3xu5 mail (docs/design/JMAP.md §4): the co-op side. The page frames MailCraft
// through our relay on the office origin and answers its requests for a sign-in token. The token
// is minted here, from this page's own session, and is good only for reading this member's mail
// through `/jmap/` for ten minutes; the session itself never leaves this origin.
const frame = document.getElementById('mailcraft');
const officeOrigin = frame.dataset.office;
const note = document.getElementById('mailcraft-note');

// One token serves the requests of the next five minutes (it lives ten), so a mailbox with many
// downloads doesn't run into the limit on live tokens. It's kept only in this page's memory.
const REUSE_MS = 5 * 60 * 1000;
let held = null;

async function token() {
  if (held && Date.now() - held.at < REUSE_MS) return held.token;
  const r = await fetch('/api/jmap/token', { method: 'POST', credentials: 'same-origin' });
  const j = await r.json().catch(() => ({}));
  if (!r.ok || typeof j.token !== 'string') {
    throw new Error(r.status === 401 ? 'you are signed out: sign in again and reopen MailCraft' : (j.error || 'no token (' + r.status + ')'));
  }
  held = { token: j.token, at: Date.now() };
  return j.token;
}

window.addEventListener('message', async (e) => {
  if (e.origin !== officeOrigin || e.source !== frame.contentWindow) return;
  const d = e.data || {};
  if (d.type === 'office:failed') {
    note.textContent = 'MailCraft couldn\'t start: ' + (d.error || 'unknown error');
    return;
  }
  if (d.type !== 'mailcraft:n3xu5-token-request' || typeof d.id !== 'string' || d.id.length > 64) return;
  let reply;
  try {
    reply = { token: await token() };
  } catch (err) {
    reply = { error: err.message };
    note.textContent = err.message;
  }
  frame.contentWindow.postMessage({ type: 'mailcraft:n3xu5-token', id: d.id, ...reply }, officeOrigin);
});
