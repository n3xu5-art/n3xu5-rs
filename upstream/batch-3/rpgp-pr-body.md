The key builder's tests check the structure of generated keys, but none encrypts to one and decrypts again, as #384 asks.

Closes #384

`tests/generated_key_roundtrip.rs` generates a key with one encryption subkey for each encryption key type, exports the public key through armor, checks its bindings, encrypts to the subkey and decrypts with the secret key:

- v4 (Ed25519Legacy primary): ECDH Curve25519Legacy, X25519, X448, with SEIPDv1 and SEIPDv2
- v6 (Ed25519 primary): X25519, X448, with SEIPDv2
- ignored as slow in debug builds, like the builder's own slow tests: ECDH P-256, P-384 and P-521 (v4 and v6), RSA 2048, and a password-protected v4 and v6 key (a v6 key's default S2K is Argon2, about 10 s in debug)
- with the `pqc` feature: ML-KEM-768+X25519 and ML-KEM-1024+X448 subkeys on a v6 key

The default tests take under a second. It's a new file, so it doesn't touch `builder.rs`.

Ran locally: `cargo test --test generated_key_roundtrip` (also with `--all-features`), the ignored tests with `--release -- --ignored`, `cargo clippy --all-features --tests`, `cargo fmt --check`.

Written with Claude Code, an AI coding assistant.
