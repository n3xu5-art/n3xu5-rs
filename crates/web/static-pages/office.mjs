// Office documents on n3xu5 (RS-70, docs/design/OFFICE.md): open a file from /files in one of
// ArtCraft's apps, edit, and save back, with the server only ever holding ciphertext.
//
// The user data key never leaves this page. A file is decrypted here and handed (as bytes) to
// the app, which runs on the office origin behind our relay (no cookies, no keys, no network).
// Each save comes back as bytes and is encrypted here before upload: Save replaces the file,
// Save As and exports add new files.
import { udk, udkAesGcm, encryptBlob, decryptBlob, b64urlEncode } from '/udk.mjs';

const box = document.getElementById('office');
const officeOrigin = box.dataset.office;
const author = box.dataset.author || '';
const apps = Object.fromEntries(
  (box.dataset.apps || '').split(' ').filter(Boolean).map((a) => a.split('/')),
);
// Only apps whose pinned build has the host bridge (the shared craft-web-host contract, version
// "1"): a build without it ignores the file and shows its own start screen.
const EXTENSIONS = {
  wordcraft: ['docx', 'docm', 'dotx', 'dotm', 'doc', 'odt', 'rtf', 'txt', 'md'],
  gridcraft: ['xlsx', 'xlsm', 'xls', 'ods', 'csv'],
  pdfcraft: ['pdf'],
  cadcraft: ['dxf'],
  deckcraft: ['pptx', 'potx', 'ppsx', 'deckcraft'],
  figcraft: ['figcraft'],
  filmcraft: ['fcproj'],
};
const LABELS = { wordcraft: 'WordCraft', gridcraft: 'GridCraft', deckcraft: 'DeckCraft', pdfcraft: 'PdfCraft', figcraft: 'FigCraft', cadcraft: 'CADCraft', filmcraft: 'FilmCraft' };

export function appFor(name) {
  const ext = (name.split('.').pop() || '').toLowerCase();
  for (const [app, exts] of Object.entries(EXTENSIONS)) {
    if (apps[app] && exts.includes(ext)) return app;
  }
  return null;
}

function b64urlDecode(s) {
  return Uint8Array.from(
    atob(s.replace(/-/g, '+').replace(/_/g, '/') + '=='.slice(0, (4 - (s.length % 4)) % 4)),
    (c) => c.charCodeAt(0),
  );
}

function el(tag, props = {}, ...children) {
  const e = Object.assign(document.createElement(tag), props);
  for (const c of children) e.append(c);
  return e;
}

// The private spaces page uses `edit` below for shared documents, with its own read and save
// and no list of the member's files here.
const shared = box.dataset.shared === 'true';
const status = el('span', { className: 'hint', role: 'status' });
const list = el('div');
if (!shared) {
  box.append(el('h2', {}, 'edit documents'), status, list);
  status.textContent = 'unlock your data key above to edit documents here.';
}

async function waitForKey() {
  while (!udk) await new Promise((r) => setTimeout(r, 400));
}

async function upload(key, name, plain, replaceId) {
  const nameCt = b64urlEncode(await encryptBlob(key, new TextEncoder().encode(name)));
  const body = await encryptBlob(key, plain);
  const q = new URLSearchParams({ name: nameCt });
  if (replaceId) q.set('replace', String(replaceId));
  const r = await fetch('/api/files?' + q, { method: 'POST', body });
  const j = await r.json().catch(() => ({}));
  if (!r.ok) throw new Error(j.error || 'upload failed (' + r.status + ')');
  return j.id;
}

async function render() {
  const key = await udkAesGcm();
  const r = await (await fetch('/api/files')).json();
  list.textContent = '';
  const rows = [];
  for (const f of r.files) {
    let name;
    try {
      name = new TextDecoder().decode(await decryptBlob(key, b64urlDecode(f.name_ct)));
    } catch {
      continue;
    }
    const app = appFor(name);
    if (!app) continue;
    const open = el('button', { type: 'button' }, 'open in ' + LABELS[app]);
    open.addEventListener('click', () => edit({ id: f.id, name }, app, personalFile(key)));
    rows.push(el('p', {}, el('strong', {}, name), ' ', open));
  }
  status.textContent = rows.length
    ? 'documents open in your browser; the server only stores them encrypted.'
    : 'no documents to edit yet (upload a .docx above).';
  list.append(...rows);
}

