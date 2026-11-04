import { restore, unlockWithPassphrase, remember, lock } from '/udk.mjs';
// The one unlock prompt (D-27), shared by files, mail and the office editor. It restores a
// remembered unlock without asking; otherwise it asks for the passphrase once and remembers
// it for this session. Pages wait on `whenUnlocked()` for the mail data key.
const panel = document.getElementById('unlock');
let resolveUnlocked;
const unlocked = new Promise(r => { resolveUnlocked = r; });
export const whenUnlocked = () => unlocked;

function showUnlocked(dataKey) {
  if (panel) {
    panel.textContent = '';
    const p = document.createElement('p');
    p.className = 'ok';
    p.textContent = 'unlocked. ';
    const b = document.createElement('button');
    b.type = 'button'; b.id = 'unlock-lock'; b.textContent = 'lock now';
    b.addEventListener('click', async () => { await lock(); location.reload(); });
    p.appendChild(b);
    panel.appendChild(p);
  }
  resolveUnlocked(dataKey);
}

async function start() {
  if (!panel || panel.dataset.state !== 'locked') return;
  const kept = await restore();
  if (kept) return showUnlocked(kept);
  const pass = document.getElementById('unlock-pass');
  const stay = document.getElementById('unlock-stay');
  const go = document.getElementById('unlock-go');
  const status = document.getElementById('unlock-status');
  const attempt = async () => {
    if (!pass.value.trim()) { status.textContent = 'enter your passphrase'; status.className = 'err'; return; }
    go.disabled = true; status.textContent = 'unlocking (a second or two)...'; status.className = 'hint';
    try {
      const dataKey = await unlockWithPassphrase(pass.value);
      pass.value = '';
      await remember(!!(stay && stay.checked)).catch(() => {});
      showUnlocked(dataKey);
    } catch (e) { status.textContent = e.message; status.className = 'err'; go.disabled = false; }
  };
  go.addEventListener('click', attempt);
  pass.addEventListener('keydown', e => { if (e.key === 'Enter') attempt(); });
}
start();
