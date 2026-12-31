//! The list as `packaging/repo/list.sh` and gpg make it, and each way in which a bad server or a thief could change it.

use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use n3xu5_release::{List, PIECE, Site, Trouble, Trust};

const DAY: u64 = 86_400;
const REPO: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");

fn now() -> i64 {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    d.unwrap().as_secs() as i64
}

/// A folder with keys of its own, which goes away at the end.
struct Signer(PathBuf);

impl Drop for Signer {
    fn drop(&mut self) {
        let _ = Command::new("gpgconf")
            .args(["--homedir", self.gpg().to_str().unwrap(), "--kill", "all"])
            .status();
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn out(command: &mut Command) -> String {
    let done = command.output().unwrap();
    let said = String::from_utf8_lossy(&done.stderr);
    assert!(done.status.success(), "{command:?}: {said}");
    String::from_utf8(done.stdout).unwrap()
}

impl Signer {
    /// Keys named a to d, and a version with two files: 2 pieces and a bit, and exactly 1 piece.
    fn new(name: &str) -> Signer {
        let s = Signer(std::env::temp_dir().join(format!("n3r-{}-{name}", std::process::id())));
        std::fs::create_dir_all(s.gpg()).unwrap();
        out(Command::new("chmod").arg("700").arg(s.gpg()));
        for key in ["a", "b", "c", "d"] {
            let make = ["--quick-gen-key", key, "ed25519", "cert,sign", "never"];
            out(s.run().args(make));
        }
        let files = s.0.join("app/2027.1.6");
        std::fs::create_dir_all(&files).unwrap();
        let bytes: Vec<u8> = (0..2 * PIECE + 5).map(|i| (i % 251) as u8).collect();
        std::fs::write(files.join("n3xu5-macos.dmg"), &bytes).unwrap();
        std::fs::write(
            files.join("n3xu5-windows-setup.exe"),
            &bytes[..PIECE as usize],
        )
        .unwrap();
        s
    }

    fn gpg(&self) -> PathBuf {
        self.0.join("gpg")
    }

    fn run(&self) -> Command {
        let mut gpg = Command::new("gpg");
        gpg.args(["--batch", "--quiet", "--passphrase", "", "--homedir"])
            .arg(self.gpg());
        gpg
    }

    fn public(&self, key: &str) -> String {
        out(self.run().args(["--armor", "--export", key]))
    }

    fn trust(&self, one: &str, two: &str) -> Trust {
        Trust {
            keys: [self.public(one), self.public(two)],
            ..Trust::default()
        }
    }

    /// The text of a list with these two keys in it, as `list.sh` writes it.
    fn text(&self, one: &str, two: &str) -> String {
        let keys = self.0.join(format!("keys-{one}{two}"));
        std::fs::create_dir_all(&keys).unwrap();
        std::fs::write(keys.join("1.asc"), self.public(one)).unwrap();
        std::fs::write(keys.join("2.asc"), self.public(two)).unwrap();
        // Each person has their own shell.
        out(Command::new(format!("{REPO}/packaging/repo/list.sh"))
            .env("SHELL", "/bin/sh")
            .arg(self.0.join("app/2027.1.6"))
            .arg(&keys)
            .arg((180 * DAY).to_string()))
    }

    fn sign(&self, by: &str, text: &str) -> String {
        let file = self.0.join("text");
        std::fs::write(&file, text).unwrap();
        out(self
            .run()
            .args(["--local-user", by, "--output", "-", "--clearsign"])
            .arg(file))
    }
}

/// The same list with one thing changed.
fn with(text: &str, change: impl FnOnce(&mut serde_json::Value)) -> String {
    let mut v = serde_json::from_str(text).unwrap();
    change(&mut v);
    v.to_string()
}

fn refused(trust: &Trust, signed: &str) -> Trouble {
    trust.read(signed, now()).unwrap_err()
}

#[test]
fn a_list_is_good_only_as_we_signed_it() {
    let s = Signer::new("good");
    let trust = s.trust("a", "b");
    let text = s.text("a", "b");
    let signed = s.sign("a", &text);
    let (list, kept) = trust.read(&signed, now()).unwrap();
    assert_eq!(list.version, "2027.1.6");
    let sizes: Vec<_> = list
        .files
        .iter()
        .map(|f| (f.name.as_str(), f.size, f.pieces.len()))
        .collect();
    assert_eq!(
        sizes,
        [
            ("n3xu5-macos.dmg", 2 * PIECE + 5, 3),
            ("n3xu5-windows-setup.exe", PIECE, 1)
        ]
    );
    assert_eq!(kept.number, list.number);
    // The spare signs a normal list too, when the first key is lost.
    assert!(trust.read(&s.sign("b", &text), now()).is_ok());

    // One changed letter, no signature, a different key.
    assert_eq!(
        refused(&trust, &signed.replace("2027.1.6", "2027.1.7")),
        Trouble::Signature
    );
    assert_eq!(refused(&trust, &text), Trouble::Signature);
    assert_eq!(refused(&trust, &s.sign("c", &text)), Trouble::Signature);
    // The real keys of n3xu5 are what an app has at the start, and they did not sign this.
    assert_eq!(refused(&Trust::default(), &signed), Trouble::Signature);

    // An older list than the last one. The same one again is good.
    assert!(kept.read(&signed, now()).is_ok());
    let older = with(&text, |v| v["number"] = (list.number - 1).into());
    assert_eq!(refused(&kept, &s.sign("a", &older)), Trouble::Older);
    // After its end date.
    let late = with(&text, |v| v["until"] = (now() - 1).into());
    assert_eq!(refused(&trust, &s.sign("a", &late)), Trouble::Late);
    assert_eq!(
        trust.read(&signed, now() + 181 * DAY as i64).unwrap_err(),
        Trouble::Late
    );
    assert_eq!(refused(&trust, &"x".repeat(2_000_000)), Trouble::Broken);
    // Many lines would take minutes to read.
    let start = Instant::now();
    let lines = signed.replacen("\n\n", &format!("\n\n{}", "\n".repeat(900_000)), 1);
    assert_eq!(refused(&trust, &lines), Trouble::Broken);
    assert!(start.elapsed() < Duration::from_secs(5));

    // What the app keeps: a late list, and an app with other keys in it.
    assert!(!trust.is_late(i64::MAX) && !kept.is_late(now()));
    assert!(kept.is_late(now() + 181 * DAY as i64));
    let json = serde_json::to_string(&kept).unwrap();
    assert!(json.len() < 2560, "Windows keeps no more in one place");
    assert_eq!(Trust::kept(Some(json.as_bytes())), kept);
    let other = with(&json, |v| v["built"][0] = "00".into());
    for nothing in [Some(other.as_bytes()), Some(b"x".as_slice()), None] {
        assert_eq!(Trust::kept(nothing), Trust::default());
    }
}

#[test]
fn a_list_that_makes_no_sense_is_refused_with_a_good_signature_too() {
    let s = Signer::new("sense");
    let trust = s.trust("a", "b");
    let text = s.text("a", "b");
    type Change = fn(&mut serde_json::Value);
    let changes: [(&str, Change); 11] = [
        ("a path", |v| {
            v["files"][0]["name"] = "n3xu5/../../x".into();
        }),
        ("up", |v| v["files"][0]["name"] = "n3xu5..".into()),
        ("not ours", |v| v["files"][0]["name"] = "evil.exe".into()),
        ("two with one name", |v| {
            v["files"][0] = v["files"][1].clone();
        }),
        ("too few pieces", |v| {
            v["files"][0]["pieces"].as_array_mut().unwrap().pop();
        }),
        ("empty", |v| v["files"][0]["size"] = 0.into()),
        ("too large", |v| {
            v["files"][0]["size"] = (1_u64 << 40).into();
        }),
        ("no hash", |v| v["files"][0]["sha256"] = "00".into()),
        ("a version that is a path", |v| {
            v["version"] = "../2027".into();
        }),
        ("no key", |v| v["keys"][0] = "".into()),
        ("no files", |v| v["files"] = serde_json::Value::Null),
    ];
    for (what, change) in changes {
        let signed = s.sign("a", &with(&text, change));
        assert_eq!(refused(&trust, &signed), Trouble::Broken, "{what}");
    }
}

#[test]
fn a_stolen_key_can_be_replaced_and_the_thief_gains_nothing() {
    let s = Signer::new("stolen");
    let trust = s.trust("a", "b");
    // The thief has key a: a list with a very high number, which is good until the key is replaced.
    let high = with(&s.text("a", "b"), |v| v["number"] = u64::MAX.into());
    let (_, trust) = trust.read(&s.sign("a", &high), now()).unwrap();
    assert_eq!(
        refused(&trust, &s.sign("a", &s.text("a", "b"))),
        Trouble::Older
    );
    // The thief cannot name keys.
    for (one, two) in [("a", "c"), ("c", "b"), ("c", "d"), ("b", "a")] {
        let signed = s.sign("a", &s.text(one, two));
        assert_eq!(refused(&trust, &signed), Trouble::Signature, "{one}{two}");
    }
    // The spare can, and the number starts again. `keys.sh --replace` makes b the first key and c the spare.
    let (list, new) = trust.read(&s.sign("b", &s.text("b", "c")), now()).unwrap();
    assert_eq!(new.number, list.number);
    assert_eq!(refused(&new, &s.sign("a", &high)), Trouble::Signature);
    // Nor give the spare back without the signature that makes it good: the spare must still work after that.
    let bare = |key: &str| {
        let pgp = out(s
            .run()
            .args(["--armor", "--export-options", "export-minimal"])
            .args(["--export", key]));
        out(Command::new("bash").args(["-c", "gpg --dearmor <<<\"$1\" | head -c 53 | gpg --enarmor 2>/dev/null | sed 's/ARMORED FILE/PUBLIC KEY BLOCK/'", "-", &pgp]))
    };
    let cut = with(&s.text("a", "b"), |v| {
        v["number"] = u64::MAX.into();
        v["keys"][1] = bare("b").into();
    });
    let (_, after) = trust.read(&s.sign("a", &cut), now()).unwrap();
    assert_eq!(after.keys, trust.keys);
    assert!(after.read(&s.sign("b", &s.text("b", "c")), now()).is_ok());
    // And the spare cannot name a key that is not able to sign, by a mistake of ours.
    let cut = with(&s.text("b", "c"), |v| v["keys"][1] = bare("c").into());
    assert_eq!(refused(&trust, &s.sign("b", &cut)), Trouble::Signature);
    // A spare that is the first key too would protect nobody.
    assert_eq!(
        refused(&trust, &s.sign("b", &s.text("b", "b"))),
        Trouble::Signature
    );
    // The next list with the new keys, from each of the two.
    assert!(new.read(&s.sign("b", &s.text("b", "c")), now()).is_ok());
    assert!(new.read(&s.sign("c", &s.text("b", "c")), now()).is_ok());
}

#[test]
fn only_a_newer_version_is_new() {
    let list = |version: &str| List {
        number: 1,
        until: 1,
        version: version.to_string(),
        keys: Default::default(),
        files: Vec::new(),
    };
    for (new, have, yes) in [
        ("2027.1.6", "2026.12.30", true),
        ("2027.1.13", "2027.1.6", true),
        ("2027.1.6", "2027.1.6", false),
        ("2027.1.6", "2027.1.13", false),
        ("2027.1.6", "built from source", false),
        ("2027.1.6", "", false),
    ] {
        assert_eq!(list(new).is_newer_than(have), yes, "{new} {have}");
    }
}

/// What a server answers to the piece that starts at a byte: the status, and the bytes.
type Answer = fn(&[u8], usize, usize) -> (&'static str, Vec<u8>);

/// A server for one file, which can be bad.
fn serve(file: PathBuf, answer: Answer) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let at = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let all = std::fs::read(file).unwrap();
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            let (mut asked, mut buf) = (String::new(), [0; 1024]);
            while !asked.contains("\r\n\r\n") {
                let n = stream.read(&mut buf).unwrap();
                asked.push_str(std::str::from_utf8(&buf[..n]).unwrap());
            }
            let asked = asked.to_lowercase();
            assert!(asked.starts_with("get /app/2027.1.6/n3xu5-macos.dmg "));
            let range = asked.split("bytes=").nth(1).unwrap();
            let (from, to) = range.split('\r').next().unwrap().split_once('-').unwrap();
            let (from, to) = (from.parse().unwrap(), to.parse::<usize>().unwrap() + 1);
            let (status, body) = answer(&all, from, to);
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(&body);
        }
    });
    at
}

