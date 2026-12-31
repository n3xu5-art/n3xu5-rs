//! A member's day against a real server: every call that the window makes, made as it makes them.

#[path = "../examples/playground/server.rs"]
mod server;

use std::io::{Read as _, Write as _};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use jiff::tz::TimeZone;
use n3xu5_member::{
    Calendar, Endpoints, Event, Gone, Item, Keep, Kept, MailAct, MailFolder, Member, MemberError,
    Onto, Progress, SignIn, Synced, Unlocked, address_of, name_of,
};

/// Do in the "browser" what a member does there, up to the page that sends them back.
fn sign_in(eps: &Endpoints, keep: &Keep) -> Member {
    let sign_in = SignIn::start(eps, keep.clone()).unwrap();
    let url = sign_in.url().to_string();
    let idp = eps.idp.clone();
    let browser = std::thread::spawn(move || {
        let http = reqwest::blocking::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let form = [("handle", server::HANDLE), ("password", server::PASSWORD)];
        let login = http
            .post(format!("{idp}/login"))
            .form(&form)
            .send()
            .unwrap();
        let cookies: Vec<String> = login
            .headers()
            .get_all("set-cookie")
            .iter()
            .map(|c| c.to_str().unwrap().split(';').next().unwrap().to_string())
            .collect();
        let page = http.get(&url).header("cookie", cookies.join("; "));
        let back = page.send().unwrap().headers()["location"]
            .to_str()
            .unwrap()
            .to_string();
        assert!(http.get(back).send().unwrap().status().is_success());
    });
    let member = sign_in.finish().unwrap();
    browser.join().unwrap();
    member
}

#[test]
fn a_day_of_mail_files_and_calendar() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (port, _, state) = runtime.block_on(server::serve(0, true)).unwrap();
    let eps = Endpoints::new(
        &format!("http://127.0.0.2:{port}"),
        &format!("http://127.0.0.1:{port}"),
    );
    let home = std::env::temp_dir().join(format!("n3xu5-daily-{}", std::process::id()));
    let keep = Keep::in_folder(&eps.site, home.clone());
    let member = sign_in(&eps, &keep);
    let shut = member.unlock("not it").map(drop);
    assert!(matches!(shut, Err(MemberError::WrongPassword)), "{shut:?}");
    let me = member.unlock(server::PASSWORD).unwrap();

    let chosen = || me.member().settings().unwrap().unwrap();
    assert!(chosen().clock_24h && chosen().theme.is_empty());
    runtime.block_on(async {
        let sql = "UPDATE users SET clock_24h = 0, week_start = 6, theme = 'light', time_zone = 'Asia/Tokyo' WHERE id = ?";
        let set = sqlx::query(sql).bind(me.member().id());
        set.execute(&state.db().await).await.unwrap();
    });
    let now = chosen();
    assert!(!now.clock_24h && now.week_start == 6 && now.theme == "light");
    assert_eq!(now.time_zone, "Asia/Tokyo");

    mail(&me);
    let sent = state.0.mailer.outbox();
    let with = &sent.last().unwrap().attachments;
    assert_eq!(with[0].filename, "two words.txt");
    assert_eq!(with[0].bytes, b"plain\r\n--words");
    files(&me);
    shared_files(&me, &home);
    // Somebody leaves while the folder is open: what is new gets the new key, or it does not go.
    let run = |sql: &'static str| {
        runtime.block_on(async {
            sqlx::query(sql).execute(&state.db().await).await.unwrap();
        });
    };
    let open = me.share(me.shares().unwrap()[0].id).unwrap();
    run(
        "INSERT INTO group_keys (group_id, version, user_id, wrapped)
         SELECT group_id, 3, user_id, wrapped FROM group_keys WHERE version = 2",
    );
    run("UPDATE groups SET key_version = 3 WHERE kind = 'shared'");
    let made = open.new_folder("Autumn", None).unwrap();
    let folders = open.drive().unwrap().folders;
    let autumn = folders.iter().find(|f| f.id == made).unwrap();
    assert_eq!(autumn.name.as_deref(), Some("Autumn"));
    run("DELETE FROM group_keys WHERE version = 3");
    let no = open.new_folder("Winter", None).unwrap_err().to_string();
    assert!(no.contains("newest key"), "{no}");
    let large = home.join("large.bin");
    let file = std::fs::File::create(&large).unwrap();
    file.set_len(n3xu5_member::WHOLE + 1).unwrap();
    let no = open.send_path(&large, None, &Arc::default()).unwrap_err();
    assert!(no.to_string().contains("96 MB"), "{no}");
    // Out of the folder: nothing of it shows, whatever the window still has.
    let choir = me.shares().unwrap().remove(0).id;
    let old = me.share(choir).unwrap();
    assert!(old.delete().is_err(), "only its owner can delete it");
    old.leave().unwrap();
    assert!(old.drive().is_err());
    assert!(me.shares().unwrap().is_empty() && me.share(choir).is_err());
    runtime.block_on(async {
        let db = state.db().await;
        people(&me, &db).await;
    });
    calendar(&me);
    // A calendar of others: one that she may add to, and one that she may only read.
    assert!(me.calendars().unwrap().is_empty());
    runtime.block_on(async {
        let db = state.db().await;
        for (id, role) in [("band", "write"), ("town", "read")] {
            let make = "INSERT INTO projects (id, name) VALUES (?1, 'The ' || ?1)";
            sqlx::query(make).bind(id).execute(&db).await.unwrap();
            let share = "INSERT INTO shares (object_kind, object_id, grantee, grantee_id, role) VALUES ('calendar', ?, 'person', ?, ?)";
            let share = sqlx::query(share).bind(id).bind(me.member().id()).bind(role);
            share.execute(&db).await.unwrap();
        }
    });
    let band = ("band".to_string(), "The band".to_string());
    assert_eq!(me.calendars().unwrap(), [band]);
    let mut gig = Event::default();
    gig.title = "Gig".to_string();
    gig.starts_at = jiff::Timestamp::now().as_second() + 60;
    let on = |id: &str| me.save_event(None, &gig, &Onto::Shared(id.to_string()));
    on("band").unwrap();
    assert!(on("town").is_err());
    let all = today(&me).happenings;
    let gigs: Vec<_> = all.iter().filter(|h| h.event.title == "Gig").collect();
    assert_eq!((gigs.len(), gigs[0].calendar.as_str()), (1, "band"));
    assert!(!today(&me).sealed);
    runtime.block_on(async {
        let sql = "INSERT INTO sealed_calendars (user_id) VALUES (?)";
        let on = sqlx::query(sql).bind(me.member().id());
        on.execute(&state.db().await).await.unwrap();
    });
    assert!(today(&me).sealed && today(&me).not_sealed_yet > 0);
    calendar(&me);

    // The next start opens with nothing typed; after a sign-out it does not.
    let again = Member::load(&eps, keep.clone()).unwrap().unwrap();
    assert_eq!(again.id(), me.member().id());
    let again = again.remembered().unwrap().expect("still open");
    member.sign_out().unwrap();
    assert!(Member::load(&eps, keep).unwrap().is_none());
    assert!(matches!(
        again.letters(MailFolder::Inbox, None),
        Err(MemberError::SignedOut)
    ));
    std::fs::remove_dir_all(home).unwrap();
}

