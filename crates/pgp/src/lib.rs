//! n3xu5-pgp — OpenPGP for n3xu5 via rPGP, behaving like the openpgp.js 5.11.3 calls in the
//! reference so ciphertext stays interoperable in both directions (spike: `tasks/spike-pgp/`).
//!
//! **Who uses what.** The server only ever *encrypts to* public keys, reads fingerprints and
//! lists recipients: the design is operator-blind, so `n3xu5d` never decrypts member data.
//! The decrypt functions exist for the browser (a later wasm client), native clients and
//! tests.
//!
//! **Parity rules this crate pins (all from the reference or openpgp.js itself):**
//! - Text payloads are written like `openpgp.createMessage({ text })`: a UTF-8 (`u`) literal,
//!   with every LF that lacks a CR given one, and a lone CR left alone (`util.canonicalizeEOL`).
//!   Decrypting text undoes it like `util.nativeEOL`: CRLF → LF, lone CR kept.
//! - One recipient key per certificate: the encryption key openpgp.js's
//!   `key.getEncryptionKey()` would pick (see [`Cert::encryption_key_id`]), not every subkey.
//! - SEIPD v1 with AES-256, the openpgp.js 5 default. No compression.
//! - Fingerprints and key ids are uppercase hex, as `getFingerprint().toUpperCase()` and
//!   `getKeyID().toHex().toUpperCase()`.
//!
//! Times are unix seconds passed in by the caller (`now`), never read from the clock here,
//! so behaviour is deterministic in tests and on wasm.
//!
//! **Status:** API and contract tests by Claude (RS-10); implemented by OpenCode from
//! `tasks/spike-pgp/src/main.rs`, and in use (board, account key rotation, the PGP sign-in
//! factor, webmail sending, WKD keys via [`Cert::from_bytes`]).

use std::io::BufReader;

use pgp::armor::{BlockType, Dearmor};
use pgp::composed::{
    ArmorOptions, CleartextSignedMessage, Deserializable, Esk, Message, MessageBuilder,
    SignedPublicKey, SignedPublicSubKey, SignedSecretKey,
};
use pgp::crypto::sym::SymmetricKeyAlgorithm;
use pgp::packet::{DataMode, Signature, SignatureType, SubpacketData};
use pgp::types::{KeyDetails, Password};

/// A member's public key ("certificate"), validated on load.
#[derive(Debug, Clone)]
pub struct Cert(pgp::composed::SignedPublicKey);

/// A private key, for decrypting. Never used by `n3xu5d` (operator-blind).
#[derive(Debug, Clone)]
pub struct SecretCert(pgp::composed::SignedSecretKey);

/// What to encrypt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Payload<'a> {
    /// Text, written as a UTF-8 literal with openpgp.js's line-ending canonicalisation.
    Text(&'a str),
    /// Raw bytes (a binary `b` literal), unchanged.
    Binary(&'a [u8]),
}

/// How the ciphertext is encoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// `-----BEGIN PGP MESSAGE-----` text (what `enc_meta`, chat and board bodies store).
    Armored,
    /// Raw packets (what mail bodies in the object store hold).
    Binary,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PgpError {
    /// Not parseable as an OpenPGP key, or its self-signatures don't verify.
    #[error("unreadable pgp key")]
    UnreadableKey,
    /// A private key where a public one was expected (or the reverse).
    #[error("wrong kind of key")]
    WrongKeyKind,
    /// No valid encryption-capable key at `now`: none flagged for encryption, or all expired
    /// or revoked. Mirrors openpgp.js's `getEncryptionKey` throwing.
    #[error("key has no usable encryption subkey")]
    NoEncryptionKey,
    /// `encrypt` was given no recipients.
    #[error("no recipients")]
    NoRecipients,
    /// Input isn't an OpenPGP message.
    #[error("not a pgp message")]
    NotAMessage,
    /// The message is fine, but this key (or passphrase) can't open it.
    #[error("cannot decrypt with this key")]
    CannotDecrypt,
    /// Decrypted text isn't valid UTF-8.
    #[error("decrypted text is not utf-8")]
    NotUtf8,
    /// No signature on a signed message verifies under a usable signing key of the certificate.
    #[error("signature does not verify")]
    BadSignature,
}

/// A clearsigned text whose signature verified ([`Cert::verify_clearsigned`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedText {
    /// The signed text, dash-unescaped, with LF line endings.
    pub text: String,
    /// The signature's own creation time (unix seconds): trust this, not a date in the text.
    pub signed_at: i64,
}

