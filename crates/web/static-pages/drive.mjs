// Drive (docs/design/DRIVE.md): one page for a member's files and folders, shared or not. My Drive
// is sealed here with the user data key and a shared folder with its group key; the server stores
// ciphertext and the tree's shape. A `source` below is one of those two roots.
import { udkAesGcm, encryptBlob, decryptBlob, keyInfo } from '/udk.mjs';
import { whenUnlocked } from '/unlock.mjs';
import * as w from '/words.mjs';
import { address, bodyKey, newFileKey, newLink, openFileKey, openName, openOwnLink, sealName } from '/link-keys.mjs';
import {
  listGroups, groupDetail, lookUp, createGroup, addMember, removeMember, leaveGroup, deleteGroup,
  openKeys, sealBytes, openBytes, sealText, openText,
} from '/groups.mjs';

const $ = (id) => document.getElementById(id);
const listEl = $('drive-list');
const statusEl = $('drive-status');
const crumbsEl = $('drive-crumbs');
const dialog = $('drive-dialog');
const search = $('drive-search');
search.placeholder = w.SEARCH_FILES;
// The editor needs an office host; a site without one still has a working drive.
const office = $('office') ? await import('/office.mjs') : null;
$('office')?.setAttribute('hidden', ''); // It only carries the host's address here.

const MAX_UPLOAD = Number($('drive-module').dataset.maxUpload);
const MAX_FILE = MAX_UPLOAD - 28; // Less the IV and tag.
let key;
let dataKey;
let view = 'root'; // or 'trash', 'shared'
let cwd = null; // folder id; null is the root of the current source
let source; // My Drive, or a shared folder
let folders = new Map(); // id → { id, parent_id, name, deleted_at }
let files = new Map(); // id → { id, folder_id, name, size, uploaded_at, deleted_at }
let sharedRows = [];

const date = (t) => new Date(t * 1000).toLocaleDateString(undefined, { year: 'numeric', month: 'short', day: 'numeric' });
/** One line for the member, with a way back when there is one. */
const say = (text, bad, undo) => {
  statusEl.textContent = text;
  statusEl.className = bad ? 'err' : 'hint';
  if (!undo) return;
  const b = el('button', { type: 'button', textContent: w.UNDO });
  b.addEventListener('click', acting(async () => { b.disabled = true; await undo(); await load(); }));
  statusEl.append(' ', b);
};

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
/** The upload that shows on the page: how far it is, and a way to stop it. */
let onWay = null;
class Stopped extends Error {}
/** Send a file's bytes. `fetch` can't say how many went, so this is the older way. */
const send = (path, body) => new Promise((ok, no) => {
  const x = new XMLHttpRequest();
  const way = onWay;
  x.open('POST', path);
  x.upload.onprogress = (e) => way?.moved(e.loaded / (e.total || 1));
  x.onload = () => {
    let said = {};
    try { said = JSON.parse(x.responseText); } catch { /* No reason came. */ }
    ok({ ok: x.status >= 200 && x.status < 300, status: x.status, said });
  };
  x.onerror = () => no(new Error('The connection broke, so this file did not go up.'));
  x.onabort = () => no(new Stopped());
  if (way?.stopped) { no(new Stopped()); return; }
  if (way) way.end = () => x.abort();
  x.send(body);
});
const acting = (fn) => async (...args) => {
  try { await fn(...args); } catch (e) { say(e.message, true); }
};