fn mail(me: &Unlocked) {
    let letters = me.letters(MailFolder::Inbox, None).unwrap();
    let first = &letters[0];
    assert_eq!(name_of(&first.from), "Rosa");
    assert_eq!(
        (first.subject.as_str(), first.read),
        ("Dinner on Friday?", false)
    );
    let times: Vec<i64> = letters.iter().map(|l| l.received_at).collect();
    assert!(times.is_sorted_by(|a, b| a >= b), "the newest is first");
    let opened = me.letter(first.id).unwrap();
    assert!(opened.body.contains("noodle"), "{}", opened.body);
    assert_eq!(address_of(&opened.from), "rosa@example.net");
    assert!(me.attachments(first.id).unwrap().is_empty());

    let ids = [first.id];
    let now = || {
        me.letters(MailFolder::Inbox, None)
            .unwrap()
            .into_iter()
            .find(|l| l.id == ids[0])
    };
    for (act, read) in [
        (MailAct::Read, Some(true)),
        (MailAct::Unread, Some(false)),
        (MailAct::Trash, None),
        (MailAct::Restore, Some(false)),
    ] {
        me.mark(&ids, act).unwrap();
        assert_eq!(now().map(|l| l.read), read, "{act:?}");
    }

    // The page after a letter begins with the next one.
    let rest = me.letters(MailFolder::Inbox, Some(first.id)).unwrap();
    assert_eq!(rest, letters[1..]);
    assert!(me.letters(MailFolder::Trash, None).unwrap().is_empty());
    me.mark(&ids, MailAct::Trash).unwrap();
    let trash = me.letters(MailFolder::Trash, None).unwrap();
    assert_eq!(trash.len(), 1);
    assert_eq!(trash[0].subject, first.subject);
    me.mark(&ids, MailAct::Restore).unwrap();

    let to = "rosa@example.net";
    let with = std::env::temp_dir().join(format!("n3xu5-with-{}", std::process::id()));
    std::fs::create_dir_all(&with).unwrap();
    let with = with.join("two words.txt");
    std::fs::write(&with, "plain\r\n--words").unwrap();
    assert!(!me.member().can_encrypt(to).unwrap());
    assert!(
        !me.member()
            .send_mail(to, "Yes", "At seven.", true, std::slice::from_ref(&with))
            .unwrap()
            .encrypted
    );
    let own = format!("{}@example.test", server::HANDLE);
    assert!(me.member().can_encrypt(&own).unwrap());
    assert!(me.member().can_encrypt("not an address").is_err());
}