/// Bare uppercase hex, matching openpgp.js `toHex().toUpperCase()` (rPGP's Display inserts no
/// separators, but filtering keeps this stable across versions).
fn hex_digits(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_hexdigit)
        .collect::<String>()
        .to_uppercase()
}

fn armor_block_type(armored: &str) -> Option<BlockType> {
    let mut dearmor = Dearmor::new(BufReader::new(armored.as_bytes()));
    dearmor.read_header().ok()?;
    dearmor.typ
}

/// A signature is usable at `now` if it was created no later than `now` and has not expired.
fn signature_valid_at(sig: &Signature, now: i64) -> bool {
    let Some(created) = sig.created() else {
        return true;
    };
    let created = i64::from(created.as_secs());
    if created > now {
        return false;
    }
    match sig.signature_expiration_time() {
        Some(d) => now < created.saturating_add(i64::from(d.as_secs())),
        None => true,
    }
}

/// openpgp.js `isDataExpired`: the key must already exist and be before its expiry.
/// The expiry is the key packet's creation time plus the signature's key-expiration subpacket.
fn key_valid_at(created_at: u32, sig: &Signature, now: i64) -> bool {
    let created = i64::from(created_at);
    if created > now {
        return false;
    }
    match sig.key_expiration_time() {
        Some(d) => now < created.saturating_add(i64::from(d.as_secs())),
        None => true,
    }
}

/// `isValidEncryptionKeyPacket`: if the binding/self signature carries key flags, at least one
/// encryption flag must be set; with no key-flags subpacket the algorithm alone decides.
/// Key flags allow signing (absent flags allow it, as for encryption above).
fn flags_allow_signing(sig: &Signature) -> bool {
    let Some(config) = sig.config() else {
        return true;
    };
    let flags = config.hashed_subpackets().find_map(|p| match &p.data {
        SubpacketData::KeyFlags(flags) => Some(flags),
        _ => None,
    });
    flags.is_none_or(|f| f.sign())
}

fn flags_allow_encryption(sig: &Signature) -> bool {
    let Some(config) = sig.config() else {
        return true;
    };
    let flags = config.hashed_subpackets().find_map(|p| match &p.data {
        SubpacketData::KeyFlags(flags) => Some(flags),
        _ => None,
    });
    flags.is_none_or(|f| f.encrypt_comms() || f.encrypt_storage())
}

enum EncryptionKeyRef<'a> {
    Sub(&'a SignedPublicSubKey),
    Primary(&'a SignedPublicKey),
}

impl EncryptionKeyRef<'_> {
    fn key_id(&self) -> String {
        let id = match self {
            EncryptionKeyRef::Sub(sub) => sub.legacy_key_id(),
            EncryptionKeyRef::Primary(key) => key.legacy_key_id(),
        };
        hex_digits(&id.to_string())
    }
}

impl Cert {
    /// Parse an armored public key (`-----BEGIN PGP PUBLIC KEY BLOCK-----`). Verifies the
    /// self-signatures. A private key block is [`PgpError::WrongKeyKind`].
    pub fn from_armored(armored: &str) -> Result<Cert, PgpError> {
        match armor_block_type(armored) {
            Some(BlockType::PublicKey) => {}
            Some(BlockType::PrivateKey) => return Err(PgpError::WrongKeyKind),
            _ => return Err(PgpError::UnreadableKey),
        }
        let (key, _) = SignedPublicKey::from_armor_single(BufReader::new(armored.as_bytes()))
            .map_err(|_| PgpError::UnreadableKey)?;
        key.verify_bindings().map_err(|_| PgpError::UnreadableKey)?;
        Ok(Cert(key))
    }

