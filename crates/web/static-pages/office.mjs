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
// The craft-web-host contract majors this page speaks (CONNECTORS.md §1.3). An app announces its
// contract in `<app>:ready` as `version`; a build that announces any other (or none) opens without
// Drive, so a release that changes the contract can never silently break saving.
const CONTRACTS = ['1'];
export const knownContract = (version) => CONTRACTS.includes(String(version ?? '').split('.')[0]);

export const LABELS = { wordcraft: 'WordCraft', gridcraft: 'GridCraft', deckcraft: 'DeckCraft', pdfcraft: 'PdfCraft', figcraft: 'FigCraft', cadcraft: 'CADCraft', filmcraft: 'FilmCraft' };

export function appFor(name) {
  const ext = (name.split('.').pop() || '').toLowerCase();
  for (const [app, exts] of Object.entries(EXTENSIONS)) {
    if (apps[app] && exts.includes(ext)) return app;
  }
  return null;
}

// Open in desktop app (D-24 and CONNECTORS.md §2, Stage 0): the file is decrypted here and
// downloaded, the member's operating system opens it in whichever app owns the type (a Craft
// desktop app, LibreOffice, Krita), and the edited copy is uploaded back, encrypted here. It reads
// and saves through the same `io` as the in-browser apps, so keys stay with `io`.
const LIBREOFFICE = ['ods', 'odt', 'odp', 'xlsx', 'docx', 'pptx'];
const KRITA = ['kra', 'ora'];
const DESKTOP = new Set([...LIBREOFFICE, ...KRITA, ...Object.values(EXTENSIONS).flat()]);
const extOf = (name) => (name.includes('.') ? name.split('.').pop().toLowerCase() : '');
export const opensLocally = (name) => DESKTOP.has(extOf(name));

// "I have the desktop apps" is a fact about this computer, not the account, so it lives in this
// browser's storage (which may be off or empty: then it's simply off).
const PREFER_DESKTOP = 'n3xu5.desktop-apps';
export function prefersDesktop() {
  try { return localStorage.getItem(PREFER_DESKTOP) === '1'; } catch { return false; }
}
export function setPrefersDesktop(on) {
  try { if (on) localStorage.setItem(PREFER_DESKTOP, '1'); else localStorage.removeItem(PREFER_DESKTOP); } catch { /* not kept */ }
}
// Which open comes first for a file: the desktop app when the member says they have them, or when
// no in-browser app opens the type; otherwise the in-browser app.
export const desktopFirst = (name) => opensLocally(name) && (prefersDesktop() || !appFor(name));

// The preference as a checkbox, for any page that offers these opens.
export function desktopToggle(onChange) {
  const box = el('input', { type: 'checkbox', checked: prefersDesktop() });
  box.addEventListener('change', () => { setPrefersDesktop(box.checked); if (onChange) onChange(); });
  return el('label', { className: 'hint' }, box, ' I have the desktop apps on this computer (list them first)');
}