/// To share makes keys for others: they open what they should, and nothing after they are out.
async fn people(me: &Unlocked, db: &sqlx::SqlitePool) {
    let mut others = Vec::new();
    let handles: Vec<(i64, String)> =
        sqlx::query_as("SELECT id, handle FROM users WHERE id != ? ORDER BY id LIMIT 2")
            .bind(me.member().id())
            .fetch_all(db)
            .await
            .unwrap();
    for (id, handle) in handles {
        let (secret, public) = server::keypair().unwrap();
        let set = sqlx::query("UPDATE users SET data_pubkey = ? WHERE id = ?");
        set.bind(&public).bind(id).execute(db).await.unwrap();
        let secret = n3xu5_pgp::SecretCert::from_armored(&secret).unwrap();
        others.push((id, handle, secret));
    }
    // The key of a folder with this version, as one of them opens it.
    let key = async |who: usize, group: i64, version: i64| -> Option<[u8; 32]> {
        let sql =
            "SELECT wrapped FROM group_keys WHERE group_id = ? AND version = ? AND user_id = ?";
        let locked: Option<String> = sqlx::query_scalar(sql)
            .bind(group)
            .bind(version)
            .bind(others[who].0)
            .fetch_optional(db)
            .await
            .unwrap();
        let raw = n3xu5_pgp::decrypt_binary(locked?.as_bytes(), &others[who].2, "").unwrap();
        Some(raw.try_into().unwrap())
    };
    let name_of = async |group: i64| -> Vec<u8> {
        let sql = "SELECT name_ct FROM groups WHERE id = ?";
        let sealed: String = sqlx::query_scalar(sql)
            .bind(group)
            .fetch_one(db)
            .await
            .unwrap();
        URL_SAFE_NO_PAD.decode(sealed).unwrap()
    };
    let opens =
        |k: &[u8; 32], sealed: &[u8]| n3xu5_client::open_blob(k, sealed).ok().map(|b| b.to_vec());
    let handles = |all: &[usize]| all.iter().map(|i| others[*i].1.clone()).collect::<Vec<_>>();

    let (first, second) = tokio::task::block_in_place(|| {
        let both = me.find_people(&handles(&[0, 1])).unwrap();
        for (found, (id, handle, secret)) in both.iter().zip(&others) {
            assert_eq!((found.id, &found.handle), (*id, handle));
            assert_eq!(found.fingerprint, Some(secret.public().fingerprint()));
        }
        for wrong in ["nobody-has-this", "a&handle=b", "../me", "é"] {
            let no = me.find_people(&[wrong.to_string()]).unwrap_err();
            assert!(no.to_string().contains(wrong), "{no}");
        }
        (both[0].clone(), both[1].clone())
    });

    let progress = Arc::new(Progress::default());
    let (tour, group) = tokio::task::block_in_place(|| {
        let tour = me.new_folder("Tour", None).unwrap();
        let inside = me.new_folder("Papers", Some(tour)).unwrap();
        me.upload("van.txt", b"blue", Some(inside), &progress)
            .unwrap();
        let gone = me.upload("old.txt", b"x", Some(tour), &progress).unwrap();
        me.trash(Item::File(gone)).unwrap();
        let item = Item::Folder(tour);
        let before = me.drive().unwrap();

        // It stops, and nothing changed: alone, two times the same person, or on her word.
        let stopped = Arc::new(Progress::default());
        stopped.stop();
        let twice = [first.clone(), first.clone()];
        let one = std::slice::from_ref(&first);
        for (people, progress) in [(&[][..], &progress), (&twice, &progress), (one, &stopped)] {
            assert!(me.share_item(item, people, progress).is_err());
            assert!(me.shares().unwrap().is_empty());
            assert_eq!(me.drive().unwrap(), before);
        }

        let done = me.share_item(item, one, &progress).unwrap();
        assert!(done.trashed);
        let mine = me.drive().unwrap();
        assert!(mine.folders.iter().any(|f| f.id == tour && f.trashed));
        (item, done.id)
    });
    let shares = tokio::task::block_in_place(|| {
        let shares = me.shares().unwrap();
        let shared = me.share(group).unwrap();
        let there = shared.drive().unwrap();
        assert_eq!(there.folders.len(), 1);
        let file = &there.files[0];
        assert_eq!(
            (there.files.len(), file.name.as_deref()),
            (1, Some("van.txt"))
        );
        assert_eq!(file.folder, Some(there.folders[0].id));
        let dir = std::env::temp_dir().join(format!("n3xu5-tour-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let at = shared.save_into(file, &dir, &progress).unwrap();
        assert_eq!(std::fs::read(at).unwrap(), b"blue");
        std::fs::remove_dir_all(dir).unwrap();
        me.restore(tour).unwrap();
        shares
    });
    assert_eq!((shares.len(), shares[0].name.as_deref()), (1, Some("Tour")));
    assert!(shares[0].owner);
    let old = key(0, group, 1).await.unwrap();
    assert_eq!(opens(&old, &name_of(group).await).unwrap(), b"Tour");
    assert!(key(1, group, 1).await.is_none());

    // Somebody comes in, and somebody goes out.
    tokio::task::block_in_place(|| {
        let shared = me.share(group).unwrap();
        let before = shared.people().unwrap();
        assert_eq!(before.len(), 2);
        assert!(before.iter().all(|p| p.fingerprint.is_some()));
        shared.add(&second).unwrap();
        assert!(shared.add(&second).is_err());
        // The list that she saw does not have the second one: no new key for people not seen.
        let no = shared.remove(first.id, &before).unwrap_err().to_string();
        assert!(no.contains("different now"), "{no}");
        assert_eq!(shared.people().unwrap().len(), 3);
        shared.remove(first.id, &shared.people().unwrap()).unwrap();
        me.share(group).unwrap().call_it("Tour 2").unwrap();
    });
    assert!(key(0, group, 1).await.is_none() && key(0, group, 2).await.is_none());
    let new = key(1, group, 2).await.unwrap();
    assert_eq!(opens(&new, &name_of(group).await).unwrap(), b"Tour 2");
    assert_eq!(opens(&old, &name_of(group).await), None);
    assert_eq!(
        key(1, group, 1).await,
        Some(old),
        "what was there stays readable"
    );
    tokio::task::block_in_place(|| {
        let shared = me.share(group).unwrap();
        assert!(shared.leave().is_err(), "its owner deletes it");
        shared.delete().unwrap();
        assert!(me.shares().unwrap().is_empty());
    });
}

fn shared_files(me: &Unlocked, dir: &std::path::Path) {
    let shares = me.shares().unwrap();
    assert_eq!(shares.len(), 1);
    assert_eq!(
        (shares[0].name.as_deref(), shares[0].owner),
        (Some("The choir"), false)
    );
    // The names and the files open with the key of their own time.
    let choir = me.share(shares[0].id).unwrap();
    let drive = choir.drive().unwrap();
    assert_eq!(drive.folders[0].name.as_deref(), Some("Spring"));
    let names: Vec<_> = drive
        .files
        .iter()
        .map(|f| f.name.as_deref().unwrap())
        .collect();
    assert_eq!(names, ["Songs.txt", "Dates.txt"]);
    assert_eq!(drive.files[1].folder, Some(drive.folders[0].id));
    let progress = Arc::new(Progress::default());
    for f in &drive.files {
        let at = choir.save_into(f, dir, &progress).unwrap();
        let text = std::fs::read_to_string(&at).unwrap();
        assert_eq!(
            text,
            format!("{} of the choir\n", f.name.as_deref().unwrap())
        );
        assert_eq!(f.size, text.len() as i64);
    }
    assert!(me.share(shares[0].id + 1).is_err());

    // What she adds has the newest key, and everyone in the folder can open it.
    let house = dir.join("house");
    std::fs::create_dir_all(house.join("inside")).unwrap();
    std::fs::write(house.join("inside/Hall.txt"), "row 5").unwrap();
    let going = choir.make_folders(&house, None).unwrap();
    assert_eq!((going.files.len(), going.left), (1, 0));
    let again = choir.make_folders(&house, None).unwrap();
    assert_eq!(again.files, going.files, "the folders are there already");
    let (path, inside) = &going.files[0];
    let hall = Item::File(choir.send_path(path, *inside, &progress).unwrap());
    assert_eq!(progress.so_far().0, progress.so_far().1);
    let find = |item: Item| {
        let drive = me.share(shares[0].id).unwrap().drive().unwrap();
        drive.files.into_iter().find(|f| f.item() == item)
    };
    let file = find(hall).unwrap();
    assert_eq!(
        (file.name.as_deref(), file.folder),
        (Some("Hall.txt"), *inside)
    );
    let at = choir.save_into(&file, dir, &progress).unwrap();
    assert_eq!(std::fs::read_to_string(at).unwrap(), "row 5");
    choir.rename(hall, "Hall 2.txt").unwrap();
    choir.move_to(hall, None).unwrap();
    let file = find(hall).unwrap();
    assert_eq!(
        (file.name.as_deref(), file.folder),
        (Some("Hall 2.txt"), None)
    );
    choir.trash(hall).unwrap();
    assert!(find(hall).unwrap().trashed);
    choir.restore(hall).unwrap();
    assert!(!find(hall).unwrap().trashed);
    // Forever: her own file, but not a file or a folder of somebody else.
    choir.trash(hall).unwrap();
    choir.purge(hall).unwrap();
    assert!(find(hall).is_none());
    for (item, whose) in [
        (drive.files[0].item(), "the person who uploaded"),
        (Item::Folder(drive.folders[0].id), "Only the owner"),
    ] {
        choir.trash(item).unwrap();
        let no = choir.purge(item).unwrap_err().to_string();
        assert!(no.contains(whose), "{no}");
        choir.restore(item).unwrap();
    }
    // Her own files do not have them.
    assert!(
        me.drive()
            .unwrap()
            .files
            .iter()
            .all(|f| f.name.as_deref() != Some("Songs.txt"))
    );
}

fn files(me: &Unlocked) {
    let find = |name: &str| {
        let drive = me.drive().unwrap();
        let folder = drive
            .folders
            .iter()
            .find(|f| f.name.as_deref() == Some(name));
        let folder = folder.map(|f| (Item::Folder(f.id), f.parent, f.trashed));
        let file = drive.files.iter().find(|f| f.name.as_deref() == Some(name));
        folder.or(file.map(|f| (Item::File(f.id), f.folder, f.trashed)))
    };
    let before = me.drive().unwrap();
    assert!(before.used > 0 && before.quota > before.used);

    // More than one piece, so that the count of what went is worth something.
    let body: Vec<u8> = (0..700_000u32).map(|i| (i % 251) as u8).collect();
    let year = me.new_folder("2027 – août", None).unwrap();
    let up = Arc::new(Progress::default());
    me.upload("plan.bin", &body, Some(year), &up).unwrap();
    let (sent, whole) = up.so_far();
    assert!(sent == whole && whole > body.len() as u64);
    let (item, folder, _) = find("plan.bin").unwrap();
    assert_eq!(folder, Some(year));
    let Item::File(id) = item else { panic!() };
    let down = Arc::new(Progress::default());
    assert!(
        me.download(id, &down).unwrap() == body,
        "the same bytes come back"
    );
    assert_eq!(down.so_far().0, whole);

    let stopped = Arc::new(Progress::default());
    stopped.stop();
    assert!(me.upload("no.bin", &body, None, &stopped).is_err());
    assert!(me.download(id, &stopped).is_err());
    assert!(find("no.bin").is_none(), "a stopped upload leaves nothing");

    me.rename(item, "the plan.bin").unwrap();
    me.rename(Item::Folder(year), "2027").unwrap();
    me.move_to(item, None).unwrap();
    assert_eq!(find("the plan.bin"), Some((item, None, false)));
    me.move_to(item, Some(year)).unwrap();
    // A folder takes what is in it along, there and back.
    me.trash(Item::Folder(year)).unwrap();
    assert_eq!(find("the plan.bin"), Some((item, Some(year), true)));
    me.restore(Item::Folder(year)).unwrap();
    assert_eq!(find("the plan.bin"), Some((item, Some(year), false)));
    me.trash(item).unwrap();
    me.restore(item).unwrap();
    assert_eq!(find("2027"), Some((Item::Folder(year), None, false)));

    // A folder of this computer: what is there already is used again.
    let here = std::env::temp_dir().join(format!("n3xu5-folder-{}", std::process::id()));
    let photos = here.join("photos");
    std::fs::create_dir_all(photos.join("june").join("empty")).unwrap();
    std::fs::write(photos.join("a.txt"), "a").unwrap();
    std::fs::write(photos.join("june").join("b.txt"), "b").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc/passwd", photos.join("a link")).unwrap();
    let going = me.make_folders(&photos, None).unwrap();
    assert_eq!(going.left, usize::from(cfg!(unix)));
    let (Item::Folder(top), None, false) = find("photos").unwrap() else {
        panic!()
    };
    let (Item::Folder(june), Some(in_top), false) = find("june").unwrap() else {
        panic!()
    };
    assert_eq!(in_top, top);
    assert_eq!(find("empty").unwrap().1, Some(june));
    let mut files = going.files.clone();
    files.sort();
    assert_eq!(
        files,
        [
            (photos.join("a.txt"), Some(top)),
            (photos.join("june").join("b.txt"), Some(june)),
        ]
    );
    let folders = me.drive().unwrap().folders.len();
    assert_eq!(me.make_folders(&photos, None).unwrap(), going);
    assert_eq!(me.drive().unwrap().folders.len(), folders);
    assert!(me.make_folders(&here.join("not there"), None).is_err());
    std::fs::remove_dir_all(&here).unwrap();

    // What is not in the trash can't go forever; what is goes with everything in it.
    let _ = me.purge(item);
    assert!(me.purge(Item::Folder(year)).is_err());
    assert_eq!(find("the plan.bin"), Some((item, Some(year), false)));
    me.trash(item).unwrap();
    me.purge(item).unwrap();
    assert_eq!(find("the plan.bin"), None);
    me.trash(Item::Folder(year)).unwrap();
    me.empty_trash().unwrap();
    assert_eq!(find("2027"), None);
    assert!(!me.drive().unwrap().files.iter().any(|f| f.trashed));
}

/// A connection to `port` that breaks after each of `breaks` more bytes went up. It's slow enough
/// to stop something on its way, on the fastest machine too.
fn bad_line(port: u16, breaks: Arc<Mutex<Vec<usize>>>) -> u16 {
    fn pump(mut from: TcpStream, mut to: TcpStream, breaks: &Mutex<Vec<usize>>) {
        let mut buf = [0; 4096];
        while let Ok(n @ 1..) = from.read(&mut buf) {
            let broken = {
                let mut breaks = breaks.lock().unwrap();
                if let Some(left) = breaks.last_mut() {
                    *left = left.saturating_sub(n);
                }
                breaks.pop_if(|left| *left == 0).is_some()
            };
            std::thread::sleep(Duration::from_micros(200));
            if broken || to.write_all(&buf[..n]).is_err() {
                break;
            }
        }
        let _ = from.shutdown(Shutdown::Both);
        let _ = to.shutdown(Shutdown::Both);
    }
    let listener = TcpListener::bind("127.0.0.2:0").unwrap();
    let here = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for up in listener.incoming().map_while(Result::ok) {
            let down = TcpStream::connect(("127.0.0.2", port)).unwrap();
            let (from, to) = (down.try_clone().unwrap(), up.try_clone().unwrap());
            std::thread::spawn(move || pump(from, to, &Mutex::default()));
            let breaks = breaks.clone();
            std::thread::spawn(move || pump(up, down, &breaks));
        }
    });
    here
}

