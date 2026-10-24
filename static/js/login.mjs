import { loadPrivateKey, decryptText } from '/udk.mjs';
// Round 5.2 — decrypt the 2FA challenge in-browser instead of gpg -d. The server
// never changes: this just posts the same nonce to the same /auth/verify that the
// manual flow does, carrying the pgp-stage session cookie. Key stays in memory.
const keyInput = document.getElementById('pgp-auto-key');
const passInput = document.getElementById('pgp-auto-pass');
const go = document.getElementById('pgp-auto-go');
const statusEl = document.getElementById('pgp-auto-status');
go.addEventListener('click', async () => {
  const armored = keyInput.value.trim();
  if (!armored) { statusEl.textContent = 'paste your key first'; statusEl.className = 'err'; return; }
  statusEl.textContent = 'decrypting challenge...'; statusEl.className = 'hint';
  try {
    const privKey = await loadPrivateKey(armored, passInput.value);
    passInput.value = '';
    const challengeEl = document.querySelector('textarea.challenge');
    if (!challengeEl || !challengeEl.value.trim()) { statusEl.textContent = 'no challenge on this page'; statusEl.className = 'err'; return; }
    const nonce = (await decryptText(challengeEl.value.trim(), privKey)).trim();
    const r = await fetch('/auth/verify', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ nonce }), credentials: 'same-origin' });
    const j = await r.json().catch(() => ({}));
    if (!r.ok) { statusEl.textContent = j.error || 'verify failed (' + r.status + ')'; statusEl.className = 'err'; return; }
    window.location.href = j.role === 'admin' ? '/admin' : '/mail';
  } catch (e) { statusEl.textContent = 'error: ' + e.message; statusEl.className = 'err'; }
});