    /// Parse a binary (unarmored) public key, as WKD serves it. Verifies the self-signatures.
    pub fn from_bytes(bytes: &[u8]) -> Result<Cert, PgpError> {
        let key = SignedPublicKey::from_bytes(bytes).map_err(|_| PgpError::UnreadableKey)?;
        key.verify_bindings().map_err(|_| PgpError::UnreadableKey)?;
        Ok(Cert(key))
    }

    /// Primary-key fingerprint, uppercase hex (40 chars for v4 keys).
    pub fn fingerprint(&self) -> String {
        hex_digits(&self.0.fingerprint().to_string())
    }

    /// Key ids of the primary key and every subkey, uppercase hex (16 chars each), primary first.
    pub fn key_ids(&self) -> Vec<String> {
        std::iter::once(hex_digits(&self.0.legacy_key_id().to_string()))
            .chain(
                self.0
                    .public_subkeys
                    .iter()
                    .map(|sub| hex_digits(&sub.legacy_key_id().to_string())),
            )
            .collect()
    }

    /// The key id openpgp.js `getEncryptionKey()` would encrypt to at `now`: among subkeys whose
    /// binding signature verifies, that are flagged for encryption (communications or storage),
    /// use an encryption-capable algorithm, and are neither expired nor revoked at `now`, the
    /// **most recently created**; failing that, the primary key if it qualifies the same way;
    /// otherwise [`PgpError::NoEncryptionKey`].
    pub fn encryption_key_id(&self, now: i64) -> Result<String, PgpError> {
        self.encryption_key(now).map(|key| key.key_id())
    }

    /// `encryption_key_id(now).is_ok()`; the reference's `canEncryptTo` / `readEncryptableKey`.
    pub fn can_encrypt(&self, now: i64) -> bool {
        self.encryption_key_id(now).is_ok()
    }

    /// Verify a clearsigned message (`gpg --clearsign`) against this certificate at `now`. The
    /// certificate must be valid at `now` (not revoked or expired); a signature must be a text
    /// signature valid at `now` (so not dated after it, and not expired), and verify under the
    /// primary key (if its self-signature allows signing) or a subkey whose binding allows
    /// signing and that isn't revoked or expired. Used for the warrant canary.
    pub fn verify_clearsigned(&self, armored: &str, now: i64) -> Result<SignedText, PgpError> {
        let (msg, _) =
            CleartextSignedMessage::from_string(armored).map_err(|_| PgpError::NotAMessage)?;
        let primary = &self.0;
        if !primary_valid(primary, now) {
            return Err(PgpError::BadSignature);
        }
        let signed = msg.signed_text();
        let primary_signs = primary.algorithm().can_sign()
            && primary_self_signature(primary, now).is_some_and(flags_allow_signing);
        for sig in msg.signatures() {
            let Some(created) = sig.created().map(|t| i64::from(t.as_secs())) else {
                continue;
            };
            if sig.typ() != Some(SignatureType::Text) || !signature_valid_at(sig, now) {
                continue;
            }
            let by_primary =
                primary_signs && sig.verify(&primary.primary_key, signed.as_bytes()).is_ok();
            let by_subkey = || {
                primary.public_subkeys.iter().any(|sub| {
                    sub.algorithm().can_sign()
                        && latest_subkey_binding(primary, sub, now).is_some_and(|b| {
                            flags_allow_signing(b)
                                && key_valid_at(sub.created_at().as_secs(), b, now)
                        })
                        && !subkey_revoked(primary, sub, now)
                        && sig.verify(&sub.key, signed.as_bytes()).is_ok()
                })
            };
            if by_primary || by_subkey() {
                return Ok(SignedText {
                    text: signed.replace("\r\n", "\n"),
                    signed_at: created,
                });
            }
        }
        Err(PgpError::BadSignature)
    }

    /// Whether the primary key itself can make a signature that [`Self::verify_clearsigned`] believes at `now`.
    pub fn can_sign(&self, now: i64) -> bool {
        primary_valid(&self.0, now)
            && self.0.algorithm().can_sign()
            && primary_self_signature(&self.0, now).is_some_and(flags_allow_signing)
    }

