# Answers for tests

These are real answers from the old JavaScript server (`just ref-serve`, with the data of `scenarios/seed.json`), from 2026-10-25. The test `tests/fixtures.rs` reads each one into its type from `n3xu5-api`, writes it again, and compares the two as JSON. If a field is missing,
has a different name or a different type, the test fails.

The tokens and invitation codes here come from that local run. They open nothing, and are not secrets.

Two answers are not here:

- `POST /api/messages` as **JSON**. The old server fails there (500). This is a real fault since 2026-07-16: `guestMessage` hides the helper `body()` with its own `const { body }`. The way with a form works. The type is what the old server clearly
  wanted to send, `{"ok": true}`.
- `POST /api/cal/event`. It needs a project with crew, and the seed does not have one yet. The type `Event` comes from the baseline schema.
