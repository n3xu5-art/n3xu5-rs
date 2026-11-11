// "Sign in with n3xu5" for a website's server side (a Cloudflare Worker, Node 20+, Deno, Bun):
// the OpenID Connect authorization code flow with PKCE, as docs/SSO.md describes it.
//
// CANONICAL COPY: n3xu5-rs/clients/web/oidc-rp.mjs. Sites copy this file whole and don't edit
// their copy; fix it here (clients/web/oidc-rp.test.mjs must pass) and copy it again.
//
// It needs only fetch and WebCrypto. It keeps no session for you: `begin` hands back what to
// remember until the member returns (put it in an HttpOnly cookie you sign), and `finish` hands
// back the verified ID-token claims. Your own session cookie is yours to make: host-only, no
// `Domain=`, because member-written pages live on sibling subdomains.
//
//   const { url, pending } = await begin({ issuer, clientId, redirectUri });
//   // …redirect to url; keep pending…
//   const claims = await finish({ issuer, clientId, clientSecret, redirectUri,
//                                 params: new URL(request.url).searchParams, pending });
//   // claims.sub is the member (key on it, never on the handle); with scope `profile`,
//   // claims.preferred_username and claims.n3xu5_role; with `groups`, claims.groups.

const enc = new TextEncoder();
const CACHE_SECS = 600;
const SKEW_SECS = 60;
const cache = new Map(); // url -> { at, value }

/** Every refusal is one of these; `code` is stable, `message` is for logs, never for the member. */
export class OidcError extends Error {
  constructor(code, message) {
    super(message || code);
    this.name = 'OidcError';
    this.code = code;
  }
}