    /// Whether the owner of the primary key revoked it, with effect at `now`.
    pub fn revoked(&self, now: i64) -> bool {
        primary_revoked(&self.0, now)
    }

    /// [`Self::verify_clearsigned`] for an archive: was the signature good at the time that it says it was made? A key or
    /// a signature that expired since does not change the answer. A date after `now` is never good. A revocation with a
    /// later date does not change it either, so ask [`Self::revoked`] too: a thief of the key can choose the date. gpg's
    /// ready-made revocation has the date of the key itself, so after that one no signature is good.
    pub fn verify_when_signed(&self, armored: &str, now: i64) -> Result<SignedText, PgpError> {
        let (msg, _) =
            CleartextSignedMessage::from_string(armored).map_err(|_| PgpError::NotAMessage)?;
        msg.signatures()
            .iter()
            .filter_map(|sig| sig.created().map(|t| i64::from(t.as_secs())))
            .filter(|&made| made <= now)
            .find_map(|made| self.verify_clearsigned(armored, made).ok())
            .ok_or(PgpError::BadSignature)
    }

    /// Armored form, for storing (`users.pgp_pubkey`).
    pub fn to_armored(&self) -> String {
        self.0
            .to_armored_string(ArmorOptions::default())
            .unwrap_or_default()
    }

    fn encryption_key(&self, now: i64) -> Result<EncryptionKeyRef<'_>, PgpError> {
        let primary = &self.0;
        // openpgp.js `getEncryptionKey` starts with `verifyPrimaryKey(date)`: a revoked or
        // expired primary makes the whole certificate unusable, however valid a subkey is.
        // (Found in Claude's review of RS-10; `tests/pgp_interop.rs` pins it against openpgp.js.)
        if !primary_valid(primary, now) {
            return Err(PgpError::NoEncryptionKey);
        }
        let mut best: Option<(&SignedPublicSubKey, i64)> = None;
        for sub in &primary.public_subkeys {
            let Some(binding) = latest_subkey_binding(primary, sub, now) else {
                continue;
            };
            if subkey_revoked(primary, sub, now) || !subkey_usable(sub, binding, now) {
                continue;
            }
            let created = i64::from(sub.created_at().as_secs());
            if best.is_none_or(|(_, best_created)| created > best_created) {
                best = Some((sub, created));
            }
        }
        if let Some((sub, _)) = best {
            return Ok(EncryptionKeyRef::Sub(sub));
        }
        if primary_usable(primary, now) {
            Ok(EncryptionKeyRef::Primary(primary))
        } else {
            Err(PgpError::NoEncryptionKey)
        }
    }
}

/// The latest valid self-binding signature at `now`; on equal creation times the earlier packet
/// wins, as in openpgp.js's backwards scan.
fn latest_subkey_binding<'a>(
    primary: &SignedPublicKey,
    sub: &'a SignedPublicSubKey,
    now: i64,
) -> Option<&'a Signature> {
    let mut best: Option<(&Signature, i64)> = None;
    for sig in &sub.signatures {
        if sig.typ() != Some(SignatureType::SubkeyBinding)
            || !signature_valid_at(sig, now)
            || sig
                .verify_subkey_binding(&primary.primary_key, &sub.key)
                .is_err()
        {
            continue;
        }
        let created = sig.created().map_or(0, |t| i64::from(t.as_secs()));
        if best.is_none_or(|(_, best_created)| created > best_created) {
            best = Some((sig, created));
        }
    }
    best.map(|(sig, _)| sig)
}

/// A verified subkey revocation that is in effect at `now`.
fn subkey_revoked(primary: &SignedPublicKey, sub: &SignedPublicSubKey, now: i64) -> bool {
    sub.signatures.iter().any(|sig| {
        sig.typ() == Some(SignatureType::SubkeyRevocation)
            && signature_valid_at(sig, now)
            && sig
                .verify_subkey_binding(&primary.primary_key, &sub.key)
                .is_ok()
    })
}

