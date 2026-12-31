# Build, test and change n3xu5

This guide starts with an empty computer and ends with a merged change. Do the steps in this sequence.

We tested the steps on a clean Ubuntu 24.04 on 2026-12-30. Debian 13 has the same packages. On other systems, the names of the
packages are different.

## 1. Set up the computer

You need 8 GB of memory, 30 GB of free disk and an internet connection.

1. Install the system packages:

   ```sh
   sudo apt update
   sudo apt install -y build-essential pkg-config libssl-dev libwayland-dev libxkbcommon-dev git curl python3 nodejs rustup
   ```

   The two packages with `wayland` and `xkbcommon` are for the desktop app. If your system has no `rustup` package, get it from
   [rustup.rs](https://rustup.rs).

2. Get the code:

   ```sh
   git clone https://github.com/n3xu5-art/n3xu5-rs
   cd n3xu5-rs
   ```

3. Install the Rust version that `rust-toolchain.toml` names. This command does it:

   ```sh
   rustup show
   ```

4. Install the four tools of the checks. This takes some minutes:

   ```sh
   cargo install --locked just cargo-nextest cargo-deny typos-cli
   export PATH="$HOME/.cargo/bin:$PATH"
   ```

   Put the second line in `~/.profile` too, so that the next terminal finds the tools.

5. Make sure that all is correct:

   ```sh
   just
   ```

   It shows the list of commands (recipes). They are in the file `justfile`.

## 2. Run n3xu5 on your computer

There are two ways. Both keep all data in memory. When you stop the server, the data is gone.

**With a browser and the desktop app.** This starts a server with one member, who has mail, files and events:

```sh
cargo run -p n3xu5-app --example playground
```

Open `http://127.0.0.2:8099` in a browser and sign in as `carol`, with the password `correct-horse-battery`. The terminal also shows
the command that starts the desktop app for this server.

**With the configuration of the tests.** This starts the server on port 8080, with the members of `scenarios/seed.json`:

```sh
just serve-test
```

The server selects the site from the name of the host. Thus a request must say which site it wants:

```sh
curl -H 'Host: n3xu5.art' http://127.0.0.1:8080/
curl -H 'Host: sso.n3xu5.art' http://127.0.0.1:8080/
```

Never use test mode on a server that other people can reach. In test mode, one request deletes all data. The server refuses to
start in test mode on a public address.

To see more in the log, set `RUST_LOG`:

```sh
RUST_LOG=n3xu5_web=debug just serve-test
```

## 3. Run the checks

```sh
just check
```

This is the gate. A change is complete only when it passes. The first run builds everything and takes some time. The next runs
are much faster. These commands are parts of it, for work in small steps:

| Command | What it checks |
|---|---|
| `just fmt-check` | The format. `cargo fmt --all` corrects it |
| `just clippy` | Rust's own advice. Each warning is an error here |
| `just test` | All tests. For one file: `cargo nextest run -p n3xu5-web --test news` |
| `just deny` | Licenses and known faults of the libraries |
| `just typos` | Spelling |
| `just wasm` | The parts that browsers and phones share still build for WebAssembly |
| `just routes` | `docs/ROUTES-RS.md` agrees with the code |
| `just web-and-app` | Each function of the website or the app is in `docs/design/WEB-AND-APP.md` |
| `just tree` | The server did not get more libraries without a reason |
| `just scenarios` | Full requests against a server that runs |
| `just steps-check` | The list of tasks that only Nova can do (`human/steps.json`) |
| `just cycle` | The records of the weekly cycle |

The gate has some smaller checks too. `just` shows all commands, and the line `check:` in `justfile` has the parts of the gate.

`just english` gives warnings about the text that you changed. It is not in the gate and stops nothing.

`just spec` checks the rules in `spec/`. It is not in the gate, but GitHub runs it. It needs one Python package:
`python3 -m pip install 'jsonschema==4.26.0'`, in a virtual environment (package `python3-venv`).

## 4. Make a change

1. Make a branch: `git switch -c my-change`.
2. Write a test that fails without your change. [`code.md`](code.md) tells where tests and code go, and has an example.
3. Change the code until the test passes.
4. Change the document that describes this function. If there is none, write one. [`../ENGLISH.md`](../ENGLISH.md) has the rules for the text.
5. Run `just check`.
6. Commit and push. If you are not a maintainer, push to your own fork.
7. Open a pull request on GitHub. The description has a form. Fill in each line of it. Two lines have a fixed format, and a check
   reads them:
   - `Cycle:` with `nigredo` (new work), `albedo` (criticism and corrections), `rubedo` (other people use it), `exit` or `upkeep`
     (maintenance). If you do not know, write `upkeep`.
   - `Deploy review:` with the risk for the live server, or `nothing to weigh`.
8. GitHub runs the same checks, but not `just scenarios`. It also uses the website in Firefox and Chrome. The first lines of
   `scripts/browser.mjs` tell how to do that on your computer. Merge only when all checks of the last commit are green. A maintainer merges.

A merge does not change the live server. [`operate.md`](operate.md) tells how a new version gets there.

**Some changes need a second person who knows the subject:** sign-in, encryption, a change to the database, and all code that reads
files from strangers. Say so in the pull request, and wait for that person.

## 5. When something fails

| What you see | Cause | What to do |
|---|---|---|
| `error: linker 'cc' not found`, or `pkg-config` or `openssl` in an error | The system does not have one of the packages | Do step 1 of §1 again |
| `just: command not found`, `no such command: nextest` | The tools are not in the path | `export PATH="$HOME/.cargo/bin:$PATH"` |
| `routes` fails | You added, moved or removed a route, or lines moved in that file | `node scripts/routes-rust.mjs`, then commit `docs/ROUTES-RS.md` |
| `web-and-app` says that a route is on no line | You added a function to one side only | Add it to a table in `docs/design/WEB-AND-APP.md` §3 |
| `tree` says that the server's tree grew | A new library brings others with it | Find a way without it, or add the line that the message shows to `docs/design/SLIM.md` |
| `deny` names an advisory (`RUSTSEC-…`) that you did not cause | Somebody found a fault in a library | Update that library in a pull request of its own: `cargo update -p <name>` |
| `typos` does not know a correct word | It is a name | Add it to `typos.toml`, with a comment that says why |
| A test fails only sometimes | Two tests share something, or a time limit is too short | Run it alone, many times: `cargo nextest run -E 'test(<name>)' --retries 0`. Repair it. Do not skip it |
| `migration … was previously applied but has been modified` | Somebody changed an old migration file | Never change an old migration. Put the file back and add a new one |
| `no ./reference` | The old site is not on your computer | Nothing. See [the start page](README.md) |
