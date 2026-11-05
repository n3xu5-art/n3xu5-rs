import {
  restore, restoreDevice, rememberDevice, remember, deviceAvailable, setUpSilently, setUp,
  unlockWithPassphrase, unlockWithRecovery, keyInfo, hasRecovery, changeRecovery,
  newPassphrase, newRecoveryPhrase, normPass, saveRecoveryFile,
} from '/udk.mjs';
// Encryption with nothing to set up (D-27, D-32), shared by files, mail and the office editor.
// A member's keys are made here the first time they're needed and kept on this device, so
// nothing asks them anything. The only prompt left is on a device that doesn't have the keys
// yet. Saving a recovery phrase is a standing offer, never a gate. Pages wait on
// `whenUnlocked()` for the mail data key.
const panel = document.getElementById('unlock');
let resolveUnlocked;
const unlocked = new Promise(r => { resolveUnlocked = r; });
export const whenUnlocked = () => unlocked;
const el = (tag, text, cls) => { const e = document.createElement(tag); if (text) e.textContent = text; if (cls) e.className = cls; return e; };

// Show a new recovery phrase; `onSaved(phrase)` runs once the member says they've kept it.
function offerRecovery(intro, onSaved) {
  panel.textContent = '';
  panel.hidden = false;
  panel.appendChild(el('p', intro));
  const go = el('button', 'save a recovery phrase');
  go.type = 'button';
  panel.appendChild(go);
  go.addEventListener('click', () => {
    const phrase = newRecoveryPhrase();
    panel.textContent = '';
    panel.appendChild(el('p', 'Your recovery phrase: twelve words. Write them down or save the file, and keep it offline.'));
    const code = el('code', phrase); code.id = 'unlock-recovery-phrase';
    panel.appendChild(el('p')).appendChild(code);
    const file = el('button', 'save it as a file'); file.type = 'button';
    file.addEventListener('click', () => saveRecoveryFile(phrase));
    const kept = el('button', "I've saved it"); kept.type = 'button'; kept.id = 'unlock-recovery-kept';
    const status = el('span', '', 'hint'); status.setAttribute('role', 'status');
    kept.addEventListener('click', async () => {
      kept.disabled = true; status.textContent = 'saving (a few seconds)...'; status.className = 'hint';
      try { await onSaved(phrase); }
      catch (e) { kept.disabled = false; status.textContent = e.message; status.className = 'err'; }
    });
    panel.append(file, ' ', kept, ' ', status);
  });
}

async function showUnlocked(dataKey) {
  resolveUnlocked(dataKey);
  if (!panel) return;
  panel.textContent = '';
  panel.hidden = true;
  const info = await keyInfo().catch(() => null);
  if (info && !hasRecovery(info)) {
    offerRecovery(
      'Your mail and files are encrypted, and the keys are on this device. Save a recovery phrase so you can read them on another device, or if this browser\'s data is ever cleared.',
      async phrase => {
        await changeRecovery(phrase);
        panel.textContent = '';
        panel.hidden = true;
      });
  }
}

// A browser that can't keep keys (often a private window): the recovery phrase can't be an
// offer here, because closing the window would lose everything without it.
function setUpWithPhrase() {
  offerRecovery(
    'This browser can\'t keep your encryption keys between visits, so you\'ll need a recovery phrase to get back in.',
    async phrase => {
      const me = await (await fetch('/auth/session')).json();
      await setUp(newPassphrase(12), phrase, me.handle);
      await remember(false).catch(() => {});
      location.reload();
    });
}

async function setUpNow() {
  panel.textContent = '';
  panel.appendChild(el('p', 'Getting your encryption ready...', 'hint'));
  if (!(await deviceAvailable())) return setUpWithPhrase();
  try {
    await setUpSilently();
    await rememberDevice();
    await remember(false).catch(() => {});
    location.reload();
  } catch (e) {
    // Another tab may have just done this: its keys are the ones to use.
    await new Promise(r => setTimeout(r, 2000));
    const kept = await restoreDevice();
    if (kept) return location.reload();
    panel.textContent = '';
    panel.appendChild(el('p', e.message, 'err'));
  }
}

// A device that doesn't have the keys yet: the one case where we have to ask.
function askForPhrase() {
  const form = document.getElementById('unlock-form');
  const pass = document.getElementById('unlock-pass');
  const go = document.getElementById('unlock-go');
  const status = document.getElementById('unlock-status');
  panel.hidden = false;
  form.hidden = false;
  const attempt = async () => {
    if (!pass.value.trim()) { status.textContent = 'enter your recovery phrase'; status.className = 'err'; return; }
    go.disabled = true; status.textContent = 'unlocking (a second or two)...'; status.className = 'hint';
    try {
      const twelve = normPass(pass.value).split('-').length === 12;
      const dataKey = twelve ? await unlockWithRecovery(pass.value) : await unlockWithPassphrase(pass.value);
      pass.value = '';
      await rememberDevice().catch(() => {});
      await remember(false).catch(() => {});
      form.hidden = true;
      showUnlocked(dataKey);
    } catch (e) { status.textContent = e.message; status.className = 'err'; go.disabled = false; }
  };
  go.addEventListener('click', attempt);
  pass.addEventListener('keydown', e => { if (e.key === 'Enter') attempt(); });
}

async function start() {
  if (!panel) return;
  if (panel.dataset.state === 'setup') return setUpNow();
  if (panel.dataset.state !== 'locked') return;
  const kept = await restoreDevice() || await restore();
  if (kept) {
    // Kept only for this session (an older unlock): keep it on the device from now on.
    await rememberDevice().catch(() => {});
    return showUnlocked(kept);
  }
  askForPhrase();
}
start();