// One line under an app's option when it opens this kind of file only in part. GridCraft 0.19.1
// imports `.ods` as values and can't write it (upstream/artcraft/0003-gridcraft-ods.md).
export function caveat(name, app) {
  return app === 'gridcraft' && extOf(name) === 'ods'
    ? 'opens the data; formulas and formatting stay in the original; saving makes an .xlsx copy'
    : '';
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
    const local = opensLocally(name);
    if (!app && !local) continue;
    const row = el('p', {}, el('strong', {}, name));
    const opens = [];
    if (local) {
      const open = el('button', { type: 'button' }, 'open in desktop app');
      open.addEventListener('click', () => openLocally({ id: f.id, name }, personalFile(key)));
      opens.push(open);
    }
    if (app) {
      const open = el('button', { type: 'button' }, 'open in ' + LABELS[app]);
      open.addEventListener('click', () => edit({ id: f.id, name }, app, personalFile(key)));
      if (desktopFirst(name)) opens.push(open); else opens.unshift(open);
    }
    for (const open of opens) row.append(' ', open);
    const note = app ? caveat(name, app) : '';
    if (note) row.append(el('br'), el('span', { className: 'hint' }, note));
    rows.push(row);
  }
  status.textContent = rows.length
    ? 'documents open in your browser, or in a desktop app on your computer; the server only stores them encrypted.'
    : 'no documents to edit yet (upload a .docx above).';
  list.append(...rows);
  if (rows.length) list.append(el('p', {}, desktopToggle(render)));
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
  // False once the app announces a contract this page doesn't know: then nothing is sent to it
  // and nothing it sends is stored.
  let linked = true;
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
      if (!linked) {
        // Said once, beside the explanation and its download button, which stay.
        if (d.type === app + ':save' && !note.querySelector('.unsaved')) {
          note.append(el('span', { className: 'unsaved' }, ' Your save wasn\'t stored.'));
        }
        return;
      }
      if (d.type === app + ':ready' && !knownContract(d.version)) {
        linked = false;
        const v = d.version === undefined ? 'no version' : 'version ' + String(d.version);
        note.textContent = `${LABELS[app]}${d.appVersion ? ' ' + d.appVersion : ''} speaks a newer way of talking to n3xu5 (${v}) that this page doesn't know yet, so it can't open or save your files here. `;
        if (!current.blank) {
          const copy = el('button', { type: 'button' }, 'download a decrypted copy');
          copy.addEventListener('click', async () => {
            try {
              const url = URL.createObjectURL(new Blob([await io.read(current)], { type: 'application/octet-stream' }));
              el('a', { href: url, download: current.name }).click();
              setTimeout(() => URL.revokeObjectURL(url), 60000);
            } catch (err) {
              note.textContent = 'error: ' + err.message;
            }
          });
          note.append(copy);
        }
        return;
      }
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

// Download the decrypted file, then take the edited copy back. An upload in the same format
// replaces the original (`io.save` with the file, so `?replace=` or a shared folder's revision); one
// LibreOffice saved in another format becomes a new file beside it.
export async function openLocally(file, io) {
  let current = { ...file };
  const url = URL.createObjectURL(new Blob([await io.read(current)], { type: 'application/octet-stream' }));
  el('a', { href: url, download: current.name }).click();
  setTimeout(() => URL.revokeObjectURL(url), 60000);

  const note = el('p', { className: 'hint', role: 'status' });
  const pick = el('input', { type: 'file', accept: '.' + extOf(current.name) });
  const done = el('button', { type: 'button' }, 'done');
  const box2 = el(
    'div', { className: 'panel', role: 'dialog', ariaLabel: 'Open in desktop app' },
    el('h2', {}, 'open in desktop app'),
    el('p', {}, 'A decrypted copy of ', el('strong', {}, current.name), ' is downloading. Open it from your downloads: your computer picks the app for .' + extOf(current.name) + ' files (a Craft app, LibreOffice or Krita). Edit, and save it as .' + extOf(current.name) + ' (if the app asks which format, keep the current one).'),
    el('p', {}, el('label', {}, 'upload edited version: ', pick)),
    note,
    el('p', { className: 'hint' }, 'It\'s encrypted in this tab before upload and replaces the original. The downloaded copy on your computer isn\'t encrypted: delete it when you\'re done.'),
    el('p', {}, desktopToggle()),
    el('p', {}, done),
  );
  const overlay = el('div', {}, box2);
  overlay.style.cssText = 'position:fixed;inset:0;z-index:50;display:flex;align-items:center;justify-content:center;padding:16px;background:rgba(0,0,0,.6)';
  box2.style.cssText = 'max-width:36rem;width:100%;background:var(--bg,#111)';
  document.body.append(overlay);
  pick.focus();

  pick.addEventListener('change', async () => {
    const picked = pick.files[0];
    if (!picked) return;
    try {
      const bytes = new Uint8Array(await picked.arrayBuffer());
      const same = extOf(picked.name) === extOf(current.name);
      note.textContent = 'encrypting and saving ' + (same ? current.name : picked.name) + '…';
      const id = await io.save(same ? current.name : picked.name, bytes, same ? current : null);
      // A conflict in a shared folder kept it as a copy: later uploads go to the copy.
      if (same && id !== current.id) current = { ...current, id };
      note.textContent = same ? 'saved over ' + current.name + '.' : 'saved as a new file: ' + picked.name + '.';
    } catch (err) {
      note.textContent = 'error: ' + err.message;
    }
    pick.value = '';
  });
  done.addEventListener('click', async () => {
    overlay.remove();
    await io.done();
  });
}

if (!shared) {
  await waitForKey();
  await render();
}
