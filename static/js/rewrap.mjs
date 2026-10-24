import { loadPrivateKey, rewrapUdk } from '/udk.mjs';
// Post-rotation: unwrap the UDK with the PREVIOUS private key and wrap it to the
// new key on file. The old key stays in memory for exactly this operation.
const keyInput = document.getElementById('udk-rewrap-key');
const passInput = document.getElementById('udk-rewrap-pass');
const go = document.getElementById('udk-rewrap-go');
const statusEl = document.getElementById('udk-rewrap-status');
go.addEventListener('click', async () => {
  const armored = keyInput.value.trim();
  if (!armored) { statusEl.textContent = 'paste your previous private key first'; statusEl.className = 'err'; return; }
  statusEl.textContent = 're-wrapping...'; statusEl.className = 'hint';
  try {
    const privKey = await loadPrivateKey(armored, passInput.value);
    passInput.value = '';
    const r = await rewrapUdk(privKey);
    statusEl.textContent = r.rewrapped ? 'data key re-wrapped to your new key.' : 'no data key on file — nothing to re-wrap.';
    statusEl.className = 'ok';
    go.disabled = true; keyInput.disabled = true;
  } catch (e) { statusEl.textContent = 'error: ' + e.message; statusEl.className = 'err'; }
});
