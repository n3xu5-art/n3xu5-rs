// Drive (docs/design/DRIVE.md): one page for a member's files and folders. Names and bodies are
// sealed here with the user data key; the server stores ciphertext and the tree's shape.
import { udkAesGcm, encryptBlob, decryptBlob, b64urlEncode } from '/udk.mjs';
import { whenUnlocked } from '/unlock.mjs';

const $ = (id) => document.getElementById(id);
const listEl = $('drive-list');
const statusEl = $('drive-status');
const crumbsEl = $('drive-crumbs');
const dialog = $('drive-dialog');
const search = $('drive-search');
// The editor needs an office host; a site without one still has a working drive.
const office = $('office') ? await import('/office.mjs') : null;
$('office')?.setAttribute('hidden', ''); // It only carries the host's address here.

let key;
let view = 'root'; // or 'trash'
let cwd = null; // folder id; null is My Drive's root
let folders = new Map(); // id → { id, parent_id, name, deleted_at }
let files = new Map(); // id → { id, folder_id, name, size, uploaded_at, deleted_at }

const b64urlDecode = (s) => Uint8Array.from(
  atob(s.replace(/-/g, '+').replace(/_/g, '/') + '=='.slice(0, (4 - (s.length % 4)) % 4)),
  (c) => c.charCodeAt(0),
);
const seal = async (name) => b64urlEncode(await encryptBlob(key, new TextEncoder().encode(name)));
const open = async (ct) => {
  try { return new TextDecoder().decode(await decryptBlob(key, b64urlDecode(ct))); } catch { return 'unreadable name'; }
};
const size = (n) => (n >= 1073741824 ? (n / 1073741824).toFixed(1) + ' GB'
  : n >= 1048576 ? (n / 1048576).toFixed(1) + ' MB' : Math.max(1, Math.round(n / 1024)) + ' KB');
const date = (t) => new Date(t * 1000).toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' });
const say = (text, bad) => { statusEl.textContent = text; statusEl.className = bad ? 'err' : 'hint'; };

function el(tag, props = {}, ...children) {
  const e = Object.assign(document.createElement(tag), props);
  e.append(...children);
  return e;
}

async function post(path, body) {
  const r = await fetch(path, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
  const j = await r.json().catch(() => ({}));
  if (!r.ok) throw new Error(j.error || 'that didn\'t work (' + r.status + ')');
  return j;
}
const acting = (fn) => async (...args) => {
  try { await fn(...args); } catch (e) { say(e.message, true); }
};

async function load() {
  const r = await (await fetch('/api/drive/list')).json();
  folders = new Map();
  for (const f of r.folders) folders.set(f.id, { ...f, name: await open(f.name_ct) });
  files = new Map();
  for (const f of r.files) files.set(f.id, { ...f, name: await open(f.name_ct) });
  $('drive-used').textContent = size(r.used) + ' of ' + size(r.quota) + ' used';
  if (cwd !== null && (!folders.has(cwd) || folders.get(cwd).deleted_at)) cwd = null;
  render();
}

const byName = (a, b) => a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: 'base' });
const liveFolders = () => [...folders.values()].filter((f) => !f.deleted_at);
const liveFiles = () => [...files.values()].filter((f) => !f.deleted_at);

function go(id) { view = 'root'; cwd = id; search.value = ''; render(); }

function renderCrumbs() {
  const parts = [];
  if (view === 'trash') {
    parts.push(el('span', { textContent: 'Trash' }));
  } else {
    const chain = [];
    for (let f = folders.get(cwd); f; f = folders.get(f.parent_id)) chain.unshift(f);
    const link = (name, id) => {
      const a = el('a', { href: '#', textContent: name });
      a.addEventListener('click', (e) => { e.preventDefault(); go(id); });
      dropTarget(a, id);
      return a;
    };
    parts.push(chain.length ? link('My Drive', null) : el('span', { textContent: 'My Drive' }));
    chain.forEach((f, i) => {
      parts.push(' / ', i === chain.length - 1 ? el('span', { textContent: f.name }) : link(f.name, f.id));
    });
  }
  crumbsEl.replaceChildren(...parts);
  $('go-root').toggleAttribute('data-on', view === 'root');
  $('go-trash').toggleAttribute('data-on', view === 'trash');
}

// Drag a row onto a folder to move it.
function dropTarget(node, folderId) {
  node.addEventListener('dragover', (e) => {
    if (e.dataTransfer.types.includes('text/x-drive')) { e.preventDefault(); e.stopPropagation(); node.classList.add('drive-over'); }
  });
  node.addEventListener('dragleave', () => node.classList.remove('drive-over'));
  node.addEventListener('drop', acting(async (e) => {
    node.classList.remove('drive-over');
    const moving = e.dataTransfer.getData('text/x-drive');
    if (!moving) return;
    e.preventDefault();
    e.stopPropagation();
    const [kind, id] = moving.split(':');
    await post('/api/drive/move', { kind, id: Number(id), folder_id: folderId });
    await load();
  }));
}

