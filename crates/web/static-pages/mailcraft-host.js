// MailCraft's host script (docs/design/JMAP.md §4). The office host puts it first in MailCraft's
// own page, on the office origin, so it runs before MailCraft reads `window.mailcraftJmap`.
//
// Opened on its own (no co-op page around it, or no account in the fragment) it does nothing,
// and MailCraft opens as it always has: local files and its sample mailbox. Framed by our relay,
// it names the member's account (from the fragment the co-op page set, which never reaches a
// server) and the JMAP session (from the office host's config, never from the URL, so a crafted
// link can't point the token anywhere else). `secret()` asks the co-op page for a short-lived
// token through the relay. The token is only good on the co-op's `/jmap/`, which is also the
// only place this page's CSP lets it connect to.
'use strict';
(() => {
  if (window.parent === window) return;
  const m = /^#account=([^&#\s]{3,320})$/.exec(location.hash);
  const meta = document.querySelector('meta[name="n3xu5-jmap"]');
  if (!m || !meta) return;
  let email;
  try { email = decodeURIComponent(m[1]); } catch { return; }
  if (!/^[^@\s]+@[^@\s]+$/.test(email)) return;
  const session = meta.content;
  let next = 0;
  // MailCraft waits 30 seconds for a secret, so give up a little sooner and say why.
  const secret = () => new Promise((resolve, reject) => {
    next += 1;
    const id = 'n3xu5-' + next;
    const done = () => { clearTimeout(timer); window.removeEventListener('message', on); };
    const timer = setTimeout(() => { done(); reject(new Error('n3xu5 sent no sign-in token')); }, 25000);
    function on(e) {
      if (e.source !== window.parent || e.origin !== location.origin) return;
      const d = e.data;
      if (!d || d.type !== 'mailcraft:n3xu5-token' || d.id !== id) return;
      done();
      if (typeof d.token === 'string' && d.token) resolve(d.token);
      else reject(new Error(typeof d.error === 'string' ? d.error : 'n3xu5 refused a sign-in token'));
    }
    window.addEventListener('message', on);
    window.parent.postMessage({ type: 'mailcraft:n3xu5-token-request', id }, location.origin);
  });
  window.mailcraftJmap = { accounts: [{ email, session, bearer: true, name: 'n3xu5' }], secret };
})();
