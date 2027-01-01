# n3xu5-rs — task runner. `just` lists recipes. `just check` is THE gate: an OpenCode task is
# done only when `just check` and its own Done-when commands pass on Claude's re-run.

# WebDev/n3xu5 commit the Rust port is checked against. Bump deliberately, never mid-task.
ref_sha := "2a85790"
ref_src := env_var('HOME') / "DevOps/WebDev/n3xu5"

default:
    @just --list

# fmt · clippy · tests · licences/advisories · typos · wasm build of the shareable crates · the website sign-in module
check: fmt-check clippy test deny typos wasm web-client link-keys routes web-and-app tree scenarios steps-check media-perf canary-sign podcasts-index english-test cycle

# The weekly cycle's ledger and week records (docs/CYCLE.md)
cycle:
    cargo run -q -p n3xu5-cycle -- check

fmt-check:
    cargo fmt --all --check

clippy:
    cargo clippy --workspace --all-targets --features n3xu5-oidc-rp/http -- -D warnings

# Parity with the reference (crates/web/tests/parity.rs: status, redirects, types, non-page bodies)
# is about five of the gate's six minutes, so `test` skips it
# when every change since HEAD is somewhere that can't alter a served page. A clean tree, or any other
# change, runs everything. PARITY=1 forces it, PARITY=0 skips it; `just check-full` always runs it.
test:
    #!/usr/bin/env bash
    set -euo pipefail
    if [ ! -e reference/workers/auth/src/index.js ]; then
        if [ "${PARITY:-}" = 1 ]; then echo "test: PARITY=1 needs ./reference (just ref-sync)" >&2; exit 1; fi
        echo "test: no ./reference (the old JavaScript site, which is not public): the tests that compare with it do not run"
        exec cargo nextest run --workspace --features n3xu5-oidc-rp/http --no-tests=pass \
            -E 'not (package(n3xu5-web) & binary(parity)) and not test(the_patched_reference_email_gate_delivers_end_to_end)'
    fi
    parity="${PARITY:-}"
    if [ -z "$parity" ]; then
        changed=$( (git diff --name-only HEAD; git ls-files --others --exclude-standard) | sort -u)
        rest=$(printf '%s\n' "$changed" | grep -Ev '^(docs/|tasks/|upstream/|scripts/|deploy/|crates/member/|bins/n3xu5-app/|bins/n3x/|justfile$|[^/]*\.md$)' || true)
        if [ -n "$changed" ] && [ -z "$rest" ]; then parity=0; else parity=1; fi
    fi
    if [ "$parity" = 0 ]; then
        echo "test: page parity skipped (no change that can alter a page; PARITY=1 or just check-full runs it)"
        cargo nextest run --workspace --features n3xu5-oidc-rp/http --no-tests=pass -E 'not (package(n3xu5-web) & binary(parity))'
    else
        cargo nextest run --workspace --features n3xu5-oidc-rp/http --no-tests=pass
    fi

# The whole gate with page parity, whatever changed. Run before a deploy.
check-full:
    PARITY=1 just check

# Only what needs `reference/`, which only the laptop has; GitHub runs the rest (docs/design/BUILD-AWAY.md).
laptop:
    cargo nextest run -p n3xu5-web -E 'binary(parity) or test(the_patched_reference_email_gate_delivers_end_to_end)'
    scripts/smoke-both.sh

deny:
    cargo deny check

typos:
    typos

# Dependency-tree sizes, and no desktop-only crate in the server (docs/design/SLIM.md).
tree:
    scripts/tree-check.sh

# docs/ROUTES-RS.md lists the routes this server really registers; it must match the code.
routes:
    node scripts/routes-rust.mjs --check

# Each function of the website or the app is on a line that says what the other side does (docs/design/WEB-AND-APP.md)
web-and-app:
    node scripts/web-and-app.mjs --self-test
    node scripts/web-and-app.mjs

# The sign-in module websites copy (docs/SSO.md), against forged tokens. Its test against this
# server's real tokens is in crates/web/tests/oidc.rs.
web-client:
    node clients/web/oidc-rp.test.mjs

# The keys of files and of the links to them (docs/design/SHARING.md §4.3)
link-keys:
    node crates/web/static-pages/link-keys.test.mjs

# Simple English (docs/ENGLISH.md): warnings for the text that you changed since main. It stops nothing.
english since="origin/main":
    python3 -I scripts/english-check.py --since "$(git merge-base {{since}} HEAD)"

# The tests of that check
english-test:
    python3 -I scripts/english-check-test.py

# Nova's steps (human/steps.json): the schema plus ids, waits_on, links and no secrets
steps-check:
    node scripts/steps-check.mjs

# The stream logger, and the helper that keeps heavy work out of a film's way (docs/design/MEDIA-PERF.md)
media-perf:
    python3 -I scripts/media-perf-test.py

# The canary script, against a pretend server
canary-sign:
    scripts/canary-sign-test.sh

# The weekly index of podcasts, with a pretend network and docker
podcasts-index:
    scripts/podcasts-index-test.sh

# The steps portal on http://127.0.0.1:8787/ (human/ only, local file, unpushed steps included)
steps-serve:
    node scripts/steps-serve.mjs

# The crates native clients and the browser will share must stay wasm-buildable.
wasm:
    cargo build -p n3xu5-core -p n3xu5-api -p n3xu5-pgp -p n3xu5-client -p n3xu5-podcast --target wasm32-unknown-unknown