// My Drive. A save names the version it started from, so a second tab or device can't silently
// overwrite a newer save (DRIVE-ADAPTER.md §5).
const versions = new Map();
// The files that have a key of their own, because they have a link (SHARING.md §4.3). A save must use the same
// key and say so, or the server ends the links.
const ownKeys = new Map(); // id → key_ct
const ownKey = (file) => {
  const key_ct = file && ownKeys.get(file.id);
  return key_ct ? openFileKey(key, key_ct) : undefined;
};
const mine = {
  shared: false,
  async list() {
    const r = await (await fetch('/api/drive/list')).json();
    ownKeys.clear();
    for (const f of r.files) {
      versions.set(f.id, f.version);
      if (f.key_ct) ownKeys.set(f.id, f.key_ct);
    }
    $('drive-used').textContent = w.size(r.used) + ' of ' + w.size(r.quota) + ' used';
    const named = (f) => openName(key, f).catch(() => 'unreadable name').then((name) => ({ ...f, name }));
    return [await Promise.all(r.folders.map(named)), await Promise.all(r.files.map(named))];
  },
  newFolder: async (parent, name) => (await post('/api/drive/folders', { parent_id: parent, name_ct: await sealName(key, name) })).id,
  async rename(kind, item, name) {
    const own = kind === 'file' ? await ownKey(item) : undefined;
    return post('/api/drive/rename', { kind, id: item.id, name_ct: await sealName(key, name, own), key_ct: own?.key_ct });
  },
  move: (kind, id, folder) => post('/api/drive/move', { kind, id, folder_id: folder }),
  trash: (kind, id) => post(kind === 'file' ? '/api/files/del' : '/api/drive/trash', { id }),
  restore: (kind, id) => post('/api/drive/restore', { kind, id }),
  purge: (kind, id) => post(kind === 'file' ? '/api/files/purge' : '/api/drive/purge', { id }),
  async read(file) {
    const res = await fetch('/api/files/dl?id=' + file.id);
    if (!res.ok) throw new Error('download failed (' + res.status + ')');
    return await decryptBlob(await bodyKey(key, { key_ct: ownKeys.get(file.id) }), new Uint8Array(await res.arrayBuffer()));
  },
  async upload(name, bytes, file, folder) {
    const own = await ownKey(file);
    const q = new URLSearchParams({ name: await sealName(key, name, own) });
    if (own) q.set('key', own.key_ct);
    if (file) {
      q.set('replace', String(file.id));
      if (versions.has(file.id)) q.set('if', versions.get(file.id));
    } else if (folder !== null) q.set('folder', String(folder));
    const r = await send('/api/files?' + q, await encryptBlob(own ? own.key : key, bytes));
    const j = r.said;
    if (file && r.status === 409) {
      const keep = await confirmIt('This file changed since you opened it', 'A newer save is already there. Keep yours as a separate copy?', 'keep a copy');
      if (!keep) throw new Error('Not saved: the newer version stays.');
      return await mine.upload(copyName(name), bytes, null, folder);
    }
    if (!r.ok) throw new Error(j.error === 'quota exceeded' ? 'You\'re out of storage.' : j.error || 'upload failed (' + r.status + ')');
    if (file && j.version) versions.set(file.id, j.version);
    return j.id;
  },
  // The file's own key. A file without one gets it now: its name and body go up again, sealed with that key.
  async keyFor(file) {
    // As the file is now: another device can have saved it, renamed it or given it a key since this page loaded.
    const now = (await (await fetch('/api/drive/list')).json()).files.find((f) => f.id === file.id && !f.deleted_at);
    if (!now) throw new Error('This file is not there now. Load the page again.');
    if (now.key_ct) {
      ownKeys.set(file.id, now.key_ct);
      return ownKey(file);
    }
    const [own, name] = [await newFileKey(key), await openName(key, now)];
    const bytes = await mine.read(file);
    const q = new URLSearchParams({ name: await sealName(key, name, own), replace: file.id, key: own.key_ct, if: now.version });
    const r = await send('/api/files?' + q, await encryptBlob(own.key, bytes));
    if (!r.ok) {
      await load();
      throw new Error(r.status === 409 ? 'The file changed in between. Try again.' : r.said.error || 'That did not work (' + r.status + ').');
    }
    versions.set(file.id, r.said.version);
    ownKeys.set(file.id, own.key_ct);
    return own;
  },
};

