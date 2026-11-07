// Writes crates/client/tests/fixtures/browser-vectors.json: blobs made with the same primitives
// and steps as static/js/udk.mjs, from test values only, for crates/client to open.
//
//   node scripts/udk-vectors.mjs
import { writeFileSync } from 'node:fs';
import { argon2idAsync } from '../static/vendor/argon2id.min.mjs';

const b64 = u8 => Buffer.from(u8).toString('base64');
const kdfOf = () => ({ alg: 'argon2id', t: 2, m: 8192, p: 1, salt: b64(crypto.getRandomValues(new Uint8Array(16))) });
const normPass = p => String(p).normalize('NFKC').trim().toLowerCase().replace(/[\s-]+/g, '-');
async function seal(raw, bytes) {
  const key = await crypto.subtle.importKey('raw', raw, { name: 'AES-GCM' }, false, ['encrypt']);
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const ct = new Uint8Array(await crypto.subtle.encrypt({ name: 'AES-GCM', iv }, key, bytes));
  return Buffer.concat([iv, ct]);
}
const stretch = (text, kdf) => argon2idAsync(text, Buffer.from(kdf.salt, 'base64'), { t: kdf.t, m: kdf.m, p: kdf.p, dkLen: 32 });

const udk = crypto.getRandomValues(new Uint8Array(32));
const phrase = '  Alpha beta-gamma  delta-epsilon-zeta ';
const recovery = 'one two three four five six seven eight nine ten eleven twelve';
const password = 'Cáfe Pass-Word 9';
const [kdf, recovery_kdf, login_kdf] = [kdfOf(), kdfOf(), kdfOf()];
const label = new TextEncoder().encode('n3xu5 udk verifier v1');

// The password split, as static/js/udk.mjs and crates/web/assets/split.mjs do it.
const authSalt = b64(crypto.getRandomValues(new Uint8Array(16)));
const master = await stretch(password.normalize('NFKC'), { t: 3, m: 65536, p: 1, salt: authSalt });
const hkdf = async text => {
  const base = await crypto.subtle.importKey('raw', master, 'HKDF', false, ['deriveBits']);
  return new Uint8Array(await crypto.subtle.deriveBits(
    { name: 'HKDF', hash: 'SHA-256', salt: new Uint8Array(0), info: new TextEncoder().encode(text) }, base, 256));
};
const authHalf = 'n3xu5-auth-v1:' + Buffer.from(await hkdf('n3xu5 auth v1')).toString('hex');
const unlockHalf = await hkdf('n3xu5 unlock v1');
const splitKdf = { alg: 'argon2id', t: 3, m: 65536, p: 1, salt: authSalt, v: 2 };
const info = {
  kdf,
  udk_pass_wrapped: b64(await seal(await stretch(normPass(phrase), kdf), udk)),
  recovery_kdf,
  udk_recovery_wrapped: b64(await seal(await stretch(normPass(recovery), recovery_kdf), udk)),
  login_kdf,
  udk_login_wrapped: b64(await seal(await stretch(password.normalize('NFKC'), login_kdf), udk)),
  data_privkey_wrapped: b64(await seal(udk, new TextEncoder().encode('-----BEGIN TEST KEY-----'))),
};
const out = {
  info, phrase, recovery, password,
  udk: b64(udk),
  verifier: b64(new Uint8Array(await crypto.subtle.digest('SHA-256', Buffer.concat([label, udk])))),
  normalized: normPass(phrase),
  split: {
    auth: authHalf,
    salt: authSalt,
    kdf: splitKdf,
    wrapped: b64(await seal(unlockHalf, udk)),
  },
  file: { plain: 'a file body', blob: b64(await seal(udk, new TextEncoder().encode('a file body'))) },
};
writeFileSync('crates/client/tests/fixtures/browser-vectors.json', JSON.stringify(out, null, 1) + '\n');
