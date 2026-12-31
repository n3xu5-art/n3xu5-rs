# The calendar connector

With this connector, Claude can read and change your n3xu5 calendar.

The server program `n3xu5d` has a remote MCP server. Claude connects to it as a custom connector.

Nova asked for it on 2026-12-14: "I'm trying to start using n3xu5 calendar; if you can't connect to that, you can build a way to and deploy it."

## Connect it

The operator gives you the client secret privately. Put it only in Claude, and do not send it to other people. Your account must be an admin, or have the grant `connector:claude`.

1. In Claude, open **Settings > Plugins > Add custom connector**. If Settings shows "Connections" and not "Plugins", use that.
2. Name: `n3xu5 calendar`. Address: `https://n3xu5.art/mcp`.
3. In **Advanced settings**, type the client ID `claude-calendar` and the secret.
4. Press Connect, and sign in at `sso.n3xu5.art`.
5. Read the consent page, and accept it. It says that Claude can **read, add, change and delete events on your calendar** until you disconnect it.

**To disconnect it,** change your password. An admin can also press **sign out everywhere** for you on `/admin/members`, or take the grant away. Each of these stops Claude immediately.
An admin does not need the grant. To stop Claude for an admin, use the password or **sign out everywhere**.

## What Claude can do

- **Read:** `list_events`, `get_event`, `free_busy`, `list_calendars`.
- **Change:** `create_event`, `update_event`, `delete_event`.

The connector uses the same code as `/cal`, as the member who signed in. So it can do exactly what that member can do on the calendar page, and nothing more.

- A new event goes on the member's own calendar, and is private. The call can name another calendar, or `public`.
- If the member keeps the calendar sealed, the private events are not in the answers, and Claude cannot add a private event. `list_events` and `free_busy` tell Claude that private events are not there. So a time that looks free
  can have an event.
- Times go in as ISO 8601, with an offset or `Z`. The server refuses a time with no offset. Times come out in UTC. If the member set a time zone, the answer has it too.
- An event that repeats shows one time for each date. All of them have the same id.

## For the operator: set it up

1. Make sure that the server answers:

   ```bash
   curl -s -o /dev/null -w "resource %{http_code}\n" https://n3xu5.art/.well-known/oauth-protected-resource/mcp && curl -s -o /dev/null -w "as %{http_code}\n" https://sso.n3xu5.art/.well-known/oauth-authorization-server && curl -s -o /dev/null -w "mcp %{http_code}\n" -X POST https://n3xu5.art/mcp
   ```

   The correct answers are `resource 200`, `as 200` and `mcp 401`.
2. Register Claude as a client. The command prints the secret **one time**. Give it privately to the members who can connect. Each of them puts it only in Claude:

   ```bash
   ssh n3xu5-box 'docker exec n3xu5d n3x oidc client add --db /data/n3xu5.db --id claude-calendar --label "Claude" --redirect https://claude.ai/api/mcp/auth_callback --redirect https://claude.com/api/mcp/auth_callback --scope calendar --refresh --require-scope connector:claude'
   ```

3. Give the grant `connector:claude` to each member who can connect. An admin does not need it.

To remove the connector for all members, delete the row `claude-calendar` from the table `sso_clients`. Claude stops immediately.

## For developers: how it works

The code is in `crates/web/src/mcp.rs`, and the tests are in `crates/web/tests/mcp_calendar.rs`.

**The transport** is Streamable HTTP of MCP, with no state. Each `POST` has one JSON-RPC message, and gets one JSON answer. `GET` and `DELETE` get `405`.

**The sign-in** follows the authorization part of MCP. The co-op is the resource server, and `sso.n3xu5.art` is the authorization server.

1. Claude calls `/mcp` with no token. It gets `401`, with
   `WWW-Authenticate: Bearer resource_metadata="https://n3xu5.art/.well-known/oauth-protected-resource/mcp"`.
2. That address (RFC 9728) names `https://sso.n3xu5.art`. There, `/.well-known/oauth-authorization-server` (RFC 8414) has the same facts as the OpenID discovery, and also
   `refresh_token`.
3. The member signs in, and accepts the consent page.
4. Claude gets an access token for one hour, with the scope `openid calendar`, and a refresh token.
5. `/mcp` accepts only an access token that is still valid. The calendar tools need the scope `calendar`. With the scope `inbox`, an admin can use only the tools for the role mail. The member must not be disabled. The server refuses a session cookie, a JMAP token and a usual OpenID
   token.

**The `calendar` scope:** only a client with `--scope calendar` can ask for it. For all other clients, the server ignores it, as it does with any unknown scope. A client with this option always gets `openid` too.
MCP clients send an empty scope, and this means "all that the client has".

**Refresh tokens:** only a client with `--refresh` gets them. Each one is valid for 30 days, and works one time. Then the client gets a new pair. A token belongs to one client, and the server stores only
its SHA-256.

**When the tokens stop:** the server deletes all codes, access tokens and refresh tokens of a member in these cases:

- the member changes the password
- the member sets a new password with a recovery
- an admin signs the member out everywhere.

The server also asks these questions each time that a client uses or refreshes a token. If one answer is no, it refuses the token:

- Is the client still registered?
- Is the member not disabled?
- Does the member still have the grant or the role that the client needs?

If you give the grant back, an access token that is still valid works again. To prevent that, also sign the member out everywhere.