// A shared folder: the same operations under its group key. A save names the revision it started
// from, so nobody silently overwrites anyone (GROUPS.md §1).
function sharedSource(group, ring, name, owner) {
  const base = '/api/groups/' + group.id;
  const revs = new Map();
  const sealed = (text) => sealText(ring, group, text);
  const named = async (f) => {
    let shown = 'unreadable name';
    try { shown = await openText(ring, f.name_version ?? f.key_version, f.name_ct); } catch { /* shown as unreadable */ }
    return { ...f, name: shown };
  };
  return {
    shared: true, group, ring, name, owner,
    async list() {
      const r = await (await fetch(base + '/tree')).json();
      for (const f of r.files) revs.set(f.id, f.rev);
      const ls = r.files.map(async (f) => ({ ...(await named(f)), uploaded_at: f.updated_at }));
      return [await Promise.all(r.folders.map(named)), await Promise.all(ls)];
    },
    newFolder: async (parent, text) => (await post(base + '/folders', {
      parent_id: parent, name_ct: await sealed(text), key_version: group.key_version,
    })).id,
    rename: async (kind, item, text) => post(base + '/rename', {
      kind, id: item.id, name_ct: await sealed(text), key_version: group.key_version,
    }),
    move: (kind, id, folder) => post(base + '/move', { kind, id, folder_id: folder }),
    trash: (kind, id) => post(base + '/trash', { kind, id }),
    restore: (kind, id) => post(base + '/restore', { kind, id }),
    purge: (kind, id) => post(base + '/purge', { kind, id }),
    async read(file) {
      const res = await fetch(base + '/files/' + file.id);
      if (!res.ok) throw new Error('download failed (' + res.status + ')');
      return await openBytes(ring, file.key_version, new Uint8Array(await res.arrayBuffer()));
    },
    // Someone left and the key changed while this page was open: fetch the new key and go again.
    async refresh() {
      const fresh = (await listGroups('shared')).find((g) => g.id === group.id);
      if (!fresh) throw new Error('You no longer have access to this folder.');
      group = fresh;
      ring = await openKeys(fresh, dataKey);
      this.group = group;
      this.ring = ring;
    },
    async upload(text, bytes, file, folder, retried) {
      const body = await sealBytes(ring, group, bytes);
      const stale = (j) => !retried && j.error === 'stale key_version';
      const again = async () => { await this.refresh(); return await this.upload(text, bytes, file, folder, true); };
      if (file) {
        const q = new URLSearchParams({ rev: revs.get(file.id) ?? 1, key_version: group.key_version });
        const r = await fetch(base + '/files/' + file.id + '?' + q, { method: 'POST', body });
        const j = await r.json().catch(() => ({}));
        if (r.status === 409 && stale(j)) return await again();
        if (r.status === 409) {
          const keep = await confirmIt('Someone saved a newer version', 'Keep yours as a separate copy?', 'keep a copy');
          if (!keep) throw new Error('Not saved: someone else\'s version stays.');
          return await this.upload(copyName(text), bytes, null, folder);
        }
        // No longer in the folder: `refresh` says so. Still in it: the file is gone.
        if (r.status === 404) {
          await this.refresh();
          throw new Error('This file is not in the folder any more, so it was not saved.');
        }
        if (!r.ok) throw new Error(j.error || 'save failed (' + r.status + ')');
        revs.set(file.id, j.rev);
        return file.id;
      }
      const q = new URLSearchParams({ name: await sealed(text), key_version: group.key_version });
      if (folder !== null) q.set('folder', String(folder));
      const r = await send(base + '/files?' + q, body);
      const j = r.said;
      if (r.status === 409 && stale(j)) return await again();
      if (!r.ok) throw new Error(j.error || 'upload failed (' + r.status + ')');
      revs.set(j.id, 1);
      return j.id;
    },
  };
}
const copyName = (name) => {
  const dot = name.lastIndexOf('.');
  return dot > 0 ? name.slice(0, dot) + ' (my copy)' + name.slice(dot) : name + ' (my copy)';
};

async function load() {
  if (view === 'shared') { await loadShared(); return; }
  const [fs, ls] = await source.list();
  folders = new Map(fs.map((f) => [f.id, f]));
  files = new Map(ls.map((f) => [f.id, f]));
  if (cwd !== null && (!folders.has(cwd) || folders.get(cwd).deleted_at)) cwd = null;
  render();
}

async function nameOf(group, ring) {
  try { return await openText(ring, group.name_version, group.name_ct); } catch { return 'unreadable name'; }
}

async function loadShared() {
  const groups = await listGroups('shared');
  sharedRows = [];
  for (const group of groups) {
    const ring = await openKeys(group, dataKey);
    sharedRows.push({ id: group.id, group, ring, name: await nameOf(group, ring), owner: group.role === 'owner' });
  }
  render();
}

async function openShared(row) {
  source = sharedSource(row.group, row.ring, row.name, row.owner);
  view = 'root';
  cwd = null;
  search.value = '';
  await load();
}

async function showMine() {
  source = mine;
  view = 'root';
  cwd = null;
  search.value = '';
  await load();
}

async function showShared() {
  view = 'shared';
  cwd = null;
  search.value = '';
  await load();
}

// After the key changes (someone left), fresh keys and a fresh source.
async function reopen(id) {
  await loadShared();
  const row = sharedRows.find((r) => r.id === id);
  if (row) await openShared(row);
  else await showShared();
}

const byName = (a, b) => a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: 'base' });
const liveFolders = () => [...folders.values()].filter((f) => !f.deleted_at);
const liveFiles = () => [...files.values()].filter((f) => !f.deleted_at);

function go(id) { view = 'root'; cwd = id; search.value = ''; render(); }

function mark(id, on) {
  $(id).toggleAttribute('data-on', on);
  if (on) $(id).setAttribute('aria-current', 'page');
  else $(id).removeAttribute('aria-current');
}