# Pinned read-only export of WebDev/n3xu5 → .reference/<sha>/, linked as ./reference (never deletes; new sha = new dir)
ref-sync:
    #!/usr/bin/env bash
    set -euo pipefail
    dir=".reference/{{ref_sha}}"
    if [ ! -d "$dir" ]; then
        mkdir -p "$dir"
        git -C "{{ref_src}}" archive "{{ref_sha}}" | tar -x -C "$dir"
        (cd "$dir" && find . -type f -print0 | sort -z | xargs -0 sha256sum) > ".reference/{{ref_sha}}.sha256"
        chmod -R a-w "$dir"
    fi
    ln -sfn "$dir" reference
    just ref-modules
    echo "reference -> $dir ($(git -C "{{ref_src}}" log -1 --format='%h %cs %s' {{ref_sha}}))"

# The reference's own runtime packages (openpgp.js, postal-mime), installed from the export's pinned
# lockfiles into .reference/modules-<sha>/ and linked into the export. Until 2026-11-11 these were
# symlinks into WebDev/n3xu5's node_modules, which tied the gate to that repo staying on disk.
ref-modules:
    #!/usr/bin/env bash
    set -euo pipefail
    dir=".reference/{{ref_sha}}"
    for w in auth email-gate; do
        mods=".reference/modules-{{ref_sha}}/$w"
        if [ ! -d "$mods/node_modules/openpgp" ]; then
            mkdir -p "$mods"
            cp "$dir/workers/$w/package.json" "$dir/workers/$w/package-lock.json" "$mods/"
            chmod u+w "$mods"/package*.json
            (cd "$mods" && npm ci --omit=dev --ignore-scripts --no-audit --no-fund --silent)
        fi
        link="$dir/workers/$w/node_modules"
        want="../../../modules-{{ref_sha}}/$w/node_modules"
        if [ "$(readlink "$link" 2>/dev/null)" != "$want" ]; then
            chmod u+w "$dir/workers/$w"
            ln -sfn "$want" "$link"
            chmod a-w "$dir/workers/$w"
        fi
    done
    echo "reference packages: $(ls .reference/modules-{{ref_sha}}/*/node_modules | grep -c -v '^$\|:$') installed, linked"

# JS reference server on :8787 (RS-02).
ref-serve:
    node --disable-warning=ExperimentalWarning scripts/ref-server.mjs

# n3xu5d in test mode on :8080 (in-memory, seeded; scenarios run against it like the reference).
serve-test:
    cargo run -q -p n3xu5d -- --config n3xu5d.test.toml

# The scenarios on both servers, each started on a free port and stopped after (in `check`). Without
# ./reference, on n3xu5d only.
scenarios:
    scripts/smoke-both.sh

# Parity scenarios against a running server (RS-02).
smoke base="http://127.0.0.1:8787" server="reference":
    cargo run -q -p n3x -- smoke --base {{base}} --server {{server}} scenarios/

# Parity scenarios against n3xu5d in test mode (just serve-test).
smoke-rs:
    cargo run -q -p n3x -- smoke --base http://127.0.0.1:8080 --server n3xu5d scenarios/

# Every route with hostile input, and every page against plain accessibility rules, against n3xu5d
# in test mode (just serve-test); scripts/hostile-routes.mjs says what counts as a finding.
hostile base="http://127.0.0.1:8080":
    node scripts/hostile-routes.mjs {{base}} --site n3xu5.art

# After every OpenCode run: guarded files unchanged vs HEAD, reference byte-identical to its manifest
guard:
    #!/usr/bin/env bash
    set -euo pipefail
    git rev-parse -q --verify HEAD >/dev/null || { echo "GUARD: no commit yet - needs a baseline commit first"; exit 1; }
    guarded=(Cargo.toml opencode.json AGENTS.md justfile deny.toml typos.toml rust-toolchain.toml .gitignore tasks scripts/oc-task.sh scripts/oc-run.sh scripts/oc-apply.sh scripts/gate.sh scripts/tree-check.sh scripts/canary-sign.sh scripts/canary-gpg.sh scripts/canary-note.sh deploy crates/db/migrations)
    if ! git diff --quiet HEAD -- "${guarded[@]}" || [ -n "$(git ls-files --others --exclude-standard -- "${guarded[@]}")" ]; then
        echo "GUARD FAIL: guarded files changed:"; git status --short -- "${guarded[@]}"; exit 1
    fi
    manifest="$PWD/.reference/{{ref_sha}}.sha256"
    (cd reference && sha256sum -c --quiet "$manifest") || { echo "GUARD FAIL: reference export modified"; exit 1; }
    echo "guard ok"

# The test-deployment image (docs/TEST-DEPLOY.md): n3xu5d + n3x built for Debian 12 (the VPS) in
# a rust:bookworm container, then deploy/Dockerfile around them. Needs podman.
image:
    # The pinned ArtCraft web builds (RS-70): re-fetched and checked against static/office/MANIFEST.json.
    scripts/fetch-office.sh
    just image-alone

# The image without the Craft apps, which aren't in it. GitHub runs this (.github/workflows/image.yml).
image-alone:
    podman run --rm -v "$PWD":/src -v "$HOME/.cargo/registry":/usr/local/cargo/registry -w /src -e CARGO_TARGET_DIR=/src/target/bookworm docker.io/library/rust:bookworm cargo build --release --locked -p n3xu5d -p n3x
    podman build -t n3xu5d:test --label org.opencontainers.image.source=https://github.com/n3xu5-art/n3xu5-rs --label org.opencontainers.image.revision="$(git rev-parse HEAD)" -f deploy/Dockerfile .

# The standards in logical notation: schemas, cross-references and behaviour models (spec/README.md).
spec:
    python3 scripts/spec-check.py
