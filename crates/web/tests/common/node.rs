//! The browser's half of a page, run under node.

use serde_json::Value;

use super::ROOT;

/// Run `script` with one of n3xu5's own modules, as served, as `t`, `args` as `a`, and `mine` the
/// OpenPGP private key in `a.mine`, in time zone `tz`. What it returns.
#[allow(dead_code)]
pub fn browser(module: &str, script: &str, args: &Value, tz: &str) -> Value {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "n3xu5-node-{}-{}",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    for from in [
        &format!("crates/web/static-pages/{module}"),
        "crates/web/static-pages/podcast-lists.mjs",
        "crates/web/static-pages/podcast-player.mjs",
        "static/js/udk.mjs",
        "static/vendor/openpgp.min.mjs",
        "static/vendor/argon2id.min.mjs",
        "static/vendor/eff-wordlist.mjs",
    ] {
        let text = std::fs::read_to_string(format!("{ROOT}/{from}")).unwrap();
        let name = from.rsplit('/').next().unwrap();
        std::fs::write(dir.join(name), text.replace("from '/", "from './")).unwrap();
    }
    // What each browser has, and Node 18 does not. Ubuntu 24.04 has Node 18.
    std::fs::write(
        dir.join("browser.mjs"),
        "import { webcrypto } from 'node:crypto';
         globalThis.crypto ??= webcrypto;
         Array.prototype.toSpliced ??= function (...how) {
           const copy = [...this];
           copy.splice(...how);
           return copy;
         };",
    )
    .unwrap();
    let words = n3xu5_core::words::module() + include_str!("../../static-pages/shared.mjs");
    std::fs::write(dir.join("words.mjs"), words).unwrap();
    let run = dir.join("run.mjs");
    std::fs::write(
        &run,
        format!(
            "import './browser.mjs';
             import * as t from './{module}';
             import {{ readPrivateKey }} from './openpgp.min.mjs';
             const a = JSON.parse(process.argv[2]);
             const mine = a.mine && await readPrivateKey({{ armoredKey: a.mine }});
             const out = await (async () => {{ {script} }})();
             process.stdout.write(JSON.stringify(out));"
        ),
    )
    .unwrap();
    let out = std::process::Command::new("node")
        .arg(&run)
        .arg(args.to_string())
        .env("TZ", tz)
        .output()
        .expect("node");
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}