function renderCrumbs() {
  const parts = [];
  const link = (name, onClick, folder) => {
    const a = el('a', { href: '#', textContent: name });
    a.addEventListener('click', (e) => { e.preventDefault(); onClick(); });
    if (folder !== undefined) dropTarget(a, folder);
    return a;
  };
  if (source.shared && view !== 'shared') parts.push(link(w.SHARED_FILES, acting(showShared)), ' / ');
  if (view === 'shared') {
    parts.push(el('span', { textContent: w.SHARED_FILES }));
  } else {
    const rootName = source.shared ? source.name : w.MY_DRIVE;
    const chain = [];
    for (let f = folders.get(cwd); f; f = folders.get(f.parent_id)) chain.unshift(f);
    if (view === 'trash') {
      parts.push(source.shared ? link(rootName, () => go(null)) : null, source.shared ? ' / ' : null, el('span', { textContent: w.TRASH }));
    } else {
      parts.push(chain.length ? link(rootName, () => go(null), null) : el('span', { textContent: rootName }));
      chain.forEach((f, i) => {
        parts.push(' / ', i === chain.length - 1 ? el('span', { textContent: f.name }) : link(f.name, () => go(f.id), f.id));
      });
    }
  }
  crumbsEl.replaceChildren(...parts.filter((p) => p !== null));
  if (source.shared && view !== 'shared') {
    const people = el('button', { type: 'button', textContent: w.PEOPLE, className: 'drive-people' });
    people.addEventListener('click', acting(() => peopleDialog(source)));
    const trash = el('a', { href: '#', textContent: w.TRASH, className: 'drive-space-trash' });
    trash.addEventListener('click', (e) => { e.preventDefault(); view = 'trash'; render(); });
    crumbsEl.append(' ', people, ' ', trash);
  }
  mark('go-root', !source.shared && view === 'root');
  mark('go-shared', view === 'shared' || source.shared);
  mark('go-trash', !source.shared && view === 'trash');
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
    await source.move(kind, Number(id), folderId);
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
  if (view === 'shared') {
    const list = [
      [w.OPEN, acting(() => openShared(item))],
      [w.PEOPLE, acting(async () => peopleDialog(sharedSource(item.group, item.ring, item.name, item.owner)))],
    ];
    if (item.owner) {
      list.push([w.RENAME, acting(async () => {
        const name = await askName(w.RENAME, item.name);
        if (!name || name === item.name) return;
        await post('/api/groups/' + item.id + '/name', {
          name_ct: await sealText(item.ring, item.group, name), name_version: item.group.key_version,
        });
        await load();
      })]);
      list.push([w.DELETE_FOR_EVERYONE, acting(async () => {
        if (!(await confirmIt('Delete "' + item.name + '" for everyone?', 'Everything in it goes, for everyone. This can\'t be undone.', w.DELETE))) return;
        await deleteGroup(item.id);
        await load();
      })]);
    } else {
      list.push([w.LEAVE, acting(async () => {
        if (!(await confirmIt('Leave "' + item.name + '"?', 'You won\'t be able to open it any more.', w.LEAVE))) return;
        await leaveGroup(item.id);
        await load();
      })]);
    }
    return list;
  }
  if (view === 'trash') {
    return [
      [w.RESTORE, acting(async () => { await source.restore(kind, item.id); await load(); })],
      [w.DELETE_FOREVER, acting(async () => {
        if (!(await confirmIt('Delete "' + item.name + '" forever?', 'You cannot undo it.', w.DELETE_FOREVER))) return;
        await source.purge(kind, item.id);
        await load();
      })],
    ];
  }
  const list = [];
  // Open in desktop app (CONNECTORS.md §2, Stage 0): first when the member has the desktop apps on
  // this computer, or when no in-browser app opens the type; otherwise after the in-browser app.
  const desktop = kind === 'file' && office && office.opensLocally(item.name)
    ? ['open in desktop app', acting(() => office.openLocally(item, editorIo(item.folder_id)))]
    : null;
  const app = kind === 'file' && office && office.appFor(item.name);
  const inBrowser = desktop && app
    ? ['open in ' + office.LABELS[app], () => openItem(item, kind), office.caveat(item.name, app)]
    : [w.OPEN, () => openItem(item, kind)];
  if (desktop && office.desktopFirst(item.name)) list.push(desktop, inBrowser);
  else if (desktop) list.push(inBrowser, desktop);
  else list.push(inBrowser);
  if (kind === 'file') list.push([w.DOWNLOAD, acting(() => download(item))]);
  if (!source.shared) list.push([w.SHARE, acting(() => shareDialog(item, kind))]);
  list.push(
    [w.RENAME, acting(async () => {
      const name = await askName(w.RENAME, item.name);
      if (!name || name === item.name) return;
      await source.rename(kind, item, name);
      await load();
    })],
    [w.MOVE, acting(() => moveDialog(item, kind))],
    [w.MOVE_TO_TRASH, acting(async () => {
      await source.trash(kind, item.id);
      const from = source; // Another drive can be open when they press it.
      say('Moved "' + item.name + '" to the trash.' + (item.linked ? ' Its links do not work while it is there.' : ''), false, async () => {
        await from.restore(kind, item.id);
        say('"' + item.name + '" is back.');
      });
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
  for (const [label, fn, hint] of items) {
    const b = el('button', { type: 'button', textContent: label });
    if (hint) b.append(el('span', { className: 'hint', textContent: hint, style: 'display:block' }));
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
  const name = el('button', { type: 'button', className: 'drive-name', dir: 'auto', textContent: (kind === 'folder' ? '▸ ' : '') + item.name });
  name.addEventListener('click', () => { if (view !== 'trash') openItem(item, kind); });
  const when = view === 'trash' ? item.deleted_at : item.uploaded_at;
  if (view === 'shared') {
    return el('tr', {}, el('td', {}, name), el('td', { textContent: item.owner ? 'you' : 'shared with you' }), el('td'),
      el('td', { className: 'drive-act' }, menuFor(item, 'space')));
  }
  const marks = item.linked && view === 'root' ? [' ', el('span', { className: 'hint', textContent: w.HAS_A_LINK })] : [];
  const tr = el(
    'tr', {},
    el('td', {}, name, ...marks),
    el('td', { textContent: when ? date(when) : '' }),
    el('td', { textContent: kind === 'file' ? w.size(item.size) : '' }),
    el('td', { className: 'drive-act' }, menuFor(item, kind)),
  );
  if (view === 'root') {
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
  if (view === 'shared') {
    rowsFolders = sharedRows.filter((r) => r.name.toLowerCase().includes(q));
    rowsFiles = [];
    rowsFolders.sort(byName);
    if (!rowsFolders.length) {
      listEl.replaceChildren(el('p', { className: 'drive-empty', textContent: 'Nothing shared yet. Use "share" on one of your own files or folders.' }));
      return;
    }
    const head = el('tr', {}, ...[w.NAME, 'owner', '', ''].map((t) => el('th', { scope: 'col', textContent: t })));
    listEl.replaceChildren(el('table', { className: 'drive-table' }, head, ...rowsFolders.map((r) => row(r, 'folder'))));
    return;
  }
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
      textContent: view === 'trash' ? w.TRASH_IS_EMPTY
        : q ? w.NOTHING_MATCHES
          : w.DROP_HERE,
    }));
    return;
  }
  const head = el('tr', {}, ...[w.NAME, view === 'trash' ? 'deleted' : w.MODIFIED, w.SIZE, ''].map((t) => el('th', { scope: 'col', textContent: t })));
  const table = el('table', { className: 'drive-table' }, head, ...rowsFolders.map((f) => row(f, 'folder')), ...rowsFiles.map((f) => row(f, 'file')));
  const parts = [table];
  if (view === 'trash') {
    parts.push(el('p', { className: 'hint', textContent: w.KEPT_30_DAYS }));
    if (!source.shared) {
      const empty = el('button', { type: 'button', textContent: w.EMPTY_TRASH });
      empty.addEventListener('click', acting(async () => {
        if (!(await confirmIt('Empty the trash?', 'This deletes everything in it forever. You cannot undo it.', w.EMPTY_TRASH))) return;
        await post('/api/files/purge', { all: true });
        await load();
      }));
      parts.push(empty);
    }
  }
  listEl.replaceChildren(...parts);
}

async function download(file) {
  say('Downloading ' + file.name + '…');
  const url = URL.createObjectURL(new Blob([await source.read(file)], { type: 'application/octet-stream' }));
  const a = el('a', { href: url, download: file.name });
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 60000);
  say('');
}

const editorIo = (folder) => {
  const from = source;
  return {
    read: (file) => from.read(file),
    save: (name, bytes, file) => from.upload(name, bytes, file, folder),
    done: load,
  };
};

function openItem(item, kind) {
  if (view === 'shared') { acting(openShared)(item); return; }
  if (kind === 'folder') { go(item.id); return; }
  const app = office && office.appFor(item.name);
  if (app) office.edit({ id: item.id, name: item.name, key_version: item.key_version }, app, editorIo(item.folder_id));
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
const buttons = (done, label, away) => {
  const cancel = el('button', { type: 'button', textContent: away });
  cancel.addEventListener('click', () => done(null));
  const ok = el('button', { type: 'submit', textContent: label });
  return { cancel, ok };
};
function form(done, title, body, label, get, away = w.CANCEL) {
  const { cancel, ok } = buttons(done, label, away);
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
  return form(done, title, [input], 'ok', () => input.value.trim());
});
const confirmIt = (title, text, label) => dialogOpen((done) => form(done, title, [el('p', { textContent: text })], label, () => true));

async function moveDialog(item, kind) {
  // A folder can't go inside itself or its own folders.
  const within = (f) => { for (; f; f = folders.get(f.parent_id)) if (kind === 'folder' && f.id === item.id) return true; return false; };
  const pathOf = (f) => { const p = []; for (; f; f = folders.get(f.parent_id)) p.unshift(f.name); return p.join(' / '); };
  const choices = liveFolders().filter((f) => !within(f)).map((f) => [f.id, pathOf(f)]).sort((a, b) => a[1].localeCompare(b[1]));
  const picked = await dialogOpen((done) => {
    const select = el('select', { ariaLabel: 'destination' }, el('option', { value: '', textContent: w.MY_DRIVE }),
      ...choices.map(([id, path]) => el('option', { value: String(id), textContent: path })));
    return form(done, 'Move "' + item.name + '"', [select], w.MOVE, () => select.value);
  });
  if (picked === null) return;
  await source.move(kind, item.id, picked === '' ? null : Number(picked));
  await load();
}

// Files with their paths inside the dropped or chosen folders.
async function uploadAll(entries) {
  const made = new Map();
  const base = cwd;
  const [from, here] = [source, liveFolders()]; // They can open another place while it goes.
  const folderFor = async (parts) => {
    let parent = base;
    let path = '';
    for (const part of parts) {
      path += '/' + part;
      if (!made.has(path)) {
        const seen = here.find((f) => f.parent_id === parent && f.name === part);
        made.set(path, seen ? seen.id : await from.newFolder(parent, part));
      }
      parent = made.get(path);
    }
    return parent;
  };
  const big = entries.find(({ file }) => file.size > MAX_FILE);
  if (big) throw new Error('"' + big.file.name + '" is over the ' + w.size(MAX_UPLOAD) + ' limit, so nothing was uploaded.');
  if (onWay) throw new Error('Wait for the other upload, or stop it.');
  const whole = entries.reduce((n, { file }) => n + file.size, 0) || 1;
  const bar = el('progress', { max: 1, value: 0, ariaLabel: 'upload' });
  const stop = el('button', { type: 'button', textContent: w.STOP });
  let done = 0;
  let sent = 0;
  let size = 0;
  const way = onWay = { stopped: false, end: () => {}, moved: (part) => { bar.value = (sent + part * size) / whole; } };
  const row = el('div', { className: 'mail-tools' }, bar, stop);
  statusEl.after(row);
  stop.addEventListener('click', () => { way.stopped = true; stop.disabled = true; way.end(); });
  try {
    for (const { file, path } of entries) {
      say('Encrypting and uploading ' + (done + 1) + ' of ' + entries.length + ': ' + file.name);
      size = file.size;
      const folder = await folderFor(path);
      if (way.stopped) throw new Stopped();
      await from.upload(file.name, new Uint8Array(await file.arrayBuffer()), null, folder);
      sent += file.size;
      done += 1;
    }
    say(done === 1 ? 'Uploaded.' : 'Uploaded ' + done + ' files.');
  } catch (e) {
    if (!(e instanceof Stopped)) throw e;
    say('Stopped. ' + done + ' of ' + entries.length + (entries.length === 1 ? ' file is' : ' files are') + ' in your drive.');
  } finally {
    onWay = null;
    row.remove();
  }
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
    [w.NEW_FOLDER, acting(async () => {
      const name = await askName(w.NEW_FOLDER, '');
      if (!name) return;
      await source.newFolder(cwd, name);
      await load();
    })],
  ];
  const canMake = (ext) => office && office.appFor('x.' + ext);
  if (canMake('docx')) newItems.push(['document', () => newDocument('Untitled document.docx')]);
  if (canMake('xlsx')) newItems.push(['spreadsheet', () => newDocument('Untitled spreadsheet.xlsx')]);
  if (canMake('pptx')) newItems.push(['presentation', () => newDocument('Untitled presentation.pptx')]);
  newItems.push([w.UPLOAD_FILES, () => $('drive-files').click()], [w.UPLOAD_FOLDER, () => $('drive-folder').click()]);
  $('new-btn').addEventListener('click', (e) => {
    e.stopPropagation();
    acting(async () => {
      if (view === 'trash' && source.shared) { view = 'root'; render(); } else if (view !== 'root') await showMine();
      showMenu($('new-btn'), newItems);
    })();
  });
  $('go-root').addEventListener('click', (e) => { e.preventDefault(); acting(showMine)(); });
  $('go-shared').addEventListener('click', (e) => { e.preventDefault(); acting(showShared)(); });
  $('go-trash').addEventListener('click', acting(async (e) => {
    e.preventDefault();
    source = mine;
    view = 'trash';
    cwd = null;
    search.value = '';
    await load();
  }));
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

// Find everyone first, so a typo stops here with nothing changed.
async function findMembers(text) {
  const handles = [...new Set(text.split(/[\s,]+/).map((h) => h.replace(/^@/, '')).filter(Boolean))];
  const found = [];
  for (const handle of handles) {
    found.push(await lookUp(handle).catch(() => {
      throw new Error('Couldn\'t find ' + handle + '. They need an account, and to have opened mail or drive once.');
    }));
  }
  return found;
}

// How long a link works: the days, and the words for them.
const LASTS = [[1, '1 day'], [7, '7 days'], [30, '30 days'], [90, '90 days'], [365, '1 year']];

// The part of the share dialog that is about links (SHARING.md §4.3). It says its own problems, because the
// line for them on the page is behind the dialog.
function linkPart(item) {
  const list = el('ul', { className: 'drive-links' });
  const note = el('p', { className: 'hint' });
  note.setAttribute('role', 'status');
  const tell = (text, bad) => { note.textContent = text; note.className = bad ? 'err' : 'hint'; };
  const label = el('input', { ariaLabel: 'whom the link is for (optional)', placeholder: 'whom is it for? (optional)', maxLength: 80 });
  const days = el('select', { ariaLabel: 'how long the link works' },
    ...LASTS.map(([n, text]) => el('option', { value: String(n), textContent: 'works for ' + text, selected: n === 90 })));
  const make = el('button', { type: 'button', textContent: w.MAKE_A_LINK });
  const trying = (button, fn) => button.addEventListener('click', async () => {
    button.disabled = true;
    try { await fn(); } catch (e) { tell(e.message, true); }
    button.disabled = false;
  });
  const copy = async (link, field) => {
    try {
      await navigator.clipboard.writeText(address(link));
      tell('Copied. Paste it into a message.');
    } catch { // The browser does not permit it: they can copy the field.
      field.select();
      tell('Copy the address in the field above.');
    }
  };
  async function show() {
    const { links: all, no } = await (await fetch('/api/drive/links', { cache: 'no-store' })).json();
    // Before anything changes: a file must not get a key of its own, and then no link.
    for (const e of [label, days, make]) e.hidden = !!no;
    if (no) tell(no);
    const rows = await Promise.all(all.filter((l) => l.file === item.id).map(async (l) => {
      const link = await openOwnLink(key, l.owner_ct).catch(() => null);
      const stop = el('button', { type: 'button', textContent: w.STOP });
      trying(stop, async () => {
        await post('/api/drive/links/stop', { file: item.id, token: l.token });
        await show();
        tell('Stopped. That link opens nothing now.');
      });
      const about = el('p', { textContent: (link?.label ? link.label + ': ' : '') + 'until ' + date(l.expires_at) });
      if (!link) return el('li', {}, about, stop);
      const field = el('input', { readOnly: true, value: address(link), ariaLabel: 'the address of the link' });
      field.addEventListener('focus', () => field.select());
      const copying = el('button', { type: 'button', textContent: w.COPY_LINK });
      trying(copying, () => copy(link, field));
      const row = el('li', {}, about, field, el('p', { className: 'drive-buttons' }, stop, ' ', copying));
      if (navigator.share) {
        const give = el('button', { type: 'button', textContent: w.SEND });
        // Closing the phone's own sheet is no problem to tell them about.
        trying(give, () => navigator.share({ url: address(link) }).catch(() => {}));
        row.lastChild.append(' ', give);
      }
      return row;
    }));
    list.replaceChildren(...rows);
    return rows.length;
  }
  trying(make, async () => {
    tell(ownKeys.has(item.id) ? 'One moment…' : 'Encrypting the file for the link…');
    const { sealed } = await newLink(key, await mine.keyFor(item), label.value.trim());
    await post('/api/drive/links', { ...sealed, file: item.id, days: Number(days.value) });
    label.value = '';
    await show();
    tell('The link is ready. Copy it and send it.');
    list.lastChild?.scrollIntoView({ block: 'nearest' });
  });
  // It is a part of a form that shares with members: "enter" here must not do that.
  label.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); make.click(); } });
  show().catch((e) => tell(e.message, true));
  return [
    el('h3', { textContent: w.WITH_A_LINK }),
    el('p', { className: 'hint', textContent: 'Anyone who has the link can open the file, with no account. They can also send the link to other people. n3xu5 cannot read the file.' }),
    ...(ownKeys.has(item.id) ? [] : [el('p', { className: 'hint', textContent: 'After you make a link, the desktop app cannot open this file until the next version of the app.' })]),
    list, label, days, el('p', { className: 'drive-buttons' }, make), note,
    el('details', {}, el('summary', { textContent: 'what a link does' }),
      el('p', { className: 'hint', textContent: 'The link opens the file as it is at that moment: if you save a change, people get the new version. When you stop the link, it opens nothing more. A copy that somebody saved stays with them.' })),
  ];
}