function menuFor(item, kind) {
  const button = el('button', { type: 'button', textContent: '⋯', ariaLabel: 'actions for ' + item.name, className: 'drive-dots' });
  button.setAttribute('aria-haspopup', 'true');
  button.setAttribute('aria-expanded', 'false');
  button.addEventListener('click', (e) => { e.stopPropagation(); showMenu(button, actions(item, kind)); });
  return button;
}

function actions(item, kind) {
  if (view === 'trash') {
    return [
      ['Restore', acting(async () => { await post('/api/drive/restore', { kind, id: item.id }); await load(); })],
      ['Delete forever', acting(async () => {
        if (!(await confirmIt('Delete "' + item.name + '" forever?', 'It can\'t be recovered.', 'Delete forever'))) return;
        await post(kind === 'file' ? '/api/files/purge' : '/api/drive/purge', { id: item.id });
        await load();
      })],
    ];
  }
  const list = [['Open', () => openItem(item, kind)]];
  if (kind === 'file') list.push(['Download', acting(() => download(item))]);
  list.push(
    ['Rename', acting(async () => {
      const name = await askName('Rename', item.name);
      if (!name || name === item.name) return;
      await post('/api/drive/rename', { kind, id: item.id, name_ct: await seal(name) });
      await load();
    })],
    ['Move to…', acting(() => moveDialog(item, kind))],
    ['Move to Trash', acting(async () => {
      await post(kind === 'file' ? '/api/files/del' : '/api/drive/trash', { id: item.id });
      say('Moved "' + item.name + '" to Trash.');
      await load();
    })],
  );
  return list;
}

let openMenu = null;
function closeMenu() {
  if (!openMenu) return;
  openMenu.anchor.setAttribute('aria-expanded', 'false');
  openMenu.node.remove();
  openMenu = null;
}
function showMenu(anchor, items) {
  const again = openMenu && openMenu.anchor === anchor;
  closeMenu();
  if (again) return;
  const node = el('div', { className: 'drive-menu' });
  for (const [label, fn] of items) {
    const b = el('button', { type: 'button', textContent: label });
    b.addEventListener('click', () => { closeMenu(); fn(); });
    node.append(b);
  }
  anchor.after(node);
  anchor.setAttribute('aria-expanded', 'true');
  openMenu = { anchor, node };
  node.querySelector('button').focus();
}
document.addEventListener('click', closeMenu);
document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape' && openMenu) { const a = openMenu.anchor; closeMenu(); a.focus(); }
});

function row(item, kind) {
  const name = el('button', { type: 'button', className: 'drive-name', textContent: (kind === 'folder' ? '▸ ' : '') + item.name });
  name.addEventListener('click', () => { if (view !== 'trash') openItem(item, kind); });
  const when = view === 'trash' ? item.deleted_at : item.uploaded_at;
  const tr = el(
    'tr', {},
    el('td', {}, name),
    el('td', { textContent: when ? date(when) : '' }),
    el('td', { textContent: kind === 'file' ? size(item.size) : '' }),
    el('td', { className: 'drive-act' }, menuFor(item, kind)),
  );
  if (view !== 'trash') {
    tr.draggable = true;
    tr.addEventListener('dragstart', (e) => e.dataTransfer.setData('text/x-drive', kind + ':' + item.id));
    if (kind === 'folder') dropTarget(tr, item.id);
  }
  return tr;
}