/// A verified primary-key revocation that is in effect at `now`.
fn primary_revoked(primary: &SignedPublicKey, now: i64) -> bool {
    primary.details.revocation_signatures.iter().any(|sig| {
        sig.typ() == Some(SignatureType::KeyRevocation)
            && signature_valid_at(sig, now)
            && sig.verify_key(&primary.primary_key).is_ok()
    })
}

/// openpgp.js `verifyPrimaryKey(date)`: not revoked, and a self-signature valid at `now` under
/// which the primary key hasn't expired. No usable self-signature means not valid.
fn primary_valid(primary: &SignedPublicKey, now: i64) -> bool {
    if primary_revoked(primary, now) {
        return false;
    }
    primary_self_signature(primary, now)
        .is_some_and(|sig| key_valid_at(primary.primary_key.created_at().as_secs(), sig, now))
}

fn subkey_usable(sub: &SignedPublicSubKey, binding: &Signature, now: i64) -> bool {
    sub.algorithm().can_encrypt()
        && flags_allow_encryption(binding)
        && key_valid_at(sub.created_at().as_secs(), binding, now)
}

/// Whether the primary key itself may be the encryption key (validity is already checked by
/// [`primary_valid`]): an encryption-capable algorithm, allowed by its self-signature's flags.
fn primary_usable(primary: &SignedPublicKey, now: i64) -> bool {
    primary.algorithm().can_encrypt()
        && primary_self_signature(primary, now).is_some_and(flags_allow_encryption)
}

/// The latest valid self-certification, or a direct-key signature when there are no user ids.
fn primary_self_signature(primary: &SignedPublicKey, now: i64) -> Option<&Signature> {
    let certifications = primary
        .details
        .users
        .iter()
        .flat_map(|user| user.signatures.iter())
        .filter(|sig| sig.is_certification() && signature_valid_at(sig, now));
    let direct = primary
        .details
        .direct_signatures
        .iter()
        .filter(|sig| sig.typ() == Some(SignatureType::Key) && signature_valid_at(sig, now));
    certifications
        .chain(direct)
        .fold(None, |best: Option<&Signature>, sig| {
            let created = sig.created().map_or(0, |t| i64::from(t.as_secs()));
            let best_created =
                best.map_or(-1, |b| b.created().map_or(0, |t| i64::from(t.as_secs())));
            if created > best_created {
                Some(sig)
            } else {
                best
            }
        })
}

impl SecretCert {
    /// Parse an armored private key (`-----BEGIN PGP PRIVATE KEY BLOCK-----`). A public key
    /// block is [`PgpError::WrongKeyKind`].
    pub fn from_armored(armored: &str) -> Result<SecretCert, PgpError> {
        match armor_block_type(armored) {
            Some(BlockType::PrivateKey) => {}
            Some(BlockType::PublicKey) => return Err(PgpError::WrongKeyKind),
            _ => return Err(PgpError::UnreadableKey),
        }
        let (key, _) = SignedSecretKey::from_armor_single(BufReader::new(armored.as_bytes()))
            .map_err(|_| PgpError::UnreadableKey)?;
        key.verify_bindings().map_err(|_| PgpError::UnreadableKey)?;
        Ok(SecretCert(key))
    }

    /// The matching public certificate.
    pub fn public(&self) -> Cert {
        Cert(self.0.to_public_key())
    }
}