// Sharing moves the item into a new shared folder: everything is decrypted here with the data key,
// sealed with the new group key and uploaded. Only when all of it has landed do the originals go to
// Trash. If anything fails, the half-made folder goes and the originals are untouched (DRIVE.md §2).
async function shareDialog(item, kind) {
  const text = await dialogOpen((done) => {
    const input = el('input', { ariaLabel: 'who to share with', placeholder: 'names, separated by commas', required: true });
    const links = kind === 'file' ? linkPart(item) : [];
    if (!links.length) setTimeout(() => input.focus());
    return form(done, 'Share "' + item.name + '"', [
      ...links,
      ...(links.length ? [el('h3', { textContent: w.WITH_MEMBERS })] : []),
      input,
      el('p', { className: 'hint', textContent: 'It moves to your shared files, encrypted so only you and these people can read it.' + (links.length ? ' Its links then stop.' : '') }),
    ], links.length ? w.SHARE_WITH_THEM : w.SHARE, () => input.value, links.length ? w.CLOSE : w.CANCEL);
  });
  if (!text) { await load(); return; }
  const { handle: me } = await (await fetch('/auth/session')).json();
  const people = (await findMembers(text)).filter((m) => m.handle !== me);
  if (!people.length) throw new Error('Add someone other than yourself.');
  say('Sharing "' + item.name + '"…');
  const { data_pubkey: myKey } = await keyInfo();
  const id = await createGroup('shared', item.name, myKey);
  try {
    const group = (await listGroups('shared')).find((g) => g.id === id);
    const ring = await openKeys(group, dataKey);
    const target = sharedSource(group, ring, item.name, true);
    for (const member of people) await addMember(group, ring, member);
    const inFolder = (id2) => liveFiles().filter((f) => f.folder_id === id2);
    const within = (id2) => liveFolders().filter((f) => f.parent_id === id2);
    let done = 0;
    const copyFile = async (file, folder) => {
      done += 1;
      say('Encrypting for sharing (' + done + '): ' + file.name);
      await target.upload(file.name, await mine.read(file), null, folder);
    };
    const copyTree = async (from, to) => {
      for (const file of inFolder(from)) await copyFile(file, to);
      for (const sub of within(from)) await copyTree(sub.id, await target.newFolder(to, sub.name));
    };
    if (kind === 'file') await copyFile(item, null);
    else await copyTree(item.id, null);
  } catch (e) {
    await deleteGroup(id).catch(() => {});
    await load();
    throw new Error('Couldn\'t share it, so nothing changed: ' + e.message);
  }
  // Everything has landed, so from here on the shared copy stays whatever happens.
  const trashed = await mine.trash(kind, item.id).then(() => true, () => false);
  await loadShared();
  const row = sharedRows.find((r) => r.id === id);
  if (row) await openShared(row);
  say(trashed ? 'Shared. The original is in the trash for 30 days.'
    : 'Shared, but the original couldn\'t move to the trash, so it\'s still in your own files.', !trashed);
}