#[test]
fn a_large_file_goes_in_parts_over_a_bad_line() {
    const PART: u64 = 100_000;
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (port, _, state) = runtime.block_on(server::serve(0, true)).unwrap();
    let breaks = Arc::new(Mutex::new(Vec::new()));
    let line = bad_line(port, breaks.clone());
    let eps = Endpoints::new(
        &format!("http://127.0.0.2:{line}"),
        &format!("http://127.0.0.1:{port}"),
    );
    let home = std::env::temp_dir().join(format!("n3xu5-parts-{}", std::process::id()));
    std::fs::create_dir_all(&home).unwrap();
    let member = sign_in(&eps, &Keep::in_folder(&eps.site, home.join("keep")));
    let me = member.unlock(server::PASSWORD).unwrap();

    let body: Vec<u8> = (0..262_500u32).flat_map(u32::to_le_bytes).collect();
    let film = home.join("film.mkv");
    std::fs::write(&film, &body).unwrap();
    let find = || {
        let drive = me.drive().unwrap();
        let mut films = drive.files.into_iter();
        let film = films.find(|f| f.name.as_deref() == Some("film.mkv") && !f.trashed);
        assert!(
            drive
                .folders
                .iter()
                .all(|f| f.name.as_deref() != Some("film.mkv"))
        );
        film
    };

    // The member stops it, then starts it again: what is there does not go again.
    let up = Arc::new(Progress::default());
    let watch = up.clone();
    let stopper = std::thread::spawn(move || {
        while watch.so_far().0 < 3 * PART {
            std::thread::sleep(Duration::from_millis(1));
        }
        watch.stop();
    });
    let said = me.upload_in_parts(&film, None, &up, PART).unwrap_err();
    assert_eq!(said.to_string(), "You stopped it.");
    stopper.join().unwrap();
    let half = find().expect("a part of it is there");
    assert!(!half.parts.as_ref().unwrap().finished());
    assert!((1..body.len() as i64).contains(&half.size), "{}", half.size);
    let said = me.save_into(&half, &home, &up).unwrap_err().to_string();
    assert!(said.contains("not finished"), "{said}");

    // Then the connection breaks two times, in a part and in the list after them.
    let left = body.len() - half.size as usize;
    *breaks.lock().unwrap() = vec![250_000.min(left / 2), 150_000.min(left / 4)];
    let used = me.drive().unwrap().used;
    let up = Arc::new(Progress::default());
    me.upload_in_parts(&film, None, &up, PART).unwrap();
    assert!(breaks.lock().unwrap().is_empty(), "the line broke");
    assert_eq!(up.so_far(), (body.len() as u64, body.len() as u64));
    let whole = find().unwrap();
    assert_eq!((whole.id, whole.size), (half.id, body.len() as i64));
    assert!(whole.parts.as_ref().unwrap().finished());
    let sent = me.drive().unwrap().used - used;
    assert!(
        (left as i64..left as i64 + 3000).contains(&sent),
        "only the missing parts went: {sent} for {left}"
    );

    // Down again, with a stop between; a second copy goes beside the first.
    let down = Arc::new(Progress::default());
    let watch = down.clone();
    let stopper = std::thread::spawn(move || {
        while watch.so_far().0 < 3 * PART {
            std::thread::sleep(Duration::from_micros(100));
        }
        watch.stop();
    });
    let to = home.join("saved");
    std::fs::create_dir_all(&to).unwrap();
    let first = me.save_into(&whole, &to, &down);
    stopper.join().unwrap();
    assert!(first.is_err());
    let names = |dir: &std::path::Path| -> Vec<String> {
        let all = std::fs::read_dir(dir).unwrap();
        let mut all: Vec<_> = all
            .map(|f| f.unwrap().file_name().into_string().unwrap())
            .collect();
        all.sort();
        all
    };
    assert!(names(&to)[0].ends_with(".unfinished"), "{:?}", names(&to));
    for expected in ["film.mkv", "film (1).mkv"] {
        let saved = me.save_into(&whole, &to, &Default::default()).unwrap();
        assert_eq!(saved, to.join(expected));
        assert!(std::fs::read(saved).unwrap() == body, "the same bytes");
    }
    assert_eq!(names(&to), ["film (1).mkv", "film.mkv"]);

    // The member renames it, moves it, and puts it in the trash, as one file.
    let item = whole.item();
    let place = me.new_folder("films", None).unwrap();
    me.move_to(item, Some(place)).unwrap();
    assert_eq!(find().unwrap().folder, Some(place));
    // What somebody put beside the parts stays when the file goes.
    let Item::Folder(inside) = item else { panic!() };
    me.upload("note.txt", b"x", Some(inside), &Default::default())
        .unwrap();
    me.trash(item).unwrap();
    assert!(find().is_none());
    let drive = me.drive().unwrap();
    let note = drive
        .files
        .iter()
        .find(|f| f.name.as_deref() == Some("note.txt"));
    assert_eq!(
        note.map(|f| (f.folder, f.trashed)),
        Some((Some(place), false))
    );
    me.restore(item).unwrap();
    assert!(find().unwrap().parts.unwrap().finished());
    me.trash(item).unwrap();

    // Two computers send different files with one name at the same time. Whatever is finished
    // opens, and who was too late hears it.
    let other = home.join("other");
    std::fs::create_dir_all(&other).unwrap();
    let other = other.join("film.mkv");
    let short = &body[7..150_007];
    std::fs::write(&other, short).unwrap();
    let long = Arc::new(Progress::default());
    let sent = std::thread::scope(|s| {
        let first = s.spawn(|| me.upload_in_parts(&film, None, &long, PART));
        while long.so_far().0 < PART {
            std::thread::sleep(Duration::from_micros(100));
        }
        let second = me.upload_in_parts(&other, None, &Default::default(), PART);
        [first.join().unwrap(), second]
    });
    let to = home.join("both");
    std::fs::create_dir_all(&to).unwrap();
    let films = me.drive().unwrap().files;
    let films = films
        .iter()
        .filter(|f| f.name.as_deref() == Some("film.mkv"));
    let films: Vec<_> = films.filter(|f| !f.trashed).collect();
    let ended = films
        .iter()
        .filter(|f| f.parts.as_ref().unwrap().finished());
    let ended: Vec<_> = ended.collect();
    assert_eq!(
        ended.len(),
        sent.iter().filter(|r| r.is_ok()).count(),
        "{sent:?}"
    );
    assert!(!ended.is_empty());
    for f in ended {
        let saved = me.save_into(f, &to, &Default::default()).unwrap();
        let saved = std::fs::read(saved).unwrap();
        assert!(saved == body || saved == short);
        me.trash(f.item()).unwrap();
    }

    // The server can't give a part of a file as the file.
    let item = me
        .upload_in_parts(&film, None, &Default::default(), PART)
        .unwrap();
    runtime.block_on(async {
        let sql = "UPDATE user_files SET folder_id = NULL,
                     name_ct = (SELECT name_ct FROM drive_folders WHERE id = ?1)
                   WHERE id = (SELECT MIN(id) FROM user_files WHERE folder_id = ?1)";
        let lie = sqlx::query(sql).bind(item);
        lie.execute(&state.db().await).await.unwrap();
    });
    let lie = me.drive().unwrap().files;
    let lie = lie
        .iter()
        .find(|f| f.name.as_deref() == Some("film.mkv") && f.parts.is_none());
    assert!(
        me.save_into(lie.unwrap(), &to, &Default::default())
            .is_err()
    );
    std::fs::remove_dir_all(home).unwrap();
}

