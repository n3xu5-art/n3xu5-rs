import { udk, udkAesGcm, encryptBlob, decryptBlob, b64urlEncode } from '/udk.mjs';
import { whenUnlocked } from '/unlock.mjs';
const fileInput = document.getElementById('files-input');
const upBtn = document.getElementById('files-upload-go');
const upStatus = document.getElementById('files-upload-status');
const listEl = document.getElementById('files-list');
const summaryEl = document.getElementById('files-summary');
async function fmt(n) {
  return n >= 1048576 ? (n / 1048576).toFixed(1) + ' MB' : Math.max(1, Math.round(n / 1024)) + ' KB';
}
function b64urlDecode(s) {
  return Uint8Array.from(atob(s.replace(/-/g, '+').replace(/_/g, '/') + '=='.slice(0, (4 - (s.length % 4)) % 4)), c => c.charCodeAt(0));
}
// The shared unlock prompt (/unlock.mjs) opens the data key; then the names decrypt here.
whenUnlocked().then(renderList);
async function renderList() {
  const r = await (await fetch('/api/files')).json();
  if (summaryEl) summaryEl.textContent = await fmt(r.used) + ' of ' + await fmt(r.quota) + ' used';
  if (!listEl) return;
  listEl.textContent = '';
  const key = await udkAesGcm();
  if (!r.files.length) { listEl.textContent = 'no files yet.'; await renderTrash(key); return; }
  const table = document.createElement('table');
  const head = document.createElement('tr');
  ['name', 'size', 'uploaded', ''].forEach(t => { const th = document.createElement('th'); th.textContent = t; head.appendChild(th); });
  table.appendChild(head);
  for (const f of r.files) {
    const tr = document.createElement('tr');
    const tdN = document.createElement('td');
    let name = '# ' + f.id;
    try { name = new TextDecoder().decode(await decryptBlob(key, b64urlDecode(f.name_ct))); } catch {}
    const dl = document.createElement('a');
    dl.href = '#'; dl.textContent = name;
    dl.addEventListener('click', async e => {
      e.preventDefault();
      const res = await fetch('/api/files/dl?id=' + f.id);
      const pt = await decryptBlob(key, new Uint8Array(await res.arrayBuffer()));
      const url = URL.createObjectURL(new Blob([pt], { type: 'application/octet-stream' }));
      const a2 = document.createElement('a');
      a2.href = url; a2.download = name; a2.click();
      setTimeout(() => URL.revokeObjectURL(url), 60000);
    });
    tdN.appendChild(dl);
    const tdS = document.createElement('td'); tdS.textContent = await fmt(f.size);
    const tdU = document.createElement('td'); tdU.textContent = new Date(f.uploaded_at * 1000).toISOString().slice(0, 10);
    const tdD = document.createElement('td');
    const raw = document.createElement('a'); raw.href = '/api/files/dl?id=' + f.id; raw.textContent = 'raw ↓';
    const del = document.createElement('a'); del.href = '#'; del.textContent = 'delete';
    del.addEventListener('click', async e => {
      e.preventDefault();
      await post('/api/files/del', { id: f.id });
      await renderList();
    });
    tdD.appendChild(raw); tdD.appendChild(document.createTextNode(' · ')); tdD.appendChild(del);
    [tdN, tdS, tdU, tdD].forEach(td => tr.appendChild(td));
    table.appendChild(tr);
  }
  listEl.appendChild(table);
  await renderTrash(key);
}
function post(path, body) {
  return fetch(path, { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) });
}
// The trash (RS-82), with names decrypted. Replaces the page's no-JS trash section.
async function renderTrash(key) {
  let trashEl = document.getElementById('files-trash');
  if (!trashEl) {
    if (!listEl) return;
    trashEl = document.createElement('div'); trashEl.id = 'files-trash';
    listEl.after(trashEl);
  }
  const r = await (await fetch('/api/files/trash')).json();
  trashEl.textContent = '';
  if (!r.files.length) return;
  const h = document.createElement('h2'); h.textContent = 'trash';
  const note = document.createElement('p'); note.className = 'hint';
  note.textContent = await fmt(r.files.reduce((n, f) => n + f.size, 0)) + ' in the trash still counts toward your quota. Files here are deleted for good 30 days after you deleted them.';
  const table = document.createElement('table');
  const head = document.createElement('tr');
  ['name', 'size', 'deleted', ''].forEach(t => { const th = document.createElement('th'); th.textContent = t; head.appendChild(th); });
  table.appendChild(head);
  const action = (label, path, body) => {
    const a = document.createElement('a'); a.href = '#'; a.textContent = label;
    a.addEventListener('click', async e => { e.preventDefault(); await post(path, body); await renderList(); });
    return a;
  };
  for (const f of r.files) {
    const tr = document.createElement('tr');
    let name = '# ' + f.id;
    try { name = new TextDecoder().decode(await decryptBlob(key, b64urlDecode(f.name_ct))); } catch {}
    const tdN = document.createElement('td'); tdN.textContent = name;
    const tdS = document.createElement('td'); tdS.textContent = await fmt(f.size);
    const tdD = document.createElement('td'); tdD.textContent = new Date(f.deleted_at * 1000).toISOString().slice(0, 10);
    const tdA = document.createElement('td');
    tdA.append(action('restore', '/api/files/restore', { id: f.id }), document.createTextNode(' · '), action('delete forever', '/api/files/purge', { id: f.id }));
    [tdN, tdS, tdD, tdA].forEach(td => tr.appendChild(td));
    table.appendChild(tr);
  }
  const empty = document.createElement('p');
  empty.appendChild(action('empty trash', '/api/files/purge', { all: true }));
  trashEl.append(h, note, table, empty);
}
upBtn.addEventListener('click', async () => {
  const files = fileInput.files;
  if (!files.length) { upStatus.textContent = 'choose a file first'; return; }
  if (!udk) { upStatus.textContent = 'unlock first (panel above)'; upStatus.className = 'err'; return; }
  upStatus.textContent = 'encrypting & uploading...';
  try {
    const key = await udkAesGcm();
    for (const file of files) {
      const ct = await encryptBlob(key, new Uint8Array(await file.arrayBuffer()));
      const nameCt = b64urlEncode(await encryptBlob(key, new TextEncoder().encode(file.name)));
      const r = await fetch('/api/files?name=' + encodeURIComponent(nameCt), { method: 'POST', body: ct });
      if (!r.ok) { const j = await r.json().catch(() => ({})); throw new Error(j.error || 'upload failed (' + r.status + ')'); }
    }
    upStatus.textContent = 'uploaded.'; upStatus.className = 'ok';
    fileInput.value = '';
    await renderList();
  } catch (e) { upStatus.textContent = 'error: ' + e.message; upStatus.className = 'err'; }
});
