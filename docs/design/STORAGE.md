# Where member data lives when the disk isn't enough (design, 2026-11-04)

**Nova, 2026-11-04:** *"figure out where extra storage will go (S3? B2?) and mostly store things
there but encrypt and obfuscate things before they touch a third party."* For review; not built.

## 1. What a storage company would see today, if we just pointed the store at it

The store (`crates/store`, on `object_store`) can talk to any S3-compatible service with a
feature flag. But sending objects there as they are would show the company:
- **who owns what:** object names carry the member's number (`u/<user>/<random>.bin` for files,
  `<user>/<uuid>` for mail, `<user>/<slug>` for pages);
- **who mail is for:** encrypted mail is OpenPGP (RFC 9580), whose header names the recipient's key id;
- **sizes and timing:** exact lengths, and when each object was written and read.
The contents of files and mail are already encrypted in the member's browser; these leaks are
the metadata around them.

## 2. The design: a sealed layer between n3xu5d and the provider

`n3xu5d → seal → provider`, with a local cache in front:

1. **Opaque names.** The remote name is `HMAC-SHA256(name key, local name)`, hex. The provider
   sees a flat set of random names; only n3xu5d can map a member's object to its remote name.
2. **A second encryption layer.** Every object is sealed again with XChaCha20-Poly1305 under a
   key that lives only on the VPS (`/opt/n3xu5d/keys/storage.key`, beside `seal.key`, and in the
   encrypted backup). This hides the OpenPGP headers (recipient key ids) and the file format.
   Members' own encryption stays underneath; this layer protects metadata, not content.
3. **Padded sizes.** Each sealed object is padded to the next size bucket (powers of two up to
   1 MiB, then whole MiB steps), so lengths say little about what's inside.
4. **A local cache.** Recent and small objects stay on the VPS disk; the remote is the bulk and
   the source of truth. The disk guard (`[files] min_free_bytes`) then protects the cache and
   the database, not member data.
5. **Timing:** writes can be batched (a short queue) so upload times don't map one-to-one to
   member actions. A later refinement; not in the first version.

What it doesn't hide: that n3xu5 stores N objects of roughly these sizes with this provider.
Losing `storage.key` means losing the remote data, so it's backed up like `seal.key`.

## 3. Which provider

| | Price (storage) | S3 API | Notes |
|---|---|---|---|
| **Backblaze B2** | about $6/TB/month | yes | **Recommended.** We already use it for backups and know it works from the VPS. A separate bucket and an application key limited to that bucket, so the data and backup keys never mix. |
| Hetzner object storage | about €5/TB/month | yes | EU; a new account. |
| Wasabi | about $7/TB/month | yes | 90-day minimum charge per object. |
| Cloudflare R2 | about $15/TB/month | yes | No egress fees, but it's Cloudflare, which we're leaving (D-1). |

Prices are as I remember them; check them before choosing. At the ≤$50/month budget (restack
§5), B2 holds several TB.

## 4. Work, once approved

1. `crates/store`: an `Remote` backend on `object_store`'s S3 support, and a `Sealed` wrapper
   (names, sealing, padding) with tests: a round trip; the provider-side bytes contain no
   member number, PGP header or plaintext length; a wrong key fails closed.
2. The local cache and a background copier; config `[store] remote = …`.
3. A migration that seals and copies existing objects, verified by reading each one back.
4. The backup script includes `storage.key`; the restore test proves a remote object opens.