fn today(me: &Unlocked) -> Calendar {
    let now = jiff::Timestamp::now().as_second();
    me.calendar(now, now + 86_400, &TimeZone::UTC).unwrap()
}

fn calendar(me: &Unlocked) {
    let zone = TimeZone::get("America/New_York").unwrap();
    let now = jiff::Timestamp::now().as_second();
    let (from, to) = (now, now + 40 * 86_400);
    let look = || me.calendar(from, to, &zone).unwrap();
    let sealed = look().sealed;
    let of = |title: &str| -> Vec<_> {
        let all = look().happenings.into_iter();
        all.filter(|h| h.event.title == title).collect()
    };
    let mut event = Event::default();
    event.title = "Choir".to_string();
    event.place = "The hall".to_string();
    (event.starts_at, event.ends_at) = (now + 3600, Some(now + 7200));
    event.repeats = "weekly".to_string();
    let onto = if sealed { Onto::Sealed } else { Onto::Own };
    me.save_event(None, &event, &onto).unwrap();
    let on = of("Choir");
    assert_eq!(on.len(), 6, "every week of the forty days");
    let e = &on[0].event;
    assert_eq!((&e.place, &e.repeats), (&event.place, &event.repeats));
    assert_eq!((e.starts_at, e.ends_at), (event.starts_at, event.ends_at));
    let kept = on[0].kept;
    assert!(matches!(kept, Kept::Sealed(_)) == sealed);

    event.title = "Band".to_string();
    event.repeats = String::new();
    me.save_event(Some(kept), &event, &onto).unwrap();
    assert!(of("Choir").is_empty());
    let on = of("Band");
    assert_eq!((on.len(), on[0].kept), (1, kept));
    me.delete_event(kept).unwrap();
    assert!(of("Band").is_empty());
}

