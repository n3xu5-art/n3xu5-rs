// Used by crates/web/tests/oidc.rs: finish a sign-in with oidc-rp.mjs against documents a real
// n3xu5d produced (discovery, keys, a token reply), with no network. Prints the claims as JSON,
// or exits 1 with the OidcError code on stderr.
//   node clients/web/oidc-rp-drive.mjs <args.json>
import { webcrypto } from 'node:crypto';
import { readFileSync } from 'node:fs';
import { finish } from './oidc-rp.mjs';

globalThis.crypto ??= webcrypto; // Node 18, which Ubuntu 24.04 has, does not make it global

const a = JSON.parse(readFileSync(process.argv[2], 'utf8'));
const json = (o) => new Response(JSON.stringify(o), { status: 200, headers: { 'Content-Type': 'application/json' } });
const fetchFn = async (url) => {
  if (url === `${a.issuer}/.well-known/openid-configuration`) return json(a.discovery);
  if (url === a.discovery.jwks_uri) return json(a.jwks);
  if (url === a.discovery.token_endpoint) return json(a.token);
  return new Response('{}', { status: 404 });
};
try {
  const claims = await finish({
    issuer: a.issuer, clientId: a.clientId, clientSecret: 'unused-here', redirectUri: a.redirectUri,
    params: new URLSearchParams(a.callback), pending: a.pending, fetchFn,
  });
  console.log(JSON.stringify(claims));
} catch (e) {
  console.error(e.code || String(e));
  process.exit(1);
}
