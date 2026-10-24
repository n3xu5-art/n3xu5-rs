import { udk, loadPrivateKey, ensureUdk, udkAesGcm, encryptBlob, decryptBlob, b64urlEncode } from '/udk.mjs';
let privKey = null;
const keyInput = document.getElementById('files-pgp-key');
const passInput = document.getElementById('files-pgp-pass');
const loadBtn = document.getElementById('files-pgp-load');
const statusEl = document.getElementById('files-pgp-status');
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
async function unlock() {
  try {
    privKey = await loadPrivateKey(keyInput.value.trim(), passInput.value);
    passInput.value = '';
    const me = await (await fetch('/auth/session')).json();
    await ensureUdk(privKey, me);
    statusEl.textContent = 'data key unlocked.'; statusEl.className = 'ok';
    keyInput.disabled = true; loadBtn.disabled = true;
    await renderList();
  } catch (e) {
    statusEl.textContent = (e.rotation ? 'data key is wrapped to a previous key — re-wrap it at /account first. ' : '') + e.message;
    statusEl.className = 'err';
  }
}
loadBtn.addEventListener('click', unlock);
async function renderList() {
  const r = await (await fetch('/api/files')).json();
  if (summaryEl) summaryEl.textContent = await fmt(r.used) + ' of ' + await fmt(r.quota) + ' used';
  if (!listEl) return;
  listEl.textContent = '';
  if (!r.files.length) { listEl.textContent = 'no files yet.'; return; }
  const key = await udkAesGcm();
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
      await fetch('/api/files/del', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ id: f.id }) });
      await renderList();
    });
    tdD.appendChild(raw); tdD.appendChild(document.createTextNode(' · ')); tdD.appendChild(del);
    [tdN, tdS, tdU, tdD].forEach(td => tr.appendChild(td));
    table.appendChild(tr);
  }
  listEl.appendChild(table);
}
upBtn.addEventListener('click', async () => {
  const files = fileInput.files;
  if (!files.length) { upStatus.textContent = 'choose a file first'; return; }
  if (!udk) { upStatus.textContent = 'unlock your data key first (panel above)'; upStatus.className = 'err'; return; }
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
