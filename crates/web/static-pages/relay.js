// The office relay (RS-70, docs/design/OFFICE.md §2). It runs on the office origin, which
// holds no cookies, sessions or keys. It frames one pinned ArtCraft app from the same origin
// (`?host=parent`, the app's own same-origin bridge) and passes that bridge's messages to and
// from the co-op page that opened it. The co-op origin comes from n3xu5d's config (the
// `n3xu5-parent` meta tag), never from the URL: messages only come from it and only go to it.
'use strict';
(() => {
  const parentOrigin = document.querySelector('meta[name="n3xu5-parent"]').content;
  const q = new URLSearchParams(location.search);
  const app = q.get('app') || '';
  const version = q.get('v') || '';
  const author = q.get('author') || '';
  const fail = (error) => window.parent.postMessage({ type: 'office:failed', error }, parentOrigin);
  if (!/^[a-z]+craft$/.test(app) || !/^\d+\.\d+\.\d+$/.test(version)) { fail('bad app or version'); return; }
  if (window.parent === window) return; // only useful framed by the co-op page
  const frame = document.createElement('iframe');
  frame.title = app;
  frame.allow = 'clipboard-read; clipboard-write; fullscreen';
  // The co-op page may name the member's account in our fragment (MailCraft, JMAP.md §4): pass
  // it on to the app's frame. Fragments never reach a server; anything else in one is dropped.
  const account = /^#account=[^&#\s]{3,320}$/.test(location.hash) ? location.hash : '';
  frame.src = `/${app}/${version}/index.html?host=parent` + (author ? '&author=' + encodeURIComponent(author) : '') + account;
  document.body.appendChild(frame);
  const prefix = app + ':';
  const transferable = (data) => (data && data.bytes instanceof ArrayBuffer ? [data.bytes] : []);
  window.addEventListener('message', (e) => {
    const data = e.data;
    if (!data || typeof data.type !== 'string' || !data.type.startsWith(prefix)) return;
    if (e.source === window.parent && e.origin === parentOrigin) {
      frame.contentWindow.postMessage(data, location.origin, transferable(data));
    } else if (e.source === frame.contentWindow && e.origin === location.origin) {
      window.parent.postMessage(data, parentOrigin, transferable(data));
    }
  });
})();
