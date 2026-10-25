# Response fixtures

Real responses captured from the JS reference server (`just ref-serve`, seeded from
`scenarios/seed.json`) on 2026-10-25. `tests/fixtures.rs` round-trips each one through its
`n3xu5-api` type: deserialize, serialize, compare as JSON. A missing, renamed or mistyped field
fails the test. Tokens and invite codes in here are throwaway values from that local run, not
secrets.

Not captured, and why:
- `POST /api/messages` as **JSON**: the reference crashes (500) on that path, a real bug
  since 2026-07-16 (`guestMessage` shadows the `body()` helper with its own `const { body }`).
  The form path works. The type is the reference's evident intent, `{"ok": true}`.
- `POST /api/cal/event`: needs project-crew setup the seed doesn't have yet. `Event` is typed
  from the baseline schema.
