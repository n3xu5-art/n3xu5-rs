//! The reserved names (Nova, 2026-12-30): what looks like an admin or the system is refused, and a usual name is not.

use n3xu5_core::reserved::{inbox, reserved};

#[track_caller]
fn refused(names: &str) {
    for n in names.split_whitespace() {
        assert!(reserved(n), "{n} must be refused");
    }
}

#[test]
fn names_of_the_list_are_refused() {
    refused(
        "admin moderation mods staff team owner founder help support trust safety report appeals",
    );
    refused("legal privacy dmca copyright billing payments donate tax treasury");
    refused(
        "security verify password recovery login system bot daemon root mailer-daemon noreply no-reply",
    );
    // RFC 2142.
    refused(
        "info marketing sales abuse noc postmaster hostmaster usenet news webmaster www uucp ftp",
    );
    // Our services and projects, and names of others.
    refused(
        "n3xu5 webcraft sneakernet murmur git gitea forum matrix sso beta office packages mta-sts openpgpkey",
    );
    refused("claude anthropic github nova n0v4");
    // Other languages.
    refused("soporte ayuda administrador moderateur hilfe sicherheit suporte pomoc destek kefu");
}

#[test]
fn look_alikes_are_refused() {
    refused("adm1n 4dmin m0deration nexu5 n3xus N0VA supp0rt 5ecurity ad-min h_e_l_p A-D-M-I-N");
    refused("adrnin admln heIp Admin admins adminn supporrt admin42 7support helpdesk Help-Desk");
}

#[test]
fn a_reserved_word_with_more_beside_it_is_refused() {
    refused(
        "n3xu5-support admin-team Admin_Bob AdminBob my-admin official-n3xu5 n3xu5fan theadministratorx",
    );
    refused(
        "theadmin helpme contactus customercare support-team supportteam billing-support it-support claude-ai security-alert staff_member",
    );
}

#[test]
fn usual_names_stay_free() {
    for n in [
        "adminton",
        "rooty",
        "root-beer",
        "nexusfan",
        "novak",
        "novasky",
        "nova-lee",
        "dream-team",
        "mybot",
        "jean-claude",
        "ali",
        "mali",
        "mall",
        "modesto",
        "modena",
        "asmodeus",
        "lawson",
        "payson",
        "horne",
        "eubanks",
        "keyes",
        "certain",
        "listen",
        "taxi",
        "bill",
        "mark",
        "grace",
        "hope",
        "faith",
        "will",
        "helio",
        "philanthropic",
        "mod-squad",
        "hello-kitty",
        "secure-sam",
        "codemonkey",
        "daemon-novus",
        "friend",
        "friend-1a2b3c4d",
        "bob",
        "alice",
        "carol",
        "eve",
        "erin",
        "",
        "-",
        "42",
    ] {
        assert!(!reserved(n), "{n} must stay free");
    }
}

#[test]
fn the_list_has_only_small_letters_and_numbers() {
    let text = include_str!("../reserved-names.txt");
    let mut section = "";
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        if line.starts_with("[inbox ") {
            section = line;
            continue;
        }
        if line.starts_with('[') {
            assert!(
                [
                    "[anywhere]",
                    "[parts]",
                    "[words]",
                    "[addresses]",
                    "[beside]"
                ]
                .contains(&line),
                "an unknown heading: {line}"
            );
            section = line;
            continue;
        }
        for w in line.split_whitespace() {
            assert!(!section.is_empty(), "{w} is before the first heading");
            assert!(
                w.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()),
                "{w}: write only small letters a to z and numbers"
            );
            assert!(
                section != "[anywhere]" || w.len() >= 5,
                "{w} is too short for [anywhere]"
            );
            assert!(section == "[beside]" || reserved(w), "{w}");
        }
    }
}

#[test]
fn a_long_name_does_not_take_long() {
    let start = std::time::Instant::now();
    for n in [
        "a".repeat(32),
        "m0d".repeat(10),
        "11111111111111111111111111111111".into(),
        "rn".repeat(16),
    ] {
        reserved(&n);
    }
    assert!(start.elapsed().as_secs() < 2, "{:?}", start.elapsed());
}

#[test]
fn mail_to_a_name_goes_to_one_group() {
    // RFC 2142 wants these.
    for (name, group) in [
        ("postmaster", "general"),
        ("Webmaster", "general"),
        ("hostmaster", "general"),
        ("abuse", "safety"),
        ("moderation", "safety"),
        ("help-desk", "safety"),
        ("security", "security"),
        ("noc", "security"),
        ("dmca", "law"),
        ("billing", "money"),
    ] {
        assert_eq!(inbox(name), Some(group), "{name}");
    }
    // Names that only send, names of others, look-alikes, and members.
    for name in [
        "noreply",
        "no-reply",
        "mailer-daemon",
        "claude",
        "cdn",
        "adm1n",
        "support-team",
        "bob",
        "",
    ] {
        assert_eq!(inbox(name), None, "{name}");
    }
    let text = include_str!("../reserved-names.txt");
    let names = text.split_once("[inbox general]").unwrap().1;
    let mut all: Vec<&str> = names
        .lines()
        .filter(|l| !l.starts_with(['#', '[']))
        .flat_map(str::split_whitespace)
        .collect();
    let n = all.len();
    all.sort_unstable();
    all.dedup();
    assert_eq!(all.len(), n, "a name is in two groups");
}
