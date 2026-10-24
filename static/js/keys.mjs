import { loadPrivateKey, enrollKeyless, newPassphrase, normPass } from '/udk.mjs';
const passEl = document.getElementById('kk-pass');
const confirmEl = document.getElementById('kk-confirm');
const keyEl = document.getElementById('kk-key');
const keyPassEl = document.getElementById('kk-keypass');
const goBtn = document.getElementById('kk-go');
const statusEl = document.getElementById('kk-status');
let pp = '';
function fresh() { pp = newPassphrase(6); passEl.textContent = pp; confirmEl.value = ''; }
fresh();
document.getElementById('kk-new').addEventListener('click', fresh);
goBtn.addEventListener('click', async () => {
  const fail = m => { statusEl.textContent = m; statusEl.className = 'err'; };
  if (normPass(confirmEl.value) !== normPass(pp)) return fail('the passphrase you typed back does not match — write it down first, then type it');
  const armored = keyEl.value.trim();
  if (!armored) return fail('paste your PGP private key (this is the last time)');
  goBtn.disabled = true;
  statusEl.textContent = 'working — Argon2id takes a second or two...'; statusEl.className = 'hint';
  try {
    const me = await (await fetch('/auth/session')).json();
    const priv = await loadPrivateKey(armored, keyPassEl.value);
    keyPassEl.value = '';
    await enrollKeyless(priv, pp, me);
    keyEl.value = '';
    statusEl.textContent = 'done. from now on, /mail and /chat ask for your passphrase instead of your key.';
    statusEl.className = 'ok';
    goBtn.remove();
  } catch (e) { goBtn.disabled = false; fail('error: ' + e.message); }
});
