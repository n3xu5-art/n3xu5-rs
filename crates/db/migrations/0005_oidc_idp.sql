-- RS-35 core: the OIDC provider moves to the IdP (sso.n3xu5.art).
-- Where to go once sign-in finishes (an /oidc/authorize URL on the IdP, validated on write).
ALTER TABLE idp_sessions ADD COLUMN return_to TEXT;
-- Our own services skip the consent screen; everyone else sees it.
ALTER TABLE sso_clients ADD COLUMN first_party INTEGER NOT NULL DEFAULT 0;
-- Native apps and games (RFC 8252): no secret (secret_hash = ''), PKCE always, and a loopback
-- redirect may use any port.
ALTER TABLE sso_clients ADD COLUMN public INTEGER NOT NULL DEFAULT 0;
-- The second factors used for this sign-in, for the ID token's `amr` claim.
ALTER TABLE oidc_codes ADD COLUMN factors_used TEXT NOT NULL DEFAULT '';
