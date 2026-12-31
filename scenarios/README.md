# Scenarios

A scenario is a check over HTTP that does not depend on a language. The same files run against the old JavaScript server, the *reference* (`just ref-serve`, `:8787`), and against `n3xu5d`. **A port task is complete when its scenarios pass on the two servers.**

- For the reference, run `just smoke`.
- For the Rust server, run `just serve-test`, and then `just smoke-rs` in a second terminal.

## Files

- `seed.json` is the state at the start: users, roles, passwords, session cookies, environment variables and rate limits. The two servers load it in test mode.
- `<area>/*.toml` has one scenario in each file. They run in the order of their paths. Each file starts with a new seed, because the runner calls `POST /__test/reset`. This address exists only in test mode. With `reset = false`, the file continues with the
  state of the file before it.
- `pages/` is different. It has the specifications for page parity (`[[page]]`), for `crates/web/tests/parity.rs`. That test runs the reference itself, and compares whole pages byte for byte. Only the typeface can be different (see `same_font` there). `n3x smoke` ignores
  this folder.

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

**Servers.** `--server reference` is the default. For the Rust server, use `--server n3xu5d` (`just smoke-rs`). If a scenario has `servers = [...]`, the runner skips it on all other servers, and says so. Use this only where the port is different on purpose, and
write the reason in a comment.

**Cookies.** Each scenario has its own cookies. The runner sends the values from `Set-Cookie` in the later steps, and ignores the attributes. For example, `Secure` is for the servers and not for the runner, because the tests use plain HTTP to localhost.
`as = "<user>"` replaces the session cookie for one step.

**Address of the client.** The rate limits count by the address of the client. The runner sends a different address for each file, in two headers. The reference reads `CF-Connecting-IP`. `n3xu5d` reads `X-Forwarded-For`, which Caddy sets in normal use. So the sign-ins of one file cannot use up the limit of
another file.

## Rules for new scenarios

- **Check behaviour that a user or a connected site can see:** the status, the target of a redirect, form fields, visible text and headers. Do not check markup inside the page that a correct port can change. If a check needs a regular expression on HTML, `region` with
  `contains` is better.
- **Write the scenario before the port** (Claude does this). It must first pass on the reference. If a scenario passes on only one server, this is a finding, and not a test that fails by chance.
- **Never use real secrets, keys or personal data.** Use only test values, as in `seed.json`.
