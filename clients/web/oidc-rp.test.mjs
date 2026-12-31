// node clients/web/oidc-rp.test.mjs — a stand-in provider with a real ES256 key, no network.
import { webcrypto } from 'node:crypto';
import { begin, finish, OidcError, same, _forget } from './oidc-rp.mjs';

globalThis.crypto ??= webcrypto; // Node 18, which Ubuntu 24.04 has, does not make it global

const ISS = 'https://sso.example.test';
const CLIENT = 'site';
const SECRET = 's3cret/with:odd chars';
const REDIRECT = 'https://site.example.test/auth/callback';
const enc = new TextEncoder();
const b64url = (b) => btoa(String.fromCharCode(...new Uint8Array(b))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
const b64json = (o) => b64url(enc.encode(JSON.stringify(o)));

const pair = await crypto.subtle.generateKey({ name: 'ECDSA', namedCurve: 'P-256' }, true, ['sign', 'verify']);
const other = await crypto.subtle.generateKey({ name: 'ECDSA', namedCurve: 'P-256' }, true, ['sign', 'verify']);
const pub = { ...(await crypto.subtle.exportKey('jwk', pair.publicKey)), kid: 'k1', use: 'sig', alg: 'ES256' };

async function jwt(claims, { key = pair.privateKey, header = { alg: 'ES256', kid: 'k1', typ: 'JWT' } } = {}) {
  const head = `${b64json(header)}.${b64json(claims)}`;
  const sig = await crypto.subtle.sign({ name: 'ECDSA', hash: 'SHA-256' }, key, enc.encode(head));
  return `${head}.${b64url(sig)}`;
}

// The provider. `mint(pendingNonce, seen)` builds the token reply; `seen` records the request.
function provider(mint, seen = {}) {
  return async (url, init = {}) => {
    const json = (o, status = 200) => new Response(JSON.stringify(o), { status, headers: { 'Content-Type': 'application/json' } });
    if (url === `${ISS}/.well-known/openid-configuration`) {
      return json({ issuer: ISS, authorization_endpoint: `${ISS}/oidc/authorize`, token_endpoint: `${ISS}/oidc/token`, jwks_uri: `${ISS}/oidc/jwks.json` });
    }
    if (url === `${ISS}/oidc/jwks.json`) return json({ keys: [pub] });
    if (url === `${ISS}/oidc/token`) {
      seen.auth = init.headers.Authorization;
      seen.form = new URLSearchParams(init.body);
      return mint(seen);
    }
    return json({}, 404);
  };
}
const now = Math.floor(Date.now() / 1000);
const good = (nonce, over = {}) => ({ iss: ISS, aud: CLIENT, sub: '42', nonce, iat: now, exp: now + 600, preferred_username: 'alice', n3xu5_role: 'user', ...over });
const reply = (token) => new Response(JSON.stringify({ id_token: token, access_token: 'a', token_type: 'Bearer' }), { status: 200 });

let pass = 0, fail = 0;
const check = (name, cond, extra = '') => { cond ? pass++ : fail++; console.log(`  ${cond ? 'ok  ' : 'FAIL'} ${name} ${cond ? '' : extra}`); };

async function run({ claims, sign, params, secret = SECRET, tamper } = {}) {
  _forget();
  const seen = {};
  let pending;
  const fetchFn = provider(async () => {
    let token = await jwt(claims ? claims(pending.nonce) : good(pending.nonce), sign);
    if (tamper) token = tamper(token);
    return reply(token);
  }, seen);
  const started = await begin({ issuer: ISS, clientId: CLIENT, redirectUri: REDIRECT, fetchFn });
  pending = started.pending;
  const q = new URLSearchParams({ code: 'c0de', state: pending.state, iss: ISS });
  if (params) params(q, pending);
  try {
    const out = await finish({ issuer: ISS, clientId: CLIENT, clientSecret: secret, redirectUri: REDIRECT, params: q, pending, fetchFn });
    return { out, seen, started };
  } catch (e) {
    return { err: e, seen, started };
  }
}
const refused = (r, code) => r.err instanceof OidcError && r.err.code === code;

console.log('\noidc-rp\n');
{
  const r = await run();
  const u = new URL(r.started.url);
  check('a good sign-in returns the claims', r.out && r.out.sub === '42' && r.out.preferred_username === 'alice', String(r.err));
  check('authorize asks for a code with PKCE S256', u.searchParams.get('response_type') === 'code' && u.searchParams.get('code_challenge_method') === 'S256');
  const want = b64url(await crypto.subtle.digest('SHA-256', enc.encode(r.started.pending.verifier)));
  check('the challenge is the verifier hashed', u.searchParams.get('code_challenge') === want);
  check('the verifier goes to the token endpoint, not the browser', r.seen.form.get('code_verifier') === r.started.pending.verifier && !u.search.includes(r.started.pending.verifier));
  check('the secret goes by HTTP Basic, form-encoded first', r.seen.auth === `Basic ${btoa(`${CLIENT}:${encodeURIComponent(SECRET)}`)}` && !r.seen.form.has('client_secret'));
  check('state, nonce and verifier differ and are long', new Set(Object.values(r.started.pending)).size === 3 && r.started.pending.verifier.length >= 43);
}
check('a public client sends its id and no secret', await run({ secret: '' }).then((r) => r.out && !r.seen.auth && r.seen.form.get('client_id') === CLIENT));
check('a wrong state is refused before anything is sent', await run({ params: (q) => q.set('state', 'x') }).then((r) => refused(r, 'state_mismatch') && !r.seen.form));
check('another issuer on the way back is refused', await run({ params: (q) => q.set('iss', 'https://evil.test') }).then((r) => refused(r, 'issuer_mismatch') && !r.seen.form));
check('a callback without iss is accepted', await run({ params: (q) => q.delete('iss') }).then((r) => !!r.out));
check('the provider saying no is "denied"', await run({ params: (q) => { q.delete('code'); q.set('error', 'access_denied'); } }).then((r) => refused(r, 'denied')));
check('a token signed by another key is refused', await run({ sign: { key: other.privateKey } }).then((r) => refused(r, 'bad_token')));
check('alg none is refused', await run({ sign: { header: { alg: 'none', kid: 'k1' } } }).then((r) => refused(r, 'bad_token')));
check('an HMAC token is refused', await run({ sign: { header: { alg: 'HS256', kid: 'k1' } } }).then((r) => refused(r, 'bad_token')));
check('a changed payload is refused', await run({ tamper: (t) => { const p = t.split('.'); p[1] = b64json(good('x', { sub: '1' })); return p.join('.'); } }).then((r) => refused(r, 'bad_token')));
check('a token for another client is refused', await run({ claims: (n) => good(n, { aud: 'other' }) }).then((r) => refused(r, 'bad_token')));
check('two audiences need azp to be us', await run({ claims: (n) => good(n, { aud: [CLIENT, 'other'] }) }).then((r) => refused(r, 'bad_token')));
check('a token from another issuer is refused', await run({ claims: (n) => good(n, { iss: 'https://evil.test' }) }).then((r) => refused(r, 'bad_token')));
check('a wrong nonce is refused', await run({ claims: () => good('not-ours') }).then((r) => refused(r, 'bad_token')));
check('an expired token is refused', await run({ claims: (n) => good(n, { exp: now - 3600 }) }).then((r) => refused(r, 'bad_token')));
check('a token with no sub is refused', await run({ claims: (n) => good(n, { sub: '' }) }).then((r) => refused(r, 'bad_token')));
{
  _forget();
  const fetchFn = provider(async () => new Response(JSON.stringify({ error: 'invalid_grant' }), { status: 400 }));
  const { pending } = await begin({ issuer: ISS, clientId: CLIENT, redirectUri: REDIRECT, fetchFn });
  const q = new URLSearchParams({ code: 'used', state: pending.state, iss: ISS });
  const err = await finish({ issuer: ISS, clientId: CLIENT, clientSecret: SECRET, redirectUri: REDIRECT, params: q, pending, fetchFn }).catch((e) => e);
  check('a refused code is "token_exchange_failed"', err.code === 'token_exchange_failed' && err.message === 'invalid_grant');
}
{
  _forget();
  const lying = async () => new Response(JSON.stringify({ issuer: 'https://evil.test', authorization_endpoint: 'https://evil.test/a', token_endpoint: 'https://evil.test/t', jwks_uri: 'https://evil.test/j' }), { status: 200 });
  const err = await begin({ issuer: ISS, clientId: CLIENT, redirectUri: REDIRECT, fetchFn: lying }).catch((e) => e);
  check('a discovery document naming another issuer is refused', err.code === 'bad_discovery');
  _forget();
  const down = async () => { throw new Error('offline'); };
  const err2 = await begin({ issuer: ISS, clientId: CLIENT, redirectUri: REDIRECT, fetchFn: down }).catch((e) => e);
  check('an unreachable provider is "idp_unreachable"', err2.code === 'idp_unreachable');
}
check('same() compares strings and nothing else', same('abc', 'abc') && !same('abc', 'abx') && !same('abc', 'ab') && !same(undefined, undefined));

console.log(`\n${pass} passed, ${fail} failed\n`);
process.exit(fail ? 1 : 0);