// Read and save for a member's own file, under their user data key.
const personalFile = (key) => ({
  async read(file) {
    const res = await fetch('/api/files/dl?id=' + file.id);
    if (!res.ok) throw new Error('download failed (' + res.status + ')');
    return await decryptBlob(key, new Uint8Array(await res.arrayBuffer()));
  },
  save: (name, bytes, file) => upload(key, name, bytes, file ? file.id : null),
  done: render,
});

// `io.read(file)` gives the plaintext; `io.save(name, bytes, file)` stores it (`file` null for a
// new one) and gives its id. Keys stay with `io`: the app only ever sees bytes.
export function edit(file, app, io) {
  let current = { ...file };
  let dirty = false;
  const note = el('span', { className: 'hint', role: 'status' }, 'opening ' + current.name + '…');
  const close = el('button', { type: 'button' }, 'close');
  const frame = el('iframe', {
    title: LABELS[app],
    src: `${officeOrigin}/relay.html?app=${app}&v=${apps[app]}&author=${encodeURIComponent(author)}`,
    allow: 'clipboard-read; clipboard-write; fullscreen',
  });
  frame.style.cssText = 'flex:1;border:0;width:100%';
  const overlay = el('div', {}, el('div', { className: 'mail-tools' }, close, ' ', note), frame);
  overlay.style.cssText = 'position:fixed;inset:0;z-index:50;display:flex;flex-direction:column;background:var(--bg,#111)';
  document.body.append(overlay);
  const guard = (e) => { if (dirty) { e.preventDefault(); e.returnValue = ''; } };
  window.addEventListener('beforeunload', guard);

  const onMessage = async (e) => {
    if (e.origin !== officeOrigin || e.source !== frame.contentWindow) return;
    const d = e.data || {};
    try {
      if (d.type === app + ':ready') {
        // A new document: the app starts blank, and its first Save creates the file.
        if (current.blank) { note.textContent = 'new document: Save puts it in your drive'; return; }
        const plain = await io.read(current);
        frame.contentWindow.postMessage({ type: app + ':open', name: current.name, bytes: plain.buffer }, officeOrigin, [plain.buffer]);
        note.textContent = current.name;
      } else if (d.type === app + ':save') {
        const bytes = new Uint8Array(d.bytes);
        const sameFile = !current.blank && !d.saveAs && d.name === current.name;
        note.textContent = 'encrypting and saving ' + d.name + '…';
        const id = await io.save(d.name, bytes, sameFile ? current : null);
        if (d.saveAs || current.blank) current = { id, name: d.name };
        // A conflict saved it as a copy: later saves go to the copy.
        else if (sameFile && id !== current.id) current = { ...current, id };
        note.textContent = (sameFile ? 'saved ' : 'saved a new file: ') + d.name;
        // The contract's `saved`: a save that carries an `id` is answered once it is stored, so
        // the app clears its dirty flag. A save without one counts as done when posted.
        if (d.id !== undefined) frame.contentWindow.postMessage({ type: app + ':saved', id: d.id }, officeOrigin);
      } else if (d.type === app + ':dirty') {
        dirty = !!d.dirty;
      } else if (d.type === app + ':failed' || d.type === 'office:failed') {
        note.textContent = 'the editor couldn\'t start: ' + (d.error || 'unknown error');
      }
    } catch (err) {
      note.textContent = 'error: ' + err.message;
    }
  };
  window.addEventListener('message', onMessage);
  close.addEventListener('click', async () => {
    if (dirty && !confirm('Close without saving your changes?')) return;
    window.removeEventListener('message', onMessage);
    window.removeEventListener('beforeunload', guard);
    overlay.remove();
    await io.done();
  });
}

if (!shared) {
  await waitForKey();
  await render();
}
