# Scenarios

Language-neutral HTTP checks. The same files run against the JS reference
(`just ref-serve`, `:8787`) and against `n3xu5d`. **A port task is done when its scenarios pass
on both.** Run: `just smoke` (reference) or `just smoke http://127.0.0.1:8080` (Rust).

## Files

- `seed.json`: the shared starting state (users, roles, passwords, session cookies, env vars,
  rate limits). Both servers load it in test mode.
- `<area>/*.toml`: one scenario per file, run in path order. Each file starts from a fresh
  seed (the runner calls `POST /__test/reset`, a test-mode-only endpoint) unless it sets
  `reset = false`.

**`pages/` is different:** page-parity specs (`[[page]]`) for `crates/web/tests/parity.rs`,
which runs the reference itself and compares whole pages byte for byte (the typeface aside:
see `same_font` there). `n3x smoke` skips it.

## Format

```toml
name = "login lands on /sso"     # shown in output
host = "n3xu5.art"               # optional; the Host header (= tenant). Default n3xu5.art
reset = true                     # optional; default true
servers = ["n3xu5d"]             # optional; default both. For deliberate divergences (e.g. IdP login)

[[step]]
name = "login via /mail goes to /sso"
method = "POST"                  # default GET
path = "/mail/login"             # may use ${captures}
as = "bob"                       # optional; send seed user bob's session cookie
form = { handle = "carol", password = "correct-horse-battery" }   # urlencoded body
# json = '{"a":1}'               # raw JSON body instead (sets content-type)
# headers = { Authorization = "Bearer x" }
# client_ip = "10.9.9.9"         # default: one fixed IP per scenario file

[step.expect]
status = 303                     # or a list: [302, 303]
location = "/sso"                # exact; or location_prefix / location_regex
contains = ["..."]               # substrings that must appear in the body
not_contains = ["..."]           # substrings that must not
region = '<div class="hub">([\s\S]*?)</div>'   # optional: contains/not_contains look only inside capture 1
body_prefix = "export function"  # body must start with this
headers = { "x-frame-options" = "DENY" }        # header must CONTAIN this value (case-insensitive name)
headers_absent = ["location"]
header_not_contains = { "strict-transport-security" = "includeSubDomains" }
set_cookie = ["n3xu5_session"]   # cookie names that must be set
json = { "/m.homeserver/base_url" = "https://x" }  # JSON Pointer (RFC 6901) → exact value

[step.capture]                   # saved for later steps as ${name}
tid = { from = "location", regex = '/board/t/(\d+)' }   # from = location | body | header:<name>
```

**Servers.** Run with `--server reference` (default) or `--server n3xu5d` (`just smoke-rs`). A
scenario with `servers = [...]` is skipped on any server not listed, and says so in the output.
Use it only where the port deliberately diverges, and say why in a comment.

**Cookies.** Each scenario keeps its own cookie jar. `Set-Cookie` values from responses are
sent on later steps, attributes aside (`Secure` is honoured by the servers, not the runner,
because tests talk plain HTTP to localhost). `as = "<user>"` overrides the session cookie for
one step.

**Client IP.** Rate limits key on the client address. The runner sends a per-file IP as
`CF-Connecting-IP` (what the reference reads) and `X-Forwarded-For` (what `n3xu5d` will read
behind Caddy), so one file's login attempts can't throttle another's.

## Rules for writing them

- Assert **behaviour a user or relying party can see**: status, redirect target, form
  fields, visible text, headers. Don't assert internal markup that a faithful port could
  legitimately change; if a check needs a regex over HTML, prefer `region` + `contains`.
- Scenarios are written **before** the port (by Claude), and must be green against the
  reference first. A scenario that only passes on one server is a finding, not a flake.
- No real secrets, keys or personal data, ever. Test values only, as in `seed.json`.
