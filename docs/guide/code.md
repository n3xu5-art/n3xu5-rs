# How the code is divided, and why

Read [`develop.md`](develop.md) first. It tells how to build and test.

## 1. The parts

One program, `n3xu5d`, is the server. It answers for all sites of n3xu5. One database file and one folder hold all data. There is no
other service that the server needs to start.

| Folder | What is in it | Input and output? |
|---|---|---|
| `crates/core` | Names, roles and limits, and the rules that check them | no |
| `crates/api` | The form of each request and answer. The server and the apps share it | no |
| `crates/pgp` | Encryption with OpenPGP | no |
| `crates/client` | What the device of a member does: open the keys, open the data | no |
| `crates/podcast` | Reads the feeds of podcasts, which strangers write | no |
| `crates/member` | The session of a member in a native app | yes |
| `crates/auth` | Passwords, sign-in codes, recovery codes | yes |
| `crates/db` | Opens the database. The migrations are in `crates/db/migrations/` | yes |
| `crates/store` | Files of members: on the disk, or in a storage service | yes |
| `crates/web` | All pages and all of the API. This is the largest part | yes |
| `crates/board` | The rules of the board games | no |
| `crates/site`, `crates/oidc-rp` | For other sites that use "Sign in with n3xu5" | yes |
| `crates/release` | The signed list of new versions of the app | yes |
| `bins/n3xu5d` | Starts the server | |
| `bins/n3x` | The command for the operator | |
| `bins/n3xu5-app` | The desktop app | |
| `bins/n3xu5-link` | Connects the Jellyfin server of a member to n3xu5 | |
| `workers/email-gate` | Runs at Cloudflare. It receives mail, encrypts it, and sends it to the server | |
| `static/` | Scripts for the browser, fonts, courses, the office apps | |

The parts with "no" input and output do not read files, the network or the clock. Thus they also build for browsers and phones, and
their tests are fast. `just wasm` checks this for five of them. Keep it that way: put input and output in another part.

In `crates/web/src`, one file is one subject. `apps/` has one file for each area of the site, for example `apps/calendar.rs`.
The files for sign-in are beside `apps/`: `idp.rs`, `passkey.rs`, `oidc.rs`, `recover.rs`. The page templates are in
`crates/web/templates/`. The SQL queries are in the same file as the page that uses them.

## 2. The way of one request

1. Caddy, a web server in front of `n3xu5d`, receives the request. It has the certificates for HTTPS.
2. `resolve` in `crates/web/src/lib.rs` looks at the name of the host and selects the site ("tenant"). The configuration lists the
   sites. An unknown name gets an error.
3. The router in the same file selects the function for the address. Each file has a function `routes()` with its addresses.
   `docs/ROUTES-RS.md` lists all of them.
4. The type of the first parameter decides what the function gets. `App` in `apps/mod.rs` gives the site and the session, if the
   person signed in. `State` gives the database, the files and the configuration.
5. The function returns a page or an error. `AppError` in `error.rs` makes the answer for errors.
6. A last layer adds the security headers.

There are two important kinds of site. `idp` is `sso.n3xu5.art`, the only place where a person signs in. `coop` is `n3xu5.art`, with
everything else. They have separate sessions and separate cookies. `n3xu5.art` can ask for the password again, only to open the keys of
the person in the browser.

## 3. The data

- **The database** is one SQLite file, `n3xu5.db`. When the server starts, it runs each new file in `crates/db/migrations/`, one
  time, in sequence.
- **The files** are in `objects/`, beside the database. Mail, files and group boards are encrypted before they get there.
- **The keys of a member.** The browser makes a random key, the "user data key". It encrypts the files. It also encrypts the
  private key that opens the mail. The server keeps only encrypted copies of the user data key: one for the password of the
  member, and one for the recovery phrase. `docs/design/KEYS.md` has the details.
- **A link to a file.** A file with a link has a key of its own. The link has what opens that key, in the part of the address that a
  browser does not send. `docs/design/SHARING.md` §12 has the format.
- **The keys of the server.** `seal.key` encrypts small secrets in the database, for example the seeds of sign-in codes. `oidc.jwk`
  signs the proof of a sign-in for other sites.

`docs/design/OPERATOR-BLIND.md` lists what the operator can and cannot see. If your change adds data, add a line there.

## 4. An example: add a page

This example adds the page `/hello`. It says hello to a member by handle, and to all other people without one.

1. Write the test first. Make the file `crates/web/tests/hello.rs`:

   ```rust
   //! `/hello`: an example of a page.

   mod common;

   use axum::http::StatusCode;
   use common::*;

   #[tokio::test]
   async fn it_greets_a_visitor_and_a_member() {
       let mut visitor = coop_guest().await;
       let page = visitor.get("/hello").await;
       assert_eq!(page.status, StatusCode::OK);
       assert!(page.body.contains("Hello, visitor."), "{}", page.body);

       let (_, state) = Client::new().await;
       let page = member(&state, "bob").get("/hello").await;
       assert!(page.body.contains("Hello, bob."), "{}", page.body);
   }
   ```

   `common` has the helpers. `coop_guest` is a browser with no session. `member` is a browser that is signed in as a member of the
   test data.

2. Run it. It must fail, because the page is not there:

   ```sh
   cargo nextest run -p n3xu5-web --test hello
   ```