function render() {
  closeMenu();
  renderCrumbs();
  const q = search.value.trim().toLowerCase();
  let rowsFolders;
  let rowsFiles;
  if (view === 'trash') {
    // What was trashed on its own: a folder's contents go with the folder.
    const gone = (id) => folders.get(id)?.deleted_at;
    rowsFolders = [...folders.values()].filter((f) => f.deleted_at && !gone(f.parent_id));
    rowsFiles = [...files.values()].filter((f) => f.deleted_at && !gone(f.folder_id));
  } else if (q) {
    rowsFolders = liveFolders().filter((f) => f.name.toLowerCase().includes(q));
    rowsFiles = liveFiles().filter((f) => f.name.toLowerCase().includes(q));
  } else {
    rowsFolders = liveFolders().filter((f) => f.parent_id === cwd);
    rowsFiles = liveFiles().filter((f) => f.folder_id === cwd);
  }
  rowsFolders.sort(byName);
  rowsFiles.sort(byName);
  if (!rowsFolders.length && !rowsFiles.length) {
    listEl.replaceChildren(el('p', {
      className: 'drive-empty',
      textContent: view === 'trash' ? 'Trash is empty.'
        : q ? 'Nothing matches that.'
          : 'Nothing here yet. Drop files here, or use + New.',
    }));
    return;
  }
  const head = el('tr', {}, ...['Name', view === 'trash' ? 'Deleted' : 'Modified', 'Size', ''].map((t) => el('th', { scope: 'col', textContent: t })));
  const table = el('table', { className: 'drive-table' }, head, ...rowsFolders.map((f) => row(f, 'folder')), ...rowsFiles.map((f) => row(f, 'file')));
  const parts = [table];
  if (view === 'trash') {
    parts.push(el('p', { className: 'hint', textContent: 'Items here count toward your storage and are deleted after 30 days.' }));
    const empty = el('button', { type: 'button', textContent: 'Empty Trash' });
    empty.addEventListener('click', acting(async () => {
      if (!(await confirmIt('Empty Trash?', 'Everything in it will be deleted forever.', 'Empty Trash'))) return;
      await post('/api/files/purge', { all: true });
      await load();
    }));
    parts.push(empty);
  }
  listEl.replaceChildren(...parts);
}

async function readFile(file) {
  const res = await fetch('/api/files/dl?id=' + file.id);
  if (!res.ok) throw new Error('download failed (' + res.status + ')');
  return await decryptBlob(key, new Uint8Array(await res.arrayBuffer()));
}

async function download(file) {
  say('Downloading ' + file.name + '…');
  const url = URL.createObjectURL(new Blob([await readFile(file)], { type: 'application/octet-stream' }));
  const a = el('a', { href: url, download: file.name });
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 60000);
  say('');
}

async function upload(name, bytes, file, folder) {
  const q = new URLSearchParams({ name: await seal(name) });
  if (file) q.set('replace', String(file.id));
  else if (folder !== null) q.set('folder', String(folder));
  const r = await fetch('/api/files?' + q, { method: 'POST', body: await encryptBlob(key, bytes) });
  const j = await r.json().catch(() => ({}));
  if (!r.ok) throw new Error(j.error === 'quota exceeded' ? 'You\'re out of storage.' : j.error || 'upload failed (' + r.status + ')');
  return j.id;
}

const editorIo = (folder) => ({
  read: readFile,
  save: (name, bytes, file) => upload(name, bytes, file, folder),
  done: load,
});

function openItem(item, kind) {
  if (kind === 'folder') { go(item.id); return; }
  const app = office && office.appFor(item.name);
  if (app) office.edit({ id: item.id, name: item.name }, app, editorIo(item.folder_id));
  else acting(download)(item);
}

function newDocument(name) {
  const app = office.appFor(name);
  office.edit({ id: null, name, blank: true }, app, editorIo(cwd));
}

function dialogOpen(build) {
  return new Promise((resolve) => {
    const done = (v) => { dialog.close(); resolve(v); };
    dialog.replaceChildren(build(done));
    dialog.addEventListener('cancel', () => resolve(null), { once: true });
    dialog.showModal();
  });
}
const buttons = (done, label, get) => {
  const cancel = el('button', { type: 'button', textContent: 'Cancel' });
  cancel.addEventListener('click', () => done(null));
  const ok = el('button', { type: 'submit', textContent: label });
  return { cancel, ok, get };
};
function form(done, title, body, label, get) {
  const { cancel, ok } = buttons(done, label);
  const f = el('form', {}, el('h2', { textContent: title }), ...body, el('p', { className: 'drive-buttons' }, cancel, ' ', ok));
  f.addEventListener('submit', (e) => { e.preventDefault(); done(get()); });
  return f;
}
const askName = (title, value) => dialogOpen((done) => {
  const input = el('input', { value, ariaLabel: 'name', required: true, maxLength: 240 });
  setTimeout(() => {
    input.focus();
    const dot = value.lastIndexOf('.');
    input.setSelectionRange(0, dot > 0 ? dot : value.length);
  });
  return form(done, title, [input], 'OK', () => input.value.trim());
});
const confirmIt = (title, text, label) => dialogOpen((done) => form(done, title, [el('p', { textContent: text })], label, () => true));

