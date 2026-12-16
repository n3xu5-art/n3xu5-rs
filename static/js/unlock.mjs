import {
  restore, restoreDevice, rememberDevice, remember, deviceAvailable, setUpSilently, setUp,
  unlockWithAnything, keyInfo, hasRecovery, hasLogin, changeRecovery, addPassword,
  newPassphrase, newRecoveryPhrase, saveRecoveryFile,
} from '/udk.mjs';
// Encryption with nothing to set up (D-27, D-32), shared by files, mail and the office editor.
// A member's keys are made here the first time they're needed and kept on this device, so
// nothing asks them anything. The only prompt left is on a device that doesn't have the keys
// yet, which asks for the password. Adding the password is a standing offer, or a recovery
// phrase instead for keys the server can't reach. Pages wait on `whenUnlocked()` for the mail
// data key.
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

// Ask for the password once, so it can open the keys on a new device. `first` runs before it's
// used, on a browser that has no keys yet; `instead` is the way to a recovery phrase.
function offerPassword(intro, instead, first = async () => {}, then = async () => { panel.textContent = ''; panel.hidden = true; }) {
  panel.textContent = '';
  panel.hidden = false;
  panel.appendChild(el('p', intro));
  const label = el('label', 'your password'); label.htmlFor = 'unlock-add-pass';
  const input = el('input'); input.type = 'password'; input.id = 'unlock-add-pass'; input.autocomplete = 'current-password';
  const go = el('button', 'use my password'); go.type = 'button'; go.id = 'unlock-add-go';
  const status = el('span', '', 'hint'); status.setAttribute('role', 'status');
  const other = el('button', 'use a recovery phrase instead'); other.type = 'button';
  other.addEventListener('click', instead);
  const attempt = async () => {
    if (!input.value) { status.textContent = 'enter your password'; status.className = 'err'; return; }
    go.disabled = true; status.textContent = 'saving (a few seconds)...'; status.className = 'hint';
    try { await first(); await addPassword(input.value); input.value = ''; await then(); }
    catch (e) { go.disabled = false; status.textContent = e.message; status.className = 'err'; }
  };
  go.addEventListener('click', attempt);
  input.addEventListener('keydown', e => { if (e.key === 'Enter') attempt(); });
  panel.append(label, input, ' ', go, ' ', status);
  panel.appendChild(el('p', 'We serve the code that handles your password here, so for keys only you can open, use a recovery phrase instead.', 'hint'));
  panel.appendChild(other);
}

async function showUnlocked(dataKey) {
  resolveUnlocked(dataKey);
  if (!panel) return;
  panel.textContent = '';
  panel.hidden = true;
  const info = await keyInfo().catch(() => null);
  // A wrapper from before the password split, or from before a password change.
  const stale = hasLogin(info) && (info.login_stale || (info.auth_salt && info.login_kdf.v !== 2));
  if (!info || (hasLogin(info) && !stale) || (!hasLogin(info) && hasRecovery(info))) return;
  const toPhrase = () => offerRecovery(
    'Save a recovery phrase so you can read your mail and files on another device, or if this browser\'s data is ever cleared.',
    async phrase => {
      await changeRecovery(phrase);
      panel.textContent = '';
      panel.hidden = true;
    });
  // Made through a provider, with no n3xu5 password: the recovery phrase is the way to another
  // device, still a standing offer (RS-127).
  if (info.no_password) return toPhrase();
  offerPassword(stale
    ? 'Enter your password so it can still open your mail and files on a new device.'
    : 'Your mail and files are encrypted, and the keys are on this device. Enter your password once so it can open them on a new device too, or if this browser\'s data is ever cleared.',
  toPhrase);
}

// A browser that can't keep keys (often a private window): a way back in can't be an offer
// here, because closing the window would lose everything without it. The keys are made at the
// first attempt, so a mistyped password only means trying again.
function setUpWithPassword(noPassword) {
  let made = false;
  const make = async recovery => {
    if (made) return recovery && changeRecovery(recovery);
    const me = await (await fetch('/auth/session')).json();
    await setUp(newPassphrase(12), recovery, me.handle);
    made = true;
  };
  const done = async () => { await remember(false).catch(() => {}); location.reload(); };
  const toPhrase = () => offerRecovery(
    'You\'ll need a recovery phrase to get back in.',
    async phrase => { await make(phrase); await done(); });
  // No n3xu5 password to fall back on (RS-127): the recovery phrase comes first.
  if (noPassword) return toPhrase();
  offerPassword(
    'This browser can\'t keep your encryption keys between visits. Enter your password so you can get back in.',
    toPhrase,
    () => make(null),
    done);
}

async function setUpNow() {
  panel.textContent = '';
  panel.appendChild(el('p', 'Getting your encryption ready...', 'hint'));
  if (!(await deviceAvailable())) {
    const info = await keyInfo().catch(() => null);
    return setUpWithPassword(!!(info && info.no_password));
  }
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
function askForPassword() {
  const form = document.getElementById('unlock-form');
  const pass = document.getElementById('unlock-pass');
  const go = document.getElementById('unlock-go');
  const status = document.getElementById('unlock-status');
  panel.hidden = false;
  form.hidden = false;
  const attempt = async () => {
    if (!pass.value) { status.textContent = 'enter your password'; status.className = 'err'; return; }
    go.disabled = true; status.textContent = 'unlocking (a second or two)...'; status.className = 'hint';
    try {
      const dataKey = await unlockWithAnything(pass.value);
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
  askForPassword();
}
start();
