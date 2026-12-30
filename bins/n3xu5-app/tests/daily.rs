//! A member's day against a real server: every call that the window makes, made as it makes them.

#[path = "../examples/playground/server.rs"]
mod server;

use std::sync::Arc;

use jiff::tz::TimeZone;
use n3xu5_member::{
    Calendar, Endpoints, Event, Item, Keep, Kept, MailAct, MailFolder, Member, MemberError,
    Progress, SignIn, Unlocked, address_of, name_of,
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
    let shut = member
        .unlock("not it")
        .map(drop)
        .expect_err("it does not open");
    assert!(shut.to_string().contains("password"), "{shut}");
    let me = member.unlock(server::PASSWORD).unwrap();

    mail(&me);
    files(&me);
    calendar(&me);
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
    assert!(!me.member().can_encrypt(to).unwrap());
    assert!(
        !me.member()
            .send_mail(to, "Yes", "At seven.")
            .unwrap()
            .encrypted
    );
    let own = format!("{}@example.test", server::HANDLE);
    assert!(me.member().can_encrypt(&own).unwrap());
    assert!(me.member().can_encrypt("not an address").is_err());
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
    me.save_event(None, &event, sealed).unwrap();
    let on = of("Choir");
    assert_eq!(on.len(), 6, "every week of the forty days");
    let e = &on[0].event;
    assert_eq!((&e.place, &e.repeats), (&event.place, &event.repeats));
    assert_eq!((e.starts_at, e.ends_at), (event.starts_at, event.ends_at));
    let kept = on[0].kept;
    assert!(matches!(kept, Kept::Sealed(_)) == sealed);

    event.title = "Band".to_string();
    event.repeats = String::new();
    me.save_event(Some(kept), &event, sealed).unwrap();
    assert!(of("Choir").is_empty());
    let on = of("Band");
    assert_eq!((on.len(), on[0].kept), (1, kept));
    me.delete_event(kept).unwrap();
    assert!(of("Band").is_empty());
}