async function peopleDialog(src) {
  const { group, ring, owner } = src;
  const detail = await groupDetail(group.id);
  await dialogOpen((done) => {
    const rows = detail.members.map((m) => {
      const line = el('li', {}, m.handle + (m.role === 'owner' ? ' (owner)' : ''));
      if (owner && m.role !== 'owner') {
        const remove = el('button', { type: 'button', textContent: w.REMOVE });
        remove.addEventListener('click', acting(async () => {
          done(null);
          if (!(await confirmIt('Remove ' + m.handle + '?', 'They keep anything they already saved, but can\'t read what comes next.', w.REMOVE))) return;
          say('Removing ' + m.handle + ' and changing the key…');
          await removeMember(group, detail, m.user_id);
          say('Removed ' + m.handle + '.');
          await reopen(group.id);
        }));
        line.append(' ', remove);
      }
      return line;
    });
    const body = [el('ul', {}, ...rows)];
    const input = el('input', { ariaLabel: 'add people', placeholder: 'add people: names, separated by commas' });
    if (owner) {
      body.push(input, el('details', {}, el('summary', { textContent: 'advanced: key fingerprints' }),
        el('p', { className: 'hint', textContent: 'Fingerprints appear here when you add someone. Compare them with that person another way for the strongest protection.' })));
    }
    return form(done, 'people with access', body, 'done', () => input.value);
  }).then(acting(async (text) => {
    if (!text) return;
    const people = await findMembers(text);
    for (const member of people) await addMember(group, ring, member);
    say('Added ' + people.map((m) => m.handle + ' (key ' + m.fingerprint + ')').join(', '));
  }));
}

dataKey = await whenUnlocked();
key = await udkAesGcm();
source = mine;
wire();
const asked = /^#g(\d+)$/.exec(location.hash);
const starting = { '#new-document': 'Untitled document.docx', '#new-spreadsheet': 'Untitled spreadsheet.xlsx', '#new-presentation': 'Untitled presentation.pptx' }[location.hash];
if (starting) {
  await load();
  history.replaceState(null, '', '/drive');
  if (office && office.appFor(starting)) newDocument(starting);
} else if (asked) {
  await loadShared();
  const row = sharedRows.find((r) => r.id === Number(asked[1]));
  if (row) await openShared(row);
  else { view = 'shared'; render(); }
} else if (location.hash === '#shared') {
  await showShared();
} else {
  await load();
}
