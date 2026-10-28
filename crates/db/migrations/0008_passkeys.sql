-- RS-22d: passkeys. Each member gets a random WebAuthn user handle (a UUID), created the first
-- time they register a passkey: never their numeric id or handle, which would leak into
-- authenticators. A passkey factor stores webauthn-rs's `Passkey` JSON (public key, credential
-- id, counter) in user_factors.public_key; nothing secret is kept.
ALTER TABLE users ADD COLUMN webauthn_id TEXT;