const b64url = (bytes) =>
  btoa(String.fromCharCode(...new Uint8Array(bytes))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');

function unb64url(s) {
  if (typeof s !== 'string' || !/^[A-Za-z0-9_-]*$/.test(s)) throw new OidcError('bad_token', 'not base64url');
  const pad = s.replace(/-/g, '+').replace(/_/g, '/') + '='.repeat((4 - (s.length % 4)) % 4);
  return Uint8Array.from(atob(pad), (c) => c.charCodeAt(0));
}

const random = (n) => b64url(crypto.getRandomValues(new Uint8Array(n)));

/** Compares without stopping at the first difference. */
export function same(a, b) {
  if (typeof a !== 'string' || typeof b !== 'string' || a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) diff |= a.charCodeAt(i) ^ b.charCodeAt(i);
  return diff === 0;
}

async function getJson(url, fetchFn, fresh = false) {
  const hit = cache.get(url);
  const now = Date.now() / 1000;
  if (!fresh && hit && now - hit.at < CACHE_SECS) return hit.value;
  let res;
  try {
    res = await fetchFn(url, { headers: { Accept: 'application/json' } });
  } catch (e) {
    throw new OidcError('idp_unreachable', String(e));
  }
  if (!res.ok) throw new OidcError('idp_unreachable', `${url} answered ${res.status}`);
  const value = await res.json().catch(() => {
    throw new OidcError('idp_unreachable', `${url} isn't JSON`);
  });
  cache.set(url, { at: now, value });
  return value;
}

/** The provider's discovery document, checked: it must name the issuer we asked for, over https. */
export async function discover(issuer, fetchFn = fetch) {
  const doc = await getJson(`${issuer}/.well-known/openid-configuration`, fetchFn);
  if (doc.issuer !== issuer) throw new OidcError('bad_discovery', `issuer is ${doc.issuer}, wanted ${issuer}`);
  for (const k of ['authorization_endpoint', 'token_endpoint', 'jwks_uri']) {
    if (typeof doc[k] !== 'string' || !doc[k].startsWith('https://')) throw new OidcError('bad_discovery', `${k} missing or not https`);
  }
  return doc;
}

/**
 * Start a sign-in. Redirect the member to `url`; keep `pending` (state, nonce, verifier) where
 * only this browser can send it back, for a few minutes.
 * `scope` defaults to `openid profile`. `extra` adds authorize parameters such as
 * `{ prompt: 'login' }` or `{ max_age: '300' }`.
 */
export async function begin({ issuer, clientId, redirectUri, scope = 'openid profile', extra = {}, fetchFn = fetch }) {
  const doc = await discover(issuer, fetchFn);
  const pending = { state: random(16), nonce: random(16), verifier: random(32) };
  const challenge = b64url(await crypto.subtle.digest('SHA-256', enc.encode(pending.verifier)));
  const q = new URLSearchParams({
    ...extra,
    response_type: 'code',
    client_id: clientId,
    redirect_uri: redirectUri,
    scope,
    state: pending.state,
    nonce: pending.nonce,
    code_challenge: challenge,
    code_challenge_method: 'S256',
  });
  return { url: `${doc.authorization_endpoint}?${q}`, pending };
}

async function verifyIdToken(token, { issuer, clientId, nonce, jwksUri, fetchFn, now }) {
  const parts = typeof token === 'string' ? token.split('.') : [];
  if (parts.length !== 3) throw new OidcError('bad_token', 'not a JWT');
  let header, claims;
  try {
    header = JSON.parse(new TextDecoder().decode(unb64url(parts[0])));
    claims = JSON.parse(new TextDecoder().decode(unb64url(parts[1])));
  } catch {
    throw new OidcError('bad_token', 'unreadable JWT');
  }
  // Only what the provider says it signs with. Never `none`, never a symmetric algorithm.
  if (header.alg !== 'ES256') throw new OidcError('bad_token', `alg ${header.alg}`);
  const pick = (jwks) =>
    (jwks.keys || []).find((k) => k.kty === 'EC' && k.crv === 'P-256' && (!header.kid || k.kid === header.kid));
  // A key we haven't seen may be a rotation: ask once more, then give up.
  let jwk = pick(await getJson(jwksUri, fetchFn));
  if (!jwk) jwk = pick(await getJson(jwksUri, fetchFn, true));
  if (!jwk) throw new OidcError('bad_token', 'no matching signing key');
  let ok = false;
  try {
    const key = await crypto.subtle.importKey(
      'jwk', { kty: jwk.kty, crv: jwk.crv, x: jwk.x, y: jwk.y }, { name: 'ECDSA', namedCurve: 'P-256' }, false, ['verify']);
    ok = await crypto.subtle.verify(
      { name: 'ECDSA', hash: 'SHA-256' }, key, unb64url(parts[2]), enc.encode(`${parts[0]}.${parts[1]}`));
  } catch {
    ok = false;
  }
  if (!ok) throw new OidcError('bad_token', 'signature');
  if (claims.iss !== issuer) throw new OidcError('bad_token', 'iss');
  const aud = Array.isArray(claims.aud) ? claims.aud : [claims.aud];
  if (!aud.includes(clientId)) throw new OidcError('bad_token', 'aud');
  if (aud.length > 1 && claims.azp !== clientId) throw new OidcError('bad_token', 'azp');
  if (typeof claims.exp !== 'number' || claims.exp + SKEW_SECS < now) throw new OidcError('bad_token', 'expired');
  if (typeof claims.iat === 'number' && claims.iat - SKEW_SECS > now) throw new OidcError('bad_token', 'issued in the future');
  if (!same(String(claims.nonce || ''), nonce)) throw new OidcError('bad_token', 'nonce');
  if (typeof claims.sub !== 'string' || !claims.sub) throw new OidcError('bad_token', 'sub');
  return claims;
}

/**
 * Finish a sign-in from the callback's query (`params`) and what `begin` gave you (`pending`).
 * Returns the ID token's claims, verified. Throws OidcError: `denied` (the member or the
 * provider said no; `message` carries the provider's error code), `state_mismatch`,
 * `issuer_mismatch`, `token_exchange_failed`, `bad_token`, `idp_unreachable`, `bad_discovery`.
 * A code is single-use even when this throws: start again from `begin`.
 */
export async function finish({ issuer, clientId, clientSecret, redirectUri, params, pending, fetchFn = fetch, now = Date.now() / 1000 }) {
  if (!pending || !pending.state || !pending.nonce || !pending.verifier) throw new OidcError('state_mismatch', 'nothing pending');
  if (!same(params.get('state') || '', pending.state)) throw new OidcError('state_mismatch');
  if (params.get('error')) throw new OidcError('denied', params.get('error'));
  // RFC 9207: the provider names itself on the way back. If it does, it must be the one we asked.
  const iss = params.get('iss');
  if (iss !== null && iss !== issuer) throw new OidcError('issuer_mismatch', iss);
  const code = params.get('code');
  if (!code) throw new OidcError('denied', 'no code');
  const doc = await discover(issuer, fetchFn);
  const headers = { 'Content-Type': 'application/x-www-form-urlencoded', Accept: 'application/json' };
  const form = new URLSearchParams({ grant_type: 'authorization_code', code, redirect_uri: redirectUri, code_verifier: pending.verifier });
  if (clientSecret) {
    headers.Authorization = `Basic ${btoa(`${encodeURIComponent(clientId)}:${encodeURIComponent(clientSecret)}`)}`;
  } else {
    form.set('client_id', clientId); // a public client: no secret, the verifier is the proof
  }
  let res;
  try {
    res = await fetchFn(doc.token_endpoint, { method: 'POST', headers, body: form.toString() });
  } catch (e) {
    throw new OidcError('idp_unreachable', String(e));
  }
  const body = await res.json().catch(() => ({}));
  if (!res.ok || !body.id_token) throw new OidcError('token_exchange_failed', body.error || String(res.status));
  return verifyIdToken(body.id_token, { issuer, clientId, nonce: pending.nonce, jwksUri: doc.jwks_uri, fetchFn, now });
}

/** For tests only: forget cached discovery documents and keys. */
export function _forget() {
  cache.clear();
}