#[test]
fn a_file_comes_whole_or_not_at_all() {
    let s = Signer::new("file");
    let (list, _) = s
        .trust("a", "b")
        .read(&s.sign("a", &s.text("a", "b")), now())
        .unwrap();
    let file = list.file("n3xu5-macos.dmg").unwrap();
    let there = s.0.join("app/2027.1.6/n3xu5-macos.dmg");
    let to = s.0.join("got.dmg");
    let get = |answer: Answer, stop: u64| {
        let site = Site::new(&serve(there.clone(), answer), |c| c).unwrap();
        let done = site.save(&list, file, &to, |bytes| bytes >= stop);
        let left: Vec<_> = std::fs::read_dir(&s.0)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.starts_with("got"))
            .collect();
        (done, left)
    };
    let none: Vec<String> = Vec::new();
    let bad: [(&str, Answer); 5] = [
        ("another byte", |all, a, b| {
            let mut piece = all[a..b].to_vec();
            piece[0] ^= 1;
            ("206 Partial Content", piece)
        }),
        ("too short", |all, a, b| {
            ("206 Partial Content", all[a..b - 1].to_vec())
        }),
        ("the first piece again", |all, _, _| {
            ("206 Partial Content", all[..PIECE as usize].to_vec())
        }),
        ("all of it", |all, _, _| ("200 OK", all.to_vec())),
        ("nothing", |_, _, _| ("404 Not Found", Vec::new())),
    ];
    for (what, answer) in bad {
        let (done, left) = get(answer, u64::MAX);
        assert!(done.is_err(), "{what}");
        assert_eq!(left, none, "{what}");
    }
    // It sends without an end, so a person must be able to stop it in the middle of a piece.
    let endless = || {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            // An answer that comes before the question is an error to the client, so wait for the question.
            let _ = stream.read(&mut [0; 1024]);
            let _ = stream.write_all(b"HTTP/1.1 206 Partial Content\r\n\r\n");
            while stream.write_all(b"x").is_ok() {
                std::thread::sleep(Duration::from_millis(20));
            }
        });
        at
    };
    let site = Site::new(&endless(), |c| c).unwrap();
    let start = Instant::now();
    let stop = |_| start.elapsed() > Duration::from_millis(300);
    assert_eq!(site.save(&list, file, &to, stop), Err(Trouble::Stopped));
    assert!(start.elapsed() < Duration::from_secs(5));
    let good: Answer = |all, a, b| ("206 Partial Content", all[a..b].to_vec());
    // A person stops it in the middle.
    let (done, left) = get(good, PIECE);
    assert_eq!((done, left), (Err(Trouble::Stopped), none));
    let (done, left) = get(good, u64::MAX);
    assert_eq!((done, left), (Ok(()), vec!["got.dmg".to_string()]));
    assert!(same(&to, &there) && file.is_at(&to));
    // A file with the same size that is not ours.
    std::fs::write(&to, vec![0; file.size as usize]).unwrap();
    assert!(!file.is_at(&to));
}

fn same(a: &Path, b: &Path) -> bool {
    std::fs::read(a).unwrap() == std::fs::read(b).unwrap()
}
