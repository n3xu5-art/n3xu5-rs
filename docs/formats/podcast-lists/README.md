# Podcast lists: the format

Version 1, 2026-12-30. This folder is public domain (CC0 1.0). Any app can use the format, with n3xu5 or without it.

It describes how a person's podcast lists are kept: the shows that they follow, favorites, a queue, the place in each
episode, and the episodes that they finished. Each list is encrypted on the person's own device. A server that stores the
lists cannot read them.

| File | What it is |
|---|---|
| `lists.schema.json` | The content of each record (JSON Schema, 2020-12) |
| `test-data.json` | Two keys, and one sealed record of each kind with its content. An app that opens all of them reads the format correctly |

## 1. The records

| Record | Sealed with | Content |
|---|---|---|
| `key` | the person's own data key | the podcast key and its number |
| `private` | the person's own data key | shows with a secret address, their favorites and queue, and settings |
| `library` | the podcast key | public shows, and the queue |
| `favorites` | the podcast key | favorite episodes |
| `places` | the podcast key | the place in each episode that is started and not finished |
| `heard` | the podcast key | the episodes that are finished |

The podcast key is 32 random bytes. It opens only podcast lists. So a person can give it to one more app, and that app cannot open their mail, files or
private shows.

## 2. The seal

1. Write the content as JSON, in UTF-8.
2. Add spaces at the end, up to the next multiple of 4,096 bytes. The spaces hide the exact size. A JSON reader ignores them.
3. Encrypt with AES-256-GCM. The IV is 12 random bytes, new for each save. The additional data is the text `n3xu5 podcasts-NAME v1`, with the name of the record,
   for example `n3xu5 podcasts-library v1`. So a record does not open as a different one.
4. The sealed record is the IV, then the encrypted text with its 16-byte tag, as base64url without `=`.

## 3. Names

- **A show** has the name (`id`) that it got when the person followed it: its `podcast:guid`, if that is a UUID, in small letters. If it has none, or if a different show
  in the list has that name, it is `H("n3xu5 show v1", address)`, in hex. The address is the feed address as the URL Standard writes it (WHATWG), without `#` and what follows. The name stays the
  same, also if the feed gets a different `podcast:guid`. The show of an episode in the favorites or the queue gets its name in the same way, also if the person does not follow that show.
- **An episode** has the first 16 hex characters of `H("n3xu5 episode v1", show, guid)`: the name of its show, and the `guid` of the episode.
  - The `guid` has no spaces at its start and end, no control characters, and none of U+202A to U+202E, U+2066 to U+2069 and U+FEFF. It ends after 2,000 bytes, or before the character that goes over this limit.
  - If the episode has no `guid`, the address of the sound is in its place, as the URL Standard writes it, with `#` and what follows. This is so for all episodes that share one `guid`.
- **`H`** is the SHA-256 of all its texts, one after the other, in UTF-8. Before each text comes its length in bytes, as 8 bytes, the largest first.

## 4. Rules for an app

- **Keep what you do not know.** An app that changes a record keeps all fields that it does not know, in the record and in each item. It changes only the fields that it means to change, because a different device can have changed the others.
- **Order counts.** The first favorite is the newest one. The first item of the queue is the next one.
- **Two devices.** A save names the version that the app read: the SHA-256, in hex, of the sealed text. If the stored record is a different one, the save is refused. Read the
  record again, make the same change again, and save.
- **A new podcast key** replaces the old one in one save, together with all records that the old key sealed. The number of the key goes up by one. The number inside the record `key` and the number that the server stores for it
  must be the same. An app never goes back to a key with a lower number.
- **If a record that was there is missing, stop.** Do not save an empty one without a question to the person.
- **Settings** (in `private`): `speed` (1 is the ordinary speed), `back` and `forward` (the skips, in seconds), and `go_on` (true: the queue continues after an episode). An app uses its own value for one that is not there.
- A record does not say when it was changed.
