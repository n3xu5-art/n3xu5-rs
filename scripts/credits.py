#!/usr/bin/env python3
"""Regenerate crates/web/static-pages/credits-rust.html from `cargo metadata`, so the credits
page lists every Rust library in Cargo.lock. tests/hub.rs fails when it's out of date."""
import html
import json
import subprocess

meta = json.loads(subprocess.check_output(
    ["cargo", "metadata", "--format-version", "1", "--locked"]))
members = set(meta["workspace_members"])
packages = {}
for p in meta["packages"]:
    if p["id"] not in members:
        packages[p["name"]] = p
rows = []
for name in sorted(packages, key=str.lower):
    p = packages[name]
    url = p.get("repository") or f"https://crates.io/crates/{name}"
    rows.append(f'<tr><td><a href="{html.escape(url)}">{html.escape(name)}</a></td>'
                f'<td>{html.escape(p.get("license") or "see the project")}</td></tr>')
out = (f'<details><summary>{len(rows)} Rust libraries</summary>\n'
       '<table class="stack"><tr><th>library</th><th>licence</th></tr>\n'
       + "\n".join(rows) + '\n</table></details>\n')
open("crates/web/static-pages/credits-rust.html", "w").write(out)
print(len(rows), "libraries")