/// One of the member's computers: a folder that syncs.
struct Computer<'a> {
    me: &'a Unlocked,
    root: std::path::PathBuf,
}

impl Computer<'_> {
    fn sync(&self, many: Gone) -> Synced {
        let today = "2027-01-02".parse().unwrap();
        let progress = Default::default();
        self.me.sync(&self.root, today, many, &progress).unwrap()
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    /// Every file and what is in it, but not what sync keeps for itself.
    fn all(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut folders = vec![self.root.clone()];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                let name = path.strip_prefix(&self.root).unwrap().to_str().unwrap();
                if path.is_dir() && name != ".n3xu5" {
                    folders.push(path);
                } else if path.is_file() {
                    let name = name.replace('\\', "/");
                    out.push((name, std::fs::read_to_string(&path).unwrap()));
                }
            }
        }
        out.sort();
        out
    }
}

#[test]
fn two_computers_hold_the_same_folder() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (port, _, _) = runtime.block_on(server::serve(0, true)).unwrap();
    let eps = Endpoints::new(
        &format!("http://127.0.0.2:{port}"),
        &format!("http://127.0.0.1:{port}"),
    );
    let home = std::env::temp_dir().join(format!("n3xu5-sync-{}", std::process::id()));
    let member = sign_in(&eps, &Keep::in_folder(&eps.site, home.join("keep")));
    let me = &member.unlock(server::PASSWORD).unwrap();
    let work = me.new_folder("work", None).unwrap();
    let computer = |name: &str| {
        let root = home.join(name);
        std::fs::create_dir_all(&root).unwrap();
        me.start_sync(&root, Some(work)).unwrap();
        Computer { me, root }
    };
    let (a, b) = (computer("a"), computer("b"));
    let both = |expected: &[(&str, &str)]| {
        // Here, there, and back, then once more for a second copy that b made. Then nothing is left.
        for c in [&a, &b, &a, &b, &a] {
            let done = c.sync(Gone::Ask);
            assert_eq!((done.left, done.gone), (Vec::new(), None));
        }
        assert_eq!(
            [a.sync(Gone::Ask), b.sync(Gone::Ask)],
            [Synced::default(), Synced::default()]
        );
        for c in [&a, &b] {
            let all = c.all();
            let all: Vec<_> = all.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
            assert_eq!(all, expected);
        }
    };

    // From each to the other, with folders; what systems leave behind stays where it is.
    a.write("notes.txt", "one");
    a.write("deep/er/plan.txt", "plan");
    b.write("from b.txt", "b");
    b.write("empty.txt", "");
    let expected = [
        ("deep/er/plan.txt", "plan"),
        ("empty.txt", ""),
        ("from b.txt", "b"),
        ("notes.txt", "one"),
    ];
    both(&expected);
    a.write(".DS_Store", "x");
    assert_eq!(a.sync(Gone::Ask), Synced::default());
    std::fs::remove_file(a.root.join(".DS_Store")).unwrap();

    // A change, a new name for a folder, and a deletion.
    a.write("notes.txt", "one and two");
    std::fs::rename(b.root.join("deep"), b.root.join("deeper")).unwrap();
    std::fs::remove_file(b.root.join("from b.txt")).unwrap();
    let used = me.drive().unwrap().used;
    let done = b.sync(Gone::Ask);
    assert_eq!((done.sent, done.got, done.moved), (0, 0, 2));
    assert_eq!(me.drive().unwrap().used, used, "nothing went up again");
    let expected = [
        ("deeper/er/plan.txt", "plan"),
        ("empty.txt", ""),
        ("notes.txt", "one and two"),
    ];
    both(&expected);
    let removed = a.root.join(".n3xu5/removed/2027-01-02/from b.txt");
    assert_eq!(std::fs::read_to_string(removed).unwrap(), "b");
    let old = b.root.join(".n3xu5/removed/2027-01-02/notes.txt");
    assert_eq!(std::fs::read_to_string(old).unwrap(), "one");

    // Both changed it: nobody's words are lost. The same change on both is one change.
    a.write("notes.txt", "from a");
    b.write("notes.txt", "from b!");
    a.write("empty.txt", "same");
    b.write("empty.txt", "same");
    both(&[
        ("deeper/er/plan.txt", "plan"),
        ("empty.txt", "same"),
        ("notes (other copy 2027-01-02).txt", "from b!"),
        ("notes.txt", "from a"),
    ]);

    // Many deletions wait for the member; the rest of the pass goes on.
    for n in 0..20 {
        a.write(&format!("many/{n}.txt"), &n.to_string());
    }
    a.sync(Gone::Ask);
    b.sync(Gone::Ask);
    std::fs::remove_dir_all(a.root.join("many")).unwrap();
    a.write("later.txt", "x");
    let done = a.sync(Gone::Ask);
    assert_eq!((done.sent, done.moved, done.gone), (1, 0, Some(20)));
    b.sync(Gone::Ask);
    assert!(b.root.join("many/7.txt").exists());
    // The member can have them back, or agree.
    assert_eq!(a.sync(Gone::PutBack).got, 20);
    assert!(a.root.join("many/7.txt").exists());
    std::fs::remove_dir_all(a.root.join("many")).unwrap();
    let done = a.sync(Gone::Agree(20));
    assert_eq!((done.moved, done.gone), (20, None));
    let done = b.sync(Gone::Ask);
    assert_eq!(
        done.gone,
        Some(20),
        "each computer asks before it deletes here"
    );
    assert_eq!(b.sync(Gone::Agree(20)).moved, 20);
    assert!(!b.root.join("many/7.txt").exists());

    // Without its disk, or with its Drive folder in the trash, nothing counts as deleted.
    let away = home.join("away");
    std::fs::rename(&a.root, &away).unwrap();
    std::fs::create_dir_all(&a.root).unwrap();
    let day = "2027-01-02".parse().unwrap();
    let said = |c: &Computer| {
        let done = me.sync(&c.root, day, Gone::Ask, &Default::default());
        done.unwrap_err().to_string()
    };
    assert!(said(&a).contains("cannot find the synced folder"));
    std::fs::remove_dir_all(&a.root).unwrap();
    std::fs::rename(&away, &a.root).unwrap();
    // The server restores with a folder what went to the trash in the same second.
    std::thread::sleep(Duration::from_millis(1100));
    me.trash(Item::Folder(work)).unwrap();
    assert!(said(&a).contains("stopped the sync"));
    assert_eq!(a.all().len(), 5);
    me.restore(Item::Folder(work)).unwrap();
    assert_eq!(a.sync(Gone::Ask), Synced::default());

    // Kept for 30 days, then gone.
    let later = "2027-02-03".parse().unwrap();
    me.sync(&a.root, later, Gone::Ask, &Default::default())
        .unwrap();
    assert!(!a.root.join(".n3xu5/removed/2027-01-02").exists());
    std::fs::remove_dir_all(home).unwrap();
}

