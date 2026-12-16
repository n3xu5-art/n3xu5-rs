import { recover, changePassphrase, changeRecovery, newPassphrase, newRecoveryPhrase, remember, rememberDevice, keyInfo, hasRecovery, hasLogin, addPassword, removePassword, forgetDevice, saveRecoveryFile } from '/udk.mjs';
// /mail/keys (D-27, D-32): the opt-in side of encryption. A member's keys are made for them
// (/unlock.mjs); here they can recover, choose their own passphrase, replace the recovery
// phrase, or take the keys off this browser. Everything runs in this browser.
const $ = id => document.getElementById(id);
const say = (el, m, cls) => { el.textContent = m; el.className = cls; };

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
      await rememberDevice().catch(() => {});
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
      b.addEventListener('click', () => saveRecoveryFile(nr));
      status.after(b);
      showPassword(await keyInfo());
    } catch (e) { if (/unlock first/.test(e.message)) return needUnlock(); say(status, 'error: ' + e.message, 'err'); }
  });
  // The password as a key: on by default, off for keys the server can't reach.
  const useIt = $('kk-use-password'), stop = $('kk-stop-password');
  const showPassword = info => {
    // An account with no n3xu5 password (made through a provider) has none to use.
    useIt.hidden = hasLogin(info) || !!(info && info.no_password);
    stop.hidden = !(hasLogin(info) && hasRecovery(info));
  };
  keyInfo().then(showPassword).catch(() => {});
  $('kk-use-password-go').addEventListener('click', async () => {
    const input = $('kk-password');
    try {
      await addPassword(input.value);
      input.value = '';
      say(status, 'done. Your password opens your keys on a new device.', 'ok');
      showPassword(await keyInfo());
    } catch (e) { if (/unlock first/.test(e.message)) return needUnlock(); say(status, e.message, 'err'); }
  });
  stop.addEventListener('click', async () => {
    if (!confirm('Stop your password opening your keys? On a new device you will need your recovery phrase.')) return;
    try {
      await removePassword();
      say(status, 'done. Only your recovery phrase opens your keys on a new device now.', 'ok');
      showPassword(await keyInfo());
    } catch (e) { if (/unlock first/.test(e.message)) return needUnlock(); say(status, e.message, 'err'); }
  });
  // Taking the keys off this browser (a shared computer): only with a way back in.
  const forget = $('kk-forget');
  keyInfo().then(info => { if (hasRecovery(info)) forget.hidden = false; }).catch(() => {});
  forget.addEventListener('click', async () => {
    if (!confirm('Remove your keys from this browser? You will need your recovery phrase to read your mail and files here again.')) return;
    await forgetDevice();
    say(status, 'done. Your keys are no longer on this browser.', 'ok');
  });
}