/// Encrypt `payload` to each recipient's [`Cert::encryption_key_id`] at `now`: one PKESK per
/// recipient, SEIPD v1, AES-256. Any recipient without a usable key fails the whole call with
/// [`PgpError::NoEncryptionKey`]. No recipients → [`PgpError::NoRecipients`].
pub fn encrypt(
    recipients: &[&Cert],
    payload: Payload<'_>,
    format: Format,
    now: i64,
) -> Result<Vec<u8>, PgpError> {
    if recipients.is_empty() {
        return Err(PgpError::NoRecipients);
    }
    let builder = match payload {
        Payload::Text(text) => {
            let mut data = MessageBuilder::from_bytes("", canonicalize_eol(text.as_bytes()));
            data.data_mode(DataMode::Utf8)
                .map_err(|_| PgpError::NotAMessage)?;
            data
        }
        Payload::Binary(bytes) => MessageBuilder::from_bytes("", bytes.to_vec()),
    };
    let mut builder = builder.seipd_v1(rand::thread_rng(), SymmetricKeyAlgorithm::AES256);
    for cert in recipients {
        match cert.encryption_key(now)? {
            EncryptionKeyRef::Sub(sub) => builder
                .encrypt_to_key(rand::thread_rng(), sub)
                .map_err(|_| PgpError::NoEncryptionKey)?,
            EncryptionKeyRef::Primary(primary) => builder
                .encrypt_to_key(rand::thread_rng(), primary)
                .map_err(|_| PgpError::NoEncryptionKey)?,
        };
    }
    match format {
        Format::Armored => builder
            .to_armored_string(rand::thread_rng(), ArmorOptions::default())
            .map(String::into_bytes)
            .map_err(|_| PgpError::NotAMessage),
        Format::Binary => builder
            .to_vec(rand::thread_rng())
            .map_err(|_| PgpError::NotAMessage),
    }
}

/// openpgp.js `util.canonicalizeEOL`: give every LF that lacks a preceding CR one; a lone CR is
/// left untouched.
fn canonicalize_eol(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    for (i, &byte) in data.iter().enumerate() {
        if byte == b'\n' && (i == 0 || data[i - 1] != b'\r') {
            out.push(b'\r');
        }
        out.push(byte);
    }
    out
}

fn parse_message(bytes: &[u8]) -> Result<Message<'_>, PgpError> {
    if bytes.starts_with(b"-----BEGIN") {
        Message::from_armor(BufReader::new(bytes))
            .map(|(message, _)| message)
            .map_err(|_| PgpError::NotAMessage)
    } else {
        Message::from_bytes(bytes).map_err(|_| PgpError::NotAMessage)
    }
}

/// Recipient key ids of an armored or binary message, uppercase hex, in packet order. An
/// anonymous ("wildcard") recipient is `0000000000000000`. This is the reference's
/// `getEncryptionKeyIDs()`, used by the stale-recipient-key check.
pub fn recipients(message: &[u8]) -> Result<Vec<String>, PgpError> {
    match parse_message(message)? {
        Message::Encrypted { esk, .. } => {
            let mut ids = Vec::new();
            for session_key in esk {
                if let Esk::PublicKeyEncryptedSessionKey(pkesk) = session_key
                    && let Ok(id) = pkesk.id()
                {
                    ids.push(hex_digits(&id.to_string()));
                }
            }
            Ok(ids)
        }
        _ => Err(PgpError::NotAMessage),
    }
}

/// Decrypt to text, undoing line-ending canonicalisation like openpgp.js `nativeEOL`
/// (CRLF → LF; a lone CR is kept). Armored or binary input.
pub fn decrypt_text(
    message: &[u8],
    key: &SecretCert,
    passphrase: &str,
) -> Result<String, PgpError> {
    let bytes = decrypt_binary(message, key, passphrase)?;
    let text = String::from_utf8(native_eol(&bytes)).map_err(|_| PgpError::NotUtf8)?;
    Ok(text)
}

/// openpgp.js `util.nativeEOL`: CRLF becomes LF; a lone CR is kept.
fn native_eol(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        if data[i] == b'\r' && i + 1 < data.len() && data[i + 1] == b'\n' {
            i += 1;
            continue;
        }
        out.push(data[i]);
        i += 1;
    }
    out
}

/// Decrypt to the literal's raw bytes, unchanged. Armored or binary input.
pub fn decrypt_binary(
    message: &[u8],
    key: &SecretCert,
    passphrase: &str,
) -> Result<Vec<u8>, PgpError> {
    let message = parse_message(message)?;
    let mut decrypted = message
        .decrypt(&Password::from(passphrase), &key.0)
        .map_err(|_| PgpError::CannotDecrypt)?;
    if decrypted.is_compressed() {
        decrypted = decrypted
            .decompress()
            .map_err(|_| PgpError::CannotDecrypt)?;
    }
    decrypted.as_data_vec().map_err(|_| PgpError::CannotDecrypt)
}