async function moveDialog(item, kind) {
  // A folder can't go inside itself or its own folders.
  const within = (f) => { for (; f; f = folders.get(f.parent_id)) if (kind === 'folder' && f.id === item.id) return true; return false; };
  const pathOf = (f) => { const p = []; for (; f; f = folders.get(f.parent_id)) p.unshift(f.name); return p.join(' / '); };
  const choices = liveFolders().filter((f) => !within(f)).map((f) => [f.id, pathOf(f)]).sort((a, b) => a[1].localeCompare(b[1]));
  const picked = await dialogOpen((done) => {
    const select = el('select', { ariaLabel: 'destination' }, el('option', { value: '', textContent: 'My Drive' }),
      ...choices.map(([id, path]) => el('option', { value: String(id), textContent: path })));
    return form(done, 'Move "' + item.name + '"', [select], 'Move', () => select.value);
  });
  if (picked === null) return;
  await post('/api/drive/move', { kind, id: item.id, folder_id: picked === '' ? null : Number(picked) });
  await load();
}

// Files with their paths inside the dropped or chosen folders.
async function uploadAll(entries) {
  const made = new Map();
  const base = cwd;
  const folderFor = async (parts) => {
    let parent = base;
    let path = '';
    for (const part of parts) {
      path += '/' + part;
      if (!made.has(path)) {
        const seen = liveFolders().find((f) => f.parent_id === parent && f.name === part);
        made.set(path, seen ? seen.id : (await post('/api/drive/folders', { parent_id: parent, name_ct: await seal(part) })).id);
      }
      parent = made.get(path);
    }
    return parent;
  };
  let done = 0;
  for (const { file, path } of entries) {
    say('Encrypting and uploading ' + (done + 1) + ' of ' + entries.length + ': ' + file.name);
    const folder = await folderFor(path);
    await upload(file.name, new Uint8Array(await file.arrayBuffer()), null, folder);
    done += 1;
  }
  say(done === 1 ? 'Uploaded.' : 'Uploaded ' + done + ' files.');
  await load();
}

const entryFiles = async (entry, path) => {
  if (entry.isFile) return [{ file: await new Promise((ok, no) => entry.file(ok, no)), path }];
  const reader = entry.createReader();
  const out = [];
  for (;;) {
    const batch = await new Promise((ok, no) => reader.readEntries(ok, no));
    if (!batch.length) return out;
    for (const e of batch) out.push(...await entryFiles(e, [...path, entry.name]));
  }
};

function wire() {
  const newItems = [
    ['New folder', acting(async () => {
      const name = await askName('New folder', 'Untitled folder');
      if (!name) return;
      await post('/api/drive/folders', { parent_id: cwd, name_ct: await seal(name) });
      await load();
    })],
  ];
  const canMake = (ext) => office && office.appFor('x.' + ext);
  if (canMake('docx')) newItems.push(['Document', () => newDocument('Untitled document.docx')]);
  if (canMake('xlsx')) newItems.push(['Spreadsheet', () => newDocument('Untitled spreadsheet.xlsx')]);
  if (canMake('pptx')) newItems.push(['Presentation', () => newDocument('Untitled presentation.pptx')]);
  newItems.push(['Upload files', () => $('drive-files').click()], ['Upload folder', () => $('drive-folder').click()]);
  $('new-btn').addEventListener('click', (e) => {
    e.stopPropagation();
    showMenu($('new-btn'), newItems);
  });
  $('go-root').addEventListener('click', (e) => { e.preventDefault(); go(null); });
  $('go-trash').addEventListener('click', (e) => { e.preventDefault(); view = 'trash'; search.value = ''; render(); });
  search.addEventListener('input', render);
  $('drive-files').addEventListener('change', acting(async (e) => {
    const chosen = [...e.target.files].map((file) => ({ file, path: [] }));
    e.target.value = '';
    await uploadAll(chosen);
  }));
  $('drive-folder').addEventListener('change', acting(async (e) => {
    const chosen = [...e.target.files].map((file) => ({ file, path: file.webkitRelativePath.split('/').slice(0, -1) }));
    e.target.value = '';
    await uploadAll(chosen);
  }));
  const main = $('drive-main');
  main.addEventListener('dragover', (e) => {
    if (e.dataTransfer.types.includes('Files') && view !== 'trash') { e.preventDefault(); main.classList.add('drive-over'); }
  });
  main.addEventListener('dragleave', (e) => { if (e.target === main) main.classList.remove('drive-over'); });
  main.addEventListener('drop', acting(async (e) => {
    main.classList.remove('drive-over');
    if (!e.dataTransfer.types.includes('Files') || view === 'trash') return;
    e.preventDefault();
    const entries = [...e.dataTransfer.items].map((i) => i.webkitGetAsEntry()).filter(Boolean);
    const chosen = [];
    for (const entry of entries) chosen.push(...await entryFiles(entry, []));
    await uploadAll(chosen);
  }));
}

await whenUnlocked();
key = await udkAesGcm();
wire();
await load();
