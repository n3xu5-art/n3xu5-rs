import { setUp, recover, changePassphrase, changeRecovery, newPassphrase, newRecoveryPhrase, normPass, remember } from '/udk.mjs';
// /mail/keys (D-27): set up encryption with no PGP key, recover with the recovery phrase,
// or change either phrase. Everything here runs in this browser.
const $ = id => document.getElementById(id);
const say = (el, m, cls) => { el.textContent = m; el.className = cls; };

function download(name, text) {
  const url = URL.createObjectURL(new Blob([text], { type: 'text/plain' }));
  const a = document.createElement('a');
  a.href = url; a.download = name; a.click();
  setTimeout(() => URL.revokeObjectURL(url), 60000);
}
const recoveryFile = (phrase) => 'n3xu5 recovery phrase (' + location.host + ')\n\n' + phrase +
  '\n\nThis opens your encrypted files and mail if you forget your passphrase.\nKeep it offline. Anyone with it and your account can read your data.\n';

// ── first-time setup ──────────────────────────────────────────────────────────────────────
if ($('kk-setup')) {
  let pp = '', rec = newRecoveryPhrase();
  const fresh = () => { pp = newPassphrase(6); $('kk-pass').textContent = pp; $('kk-confirm').value = ''; };
  fresh();
  $('kk-rec').textContent = rec;
  $('kk-new').addEventListener('click', fresh);
  $('kk-rec-file').addEventListener('click', () => download('n3xu5-recovery.txt', recoveryFile(rec)));
  const status = $('kk-status');
  $('kk-go').addEventListener('click', async () => {
    if (normPass($('kk-confirm').value) !== normPass(pp)) return say(status, 'the passphrase you typed back does not match: save it first, then type it', 'err');
    if (!$('kk-rec-kept').checked) return say(status, 'save your recovery phrase first (write it down, or the file), then tick the box', 'err');
    $('kk-go').disabled = true;
    say(status, 'setting up (a few seconds)...', 'hint');
    try {
      const me = await (await fetch('/auth/session')).json();
      await setUp(pp, rec, me.handle);
      await remember(false).catch(() => {});
      rec = ''; $('kk-rec').textContent = '';
      say(status, 'done. Files and mail now unlock with your passphrase.', 'ok');
      $('kk-go').remove();
    } catch (e) { $('kk-go').disabled = false; say(status, 'error: ' + e.message, 'err'); }
  });
}

// ── forgot the passphrase ─────────────────────────────────────────────────────────────────
if ($('kk-recover')) {
  const status = $('kk-recover-status');
  $('kk-recover').addEventListener('click', async () => {
    const phrase = $('kk-recovery').value;
    if (!phrase.trim()) return say(status, 'enter your recovery phrase', 'err');
    const np = newPassphrase(6);
    if (!confirm('Your new passphrase will be:\n\n' + np + '\n\nSave it now (password manager or paper). Continue?')) return;
    $('kk-recover').disabled = true;
    say(status, 'checking (a few seconds)...', 'hint');
    try {
      await recover(phrase, np);
      $('kk-recovery').value = '';
      await remember(false).catch(() => {});
      say(status, 'done. Your new passphrase is: ' + np, 'ok');
    } catch (e) { $('kk-recover').disabled = false; say(status, e.message, 'err'); }
  });
}

// ── change a phrase (after unlocking on this page) ────────────────────────────────────────
if ($('kk-manage')) {
  const status = $('kk-manage-status');
  const needUnlock = () => say(status, 'unlock first (above)', 'err');
  $('kk-new-pass').addEventListener('click', async () => {
    const np = newPassphrase(6);
    if (!confirm('Your new passphrase will be:\n\n' + np + '\n\nSave it now. Continue?')) return;
    try { await changePassphrase(np); say(status, 'done. Your new passphrase is: ' + np, 'ok'); }
    catch (e) { if (/unlock first/.test(e.message)) return needUnlock(); say(status, 'error: ' + e.message, 'err'); }
  });
  $('kk-new-recovery').addEventListener('click', async () => {
    const nr = newRecoveryPhrase();
    try {
      await changeRecovery(nr);
      say(status, 'done. Your new recovery phrase is: ' + nr + ' (the old one no longer works)', 'ok');
      const b = document.createElement('button');
      b.type = 'button'; b.textContent = 'save it as a file';
      b.addEventListener('click', () => download('n3xu5-recovery.txt', recoveryFile(nr)));
      status.after(b);
    } catch (e) { if (/unlock first/.test(e.message)) return needUnlock(); say(status, 'error: ' + e.message, 'err'); }
  });
}