/// What a separate review found: each of these once made files go from a computer.
#[test]
fn a_sync_never_takes_what_it_cannot_see_for_deleted() {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (port, _, state) = runtime.block_on(server::serve(0, true)).unwrap();
    let eps = Endpoints::new(
        &format!("http://127.0.0.2:{port}"),
        &format!("http://127.0.0.1:{port}"),
    );
    let home = std::env::temp_dir().join(format!("n3xu5-unseen-{}", std::process::id()));
    let member = sign_in(&eps, &Keep::in_folder(&eps.site, home.join("keep")));
    let me = &member.unlock(server::PASSWORD).unwrap();
    let computer = |name: &str, folder: i64| {
        let root = home.join(name);
        std::fs::create_dir_all(&root).unwrap();
        me.start_sync(&root, Some(folder)).unwrap();
        Computer { me, root }
    };
    let send = |name: &str, text: &str, folder: i64| {
        let up = Default::default();
        me.upload(name, text.as_bytes(), Some(folder), &up).unwrap()
    };
    let texts = |c: &Computer| -> Vec<String> { c.all().into_iter().map(|(_, t)| t).collect() };
    let file = |name: &str| {
        let drive = me.drive().unwrap();
        let mut all = drive.files.into_iter().filter(|f| !f.trashed);
        all.find(|f| f.name.as_deref() == Some(name))
            .unwrap()
            .item()
    };

    // Two folders and two files with one name, as two computers at the same time make them.
    let work = me.new_folder("work", None).unwrap();
    let a = computer("a", work);
    a.write("Docs/one.txt", "one");
    a.write("n.txt", "from a");
    a.sync(Gone::Ask);
    let docs = me.new_folder("Docs", Some(work)).unwrap();
    send("two.txt", "two", docs);
    send("n.txt", "from b", work);
    a.sync(Gone::Ask);
    a.sync(Gone::Ask);
    let b = computer("b", work);
    b.sync(Gone::Ask);
    for c in [&a, &b] {
        let mut texts = texts(c);
        texts.sort();
        assert_eq!(texts, ["from a", "from b", "one", "two"]);
        assert_eq!(c.sync(Gone::Ask), Synced::default());
    }
    std::fs::remove_file(a.root.join("n.txt")).unwrap();
    a.sync(Gone::Ask);
    assert_eq!(
        a.sync(Gone::Ask),
        Synced::default(),
        "the older one does not come back"
    );
    b.sync(Gone::Ask);

    // A name that this computer can't have, given in Drive.
    me.rename(file("one.txt"), "../one.txt").unwrap();
    let done = a.sync(Gone::Ask);
    assert_eq!(
        (done.got, done.moved, done.left.len()),
        (0, 0, 2),
        "{done:?}"
    );
    assert!(a.root.join("Docs/one.txt").exists());
    me.rename(file("../one.txt"), "one.txt").unwrap();
    assert_eq!(a.sync(Gone::Ask), Synced::default());

    #[cfg(unix)]
    {
        // One that Drive can't have, and a folder that is a link now.
        a.write("AC\\DC.txt", "x");
        std::fs::rename(a.root.join("Docs"), home.join("Docs")).unwrap();
        std::os::unix::fs::symlink(home.join("Docs"), a.root.join("Docs")).unwrap();
        for _ in 0..2 {
            let done = a.sync(Gone::Ask);
            assert_eq!(
                (done.sent, done.moved, done.left.len()),
                (0, 0, 2),
                "{done:?}"
            );
        }
        assert!(a.root.join("AC\\DC.txt").exists());
        assert_eq!(b.sync(Gone::Ask), Synced::default());
        std::fs::remove_file(a.root.join("AC\\DC.txt")).unwrap();
        std::fs::remove_file(a.root.join("Docs")).unwrap();
        std::fs::rename(home.join("Docs"), a.root.join("Docs")).unwrap();
        assert_eq!(a.sync(Gone::Ask), Synced::default());
    }

    // What changed between a stop and a start is no deletion.
    std::fs::remove_file(a.root.join("Docs/two.txt")).unwrap();
    me.start_sync(&a.root, Some(work)).unwrap();
    assert_eq!(a.sync(Gone::Ask).got, 1);
    assert!(a.root.join("Docs/two.txt").exists());

    // One window at a time.
    let lock = std::fs::File::open(a.root.join(".n3xu5/lock")).unwrap();
    lock.lock().unwrap();
    let day = "2027-01-02".parse().unwrap();
    let said = me.sync(&a.root, day, Gone::Ask, &Default::default());
    assert!(
        said.unwrap_err()
            .to_string()
            .contains("Another n3xu5 window")
    );
    drop(lock);

    // Everything in a small folder, and a little at a time, are many too.
    let few = me.new_folder("few", None).unwrap();
    let c = computer("c", few);
    let ids: Vec<_> = (0..5).map(|n| send(&format!("{n}"), "x", few)).collect();
    c.sync(Gone::Ask);
    for id in ids {
        me.trash(Item::File(id)).unwrap();
    }
    assert_eq!(c.sync(Gone::Ask).gone, Some(5));
    assert_eq!(
        c.sync(Gone::Agree(4)).gone,
        Some(5),
        "more than they agreed to"
    );
    assert_eq!(c.all().len(), 5);
    assert_eq!(c.sync(Gone::PutBack).sent, 5);
    assert_eq!(c.sync(Gone::Ask), Synced::default());

    let many = me.new_folder("many", None).unwrap();
    let d = computer("d", many);
    let ids: Vec<_> = (0..40)
        .map(|n| send(&format!("{n}"), "old", many))
        .collect();
    d.sync(Gone::Ask);
    for some in ids[..20].chunks(10) {
        for id in some {
            me.trash(Item::File(*id)).unwrap();
        }
        d.sync(Gone::Ask);
    }
    assert_eq!(d.all().len(), 30, "the second ten wait for the member");
    let next_day = "2027-01-03".parse().unwrap();
    let done = me.sync(&d.root, next_day, Gone::Ask, &Default::default());
    assert_eq!(done.unwrap().gone, Some(10), "also on the next day");
    assert_eq!(d.sync(Gone::Agree(10)).moved, 10);
    // Another text in most of them.
    for (n, id) in ids[20..].iter().enumerate() {
        me.trash(Item::File(*id)).unwrap();
        send(&format!("{}", n + 20), "new", many);
    }
    assert_eq!(d.sync(Gone::Ask).gone, Some(20));
    assert!(texts(&d).iter().all(|t| t == "old"));
    assert_eq!(d.sync(Gone::Agree(20)).got, 20);
    assert!(texts(&d).iter().all(|t| t == "new"));

    // Fewer than the question was about, because some came back by themselves: still no deletion.
    let ids: Vec<_> = me.drive().unwrap().files;
    let ids: Vec<_> = ids
        .iter()
        .filter(|f| f.folder == Some(many) && !f.trashed)
        .collect();
    let (some, one) = (&ids[..11], ids[0].item());
    for f in some {
        me.trash(f.item()).unwrap();
    }
    assert_eq!(d.sync(Gone::Ask).gone, Some(11));
    me.restore(one).unwrap();
    let done = d.sync(Gone::PutBack);
    assert_eq!((done.sent, done.moved), (10, 0));
    assert_eq!(d.all().len(), 20);

    // One that does not open is left, and the others go on.
    let parts = home.join("parts.bin");
    std::fs::write(&parts, [1; 10]).unwrap();
    let parts = me
        .upload_in_parts(&parts, None, &Default::default(), 4)
        .unwrap();
    let first = send("aa.txt", "a", many);
    send("zz.txt", "z", many);
    runtime.block_on(async {
        let db = &state.db().await;
        let part = "SELECT r2_key FROM user_files WHERE folder_id = ? ORDER BY id";
        let part: String = sqlx::query_scalar(part)
            .bind(parts)
            .fetch_one(db)
            .await
            .unwrap();
        for (new, old) in [("none", part.as_str()), (part.as_str(), "")] {
            let sql = "UPDATE user_files SET r2_key = ? WHERE r2_key = ? OR (? = '' AND id = ?)";
            let swap = sqlx::query(sql).bind(new).bind(old).bind(old).bind(first);
            assert_eq!(swap.execute(db).await.unwrap().rows_affected(), 1);
        }
    });
    let done = d.sync(Gone::Ask);
    assert_eq!((done.got, done.left.len()), (1, 1), "{done:?}");
    assert!(d.root.join("zz.txt").exists() && done.left[0].0 == "aa.txt");

    // A ring of folders ends.
    let ring = me.new_folder("ring", Some(many)).unwrap();
    runtime.block_on(async {
        let lie = sqlx::query("UPDATE drive_folders SET parent_id = ? WHERE id = ?");
        let lie = lie.bind(ring).bind(many);
        lie.execute(&state.db().await).await.unwrap();
    });
    assert_eq!(d.sync(Gone::Ask).moved, 0);
    std::fs::remove_dir_all(home).unwrap();
}