3. Write the page. Make the file `crates/web/src/apps/hello.rs`:

   ```rust
   //! `/hello`: an example of a page.

   use axum::Router;
   use axum::http::StatusCode;
   use axum::response::Response;
   use axum::routing::get;

   use super::{App, doc, esc};
   use crate::state::AppState;

   pub fn routes() -> Router<AppState> {
       Router::new().route("/hello", get(hello))
   }

   async fn hello(app: App) -> Response {
       let session = app.session.as_ref();
       let name = session.map_or("visitor", |s| s.handle.as_str());
       let body = format!("<h1>hello</h1>\n<p>Hello, {}.</p>", esc(name));
       doc("hello", &body, StatusCode::OK, session, "")
   }
   ```

   `esc` makes a text safe for HTML. Use it for each value that comes from a person. A template (`crates/web/templates/`) does it
   for you, and is better for a page with more than some lines.

4. Tell the server about it, in `crates/web/src/apps/mod.rs`. Add `pub mod hello;` to the list of modules, and
   `.merge(hello::routes())` to the list in `routes`.

5. Run the test again. Now it passes.

6. Write the new list of addresses:

   ```sh
   node scripts/routes-rust.mjs
   ```

7. Run `just check`.

For a real page, do this too:

- **A form (POST) that a person sends:** call `origin_ok` first, as the other pages do. It refuses a form from another site.
- **A page about mail, calendar, files, groups, settings or shares:** add it to a table in `docs/design/WEB-AND-APP.md` §3. Say
  what the desktop app does.
- **New data:** add a migration with the next number. Never change an old migration. Data of a
  member must go when the account goes. It must also be in the export (`apps/export.rs`).
- **Something that belongs to a member and that other people can see:** use `access.rs`. It is the only place that decides who
  can see what.
- **The next deploy:** add a line to the newest list in `docs/deploys/`. Say what the change does, its risk, and how to check it
  on the live server.

## 5. The main decisions, and their reasons

`tasks/00-RESTACK.md` has the full list of decisions, with numbers such as `D-12`. These are the ones that you must know
before you change something large.

| Decision | Reason | More |
|---|---|---|
| **One server program, one SQLite file.** No Kubernetes, no database server, no message queue | It costs little, and we can run it on our own small server. A backup is then a copy of some files | `tasks/00-RESTACK.md` |
| **Rust everywhere.** The browser scripts and the mail Worker are the exceptions that remain | One language for the server, the browser and the apps | D-28, D-33 |
| **The aim: the operator cannot read the data of members.** Mail and files are sealed now. The document lists what is not | What the server cannot read, nobody can take from it | `docs/design/OPERATOR-BLIND.md` |
| **A person signs in only at `sso.n3xu5.art`** | People learn one address, so a false page is easy to see. Pages of members are on other names of the same domain, and must not get the session | D-15, D-16 |
| **All important pages work without JavaScript.** Mail and files need it, because the browser must decrypt | Tor Browser at its safest level has no JavaScript | D-28 |
| **No person pastes a private key** | People paste keys in the wrong place. The browser makes the keys and keeps them closed | D-27, `docs/design/KEYS.md` |
| **Limits protect security, not usage** | n3xu5 must not decide how much a member does. Limits stay on sign-in, codes and unknown senders | D-52 |
| **Private is the default.** One table of shares, and one function that reads it | With many places that decide, one of them is wrong | D-57, `docs/design/SHARING.md` |
| **Connect to free projects, and do not build a copy.** Send repairs to them first | Their people know the subject. A copy needs work forever | D-24, `docs/design/UPSTREAM.md` |
| **One way for each job, inside our code** | Each second way doubles the errors and the work | D-38, D-50, `docs/design/SLIM.md` |
| **Little code, many tests** | Code is what we must keep. A test shows that it still works | `AGENTS.md` |
| **Merge each day, deploy one time each week** | A merge is not a deploy: on the deploy day, a person decides what is good enough for the live site | `docs/RUNBOOK-weekly-deploy.md` |
| **Each deploy runs first on a copy of the live data** | A migration that fails on the copy hurts nobody | D-29, [`operate.md`](operate.md) |
| **MIT or Apache-2.0 for code, CC0 for documents** | All people can copy it, for each use. Nobody can take it away from n3xu5 | D-13 |

When you make a decision of this size, add it to that list, with the reason. "Because it was easier" is also a reason. Write it.

## 6. Names from the past

Some words in the code and in old documents need an explanation:

- **reference** is the first n3xu5, in JavaScript. A comment such as "the reference's `escHtml`" says where a behavior comes from.
- **RS-12**, **SN-3** and similar names are tasks in `tasks/TASKS.md`. **D-12** is a decision. **Row 88** is a line in `tasks/QUEUE.md`.
- **C**, **O** and **N** in old plans are Claude, OpenCode (another AI agent) and Nova.
- **nigredo, albedo, rubedo** are the steps of the weekly cycle: make it, criticize it, let other people use it.
- **crew** are the people who help to operate n3xu5. An **admin** can do more than the crew.
- **canary** has two meanings. The *deploy canary* is a new version that runs on a copy of the data. The *warrant canary* is a signed text
  with four statements, for example that there was no secret order. [`release.md`](release.md) tells how to sign it.
