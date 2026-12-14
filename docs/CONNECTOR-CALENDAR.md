# The calendar connector: Claude reads and changes your n3xu5 calendar

Nova, 12-14: "I'm trying to start using n3xu5 calendar; if you can't connect to that, you can build
a way to and deploy it." This is that way: n3xu5d serves a remote MCP server, and Claude connects to
it as a custom connector.

## What it is

- **Where:** `https://n3xu5.art/mcp`, on the co-op tenant (`crates/web/src/mcp.rs`). MCP's
  Streamable HTTP transport, stateless: each `POST` carries one JSON-RPC message and gets one JSON
  answer. `GET` and `DELETE` answer `405`.
- **Tools:** `list_events`, `get_event`, `free_busy`, `list_calendars` (read only), and
  `create_event`, `update_event`, `delete_event`. They call the same code as `/cal` and
  `/api/cal/*` (`apps::calendar`), as the signed-in member, so a connector can do exactly what that
  member can do on the calendar page and nothing more. New events go on the member's own calendar,
  private, unless the call names another calendar or `public`.
- **Times:** in as ISO 8601 with an offset or `Z` (a time with no offset is refused rather than
  guessed); out in UTC, with the member's own time-zone setting alongside when they've set one.
  A recurring series lists once per occurrence, all with the series' id.

## How it signs in (deploy-day review)

The co-op is an OAuth resource server; the IdP (`sso.n3xu5.art`) is the authorization server, as
MCP's authorization spec has it.

1. Claude calls `/mcp` with no token and gets `401` with
   `WWW-Authenticate: Bearer resource_metadata="https://n3xu5.art/.well-known/oauth-protected-resource/mcp"`.
2. That metadata (RFC 9728) names `https://sso.n3xu5.art` as the authorization server. The IdP
   now also answers `/.well-known/oauth-authorization-server` (RFC 8414), the same facts as its
   OpenID discovery plus `refresh_token`.
3. The member signs in at the IdP as for any site, then sees a consent page that says, in bold,
   that Claude can **read, add, change and delete events on your calendar**, for as long as they
   stay connected, and that changing their password disconnects it.
4. The token endpoint issues an access token (1 hour, as before) with scope `openid calendar`, and a
   refresh token.
5. `/mcp` accepts only an unexpired access token whose scope holds `calendar`, for a member who
   isn't disabled. A session cookie, a JMAP token or an ordinary OpenID token is refused.

What's new on the sign-in side (migration `0036_oidc_refresh.sql`):

- **The `calendar` scope.** A client may ask for it only if it was registered with
  `--scope calendar`; for every other client it's dropped like any unknown scope. Such a client
  always gets `openid`, and an empty scope means "everything it's registered for", as MCP clients
  send. Nothing changes for existing clients (`extra_scopes` defaults to empty).
- **Refresh tokens**, only for clients registered with `--refresh`: 30 days, stored as SHA-256,
  single use (redeeming one deletes it and issues a new pair; reusing the old one fails), and bound
  to the client that got it. Every one of a member's refresh tokens is deleted when they change
  their password, reset it by recovery, or an admin signs them out everywhere. Expired ones are
  purged with the other expired rows.
- **Not re-checked on refresh:** `require_scope` and the member's role are checked at sign-in, not
  at each refresh. A grant taken away still leaves a connector working until it next needs a
  sign-in (at most 30 days) unless the member is also signed out everywhere or disabled; a
  disabled member's tokens stop working at once (`/mcp` checks `users.disabled`).
- **Who may connect:** the client is registered with `--require-scope connector:claude`, so only
  admins and members holding that grant can sign in to it.

## Deploy notes (the laptop, in the weekly window, with Nova's go)

No new environment variables and no new config keys. One migration (`0036`), applied on start.

1. Deploy `main` as usual: `cd ~/DevOps/Native/n3xu5-rs && deploy/redeploy.sh`.
2. Check the two new metadata documents answer `200`:

   ```bash
   curl -s -o /dev/null -w "resource %{http_code}\n" https://n3xu5.art/.well-known/oauth-protected-resource/mcp && curl -s -o /dev/null -w "as %{http_code}\n" https://sso.n3xu5.art/.well-known/oauth-authorization-server && curl -s -o /dev/null -w "mcp %{http_code}\n" -X POST https://n3xu5.art/mcp
   ```

   Expect `resource 200`, `as 200`, `mcp 401`.
3. Register Claude as a client, on the box (its own go; it prints a client secret **once**, which
   Nova copies straight into Claude and nowhere else):

   ```bash
   ssh n3xu5-box 'docker exec n3xu5d n3x oidc client add --db /data/n3xu5.db --id claude-calendar --label "Claude" --redirect https://claude.ai/api/mcp/auth_callback --redirect https://claude.com/api/mcp/auth_callback --scope calendar --refresh --require-scope connector:claude'
   ```

   Nova is an admin, so she needs no grant. Anyone else who should connect gets the
   `connector:claude` grant.
4. In Claude: **Settings > Plugins > Add custom connector** (Connections, where Settings shows
   that). Name: `n3xu5 calendar`. URL: `https://n3xu5.art/mcp`. Under **Advanced settings**, client
   ID `claude-calendar` and the secret from step 3. Then Connect, sign in at `sso.n3xu5.art`, and
   accept the consent page.

To disconnect it: change the password, or press **sign out everywhere** for the member on `/admin/members`.
To remove it for good, delete the `claude-calendar` row from `sso_clients`.
