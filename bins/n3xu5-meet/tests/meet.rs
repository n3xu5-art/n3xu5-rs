//! The meeting point on one computer. Each "home" is another loopback address, 127.0.0.x.

use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

use n3xu5_meet::{Meet, Refused};
use n3xu5_swarm_base::quic::{self, Identity};
use n3xu5_swarm_base::wire::{MEET, Meeting, Nodes, Say};
use n3xu5_swarm_base::{hash, pass};
use quinn::{Connection, Endpoint, RecvStream};

const SECRET: &[u8] = b"a secret of 32 bytes, for a test";
const LIST: u64 = 7;

fn now() -> i64 {
    let d = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    d.unwrap().as_secs() as i64
}

struct Server {
    meet: Arc<Meet>,
    end: Endpoint,
    id: String,
}

fn server() -> Server {
    let me = Identity::new().unwrap();
    let meet = Meet::new(SECRET.to_vec(), |ip| ip.is_loopback());
    let end = meet.open("127.0.0.1:0".parse().unwrap(), &me).unwrap();
    let id = me.id();
    Server { meet, end, id }
}

/// A device in the home 127.0.0.`home`, with what it says. The stream has the answer.
async fn says(s: &Server, home: u8, say: &Say) -> Option<(Endpoint, Connection, RecvStream)> {
    let at = SocketAddr::from((Ipv4Addr::new(127, 0, 0, home), 0));
    let end = Endpoint::client(at).unwrap();
    let config = quic::client(&s.id, MEET).unwrap();
    let there = s.end.local_addr().unwrap();
    let c = end.connect_with(config, there, "n3xu5").unwrap();
    let c = c.await.ok()?;
    let (mut to, from) = c.open_bi().await.ok()?;
    quic::say(&mut to, say).await.ok()?;
    Some((end, c, from))
}

fn here(name: &str, list: u64) -> Say {
    Say::Here {
        pass: pass::make(SECRET, now()),
        id: hash(name.as_bytes()),
        list,
    }
}

fn ask(list: u64) -> Say {
    Say::Ask {
        pass: pass::make(SECRET, now()),
        list,
    }
}

async fn nodes(s: &Server, home: u8, list: u64) -> Option<Nodes> {
    let (_end, _c, mut from) = says(s, home, &ask(list)).await?;
    quic::line(&mut from, &mut Vec::new()).await
}

async fn until(what: &str, done: impl Fn() -> bool) {
    for _ in 0..500 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("not in 5 seconds: {what}");
}

#[tokio::test]
async fn two_devices_hear_of_each_other_and_a_node_is_gone_when_it_goes() {
    let s = server();
    let (end, c, mut hears) = says(&s, 2, &here("a", LIST)).await.unwrap();
    until("the node is here", || s.meet.count() == 1).await;

    let found = nodes(&s, 3, LIST).await.unwrap().nodes;
    assert_eq!(found.len(), 1);
    let SocketAddr::V4(at) = end.local_addr().unwrap() else {
        panic!();
    };
    assert_eq!(
        (found[0].at, found[0].id.as_str()),
        (at, hash(b"a").as_str())
    );
    let meeting: Meeting = quic::line(&mut hears, &mut Vec::new()).await.unwrap();
    assert_eq!(*meeting.from.ip(), Ipv4Addr::new(127, 0, 0, 3));
    assert_eq!(meeting.token, found[0].token);
    // The next one gets another token.
    assert_ne!(
        nodes(&s, 3, LIST).await.unwrap().nodes[0].token,
        meeting.token
    );
    // Not for another list, and not for somebody in the same home.
    assert!(nodes(&s, 3, LIST + 1).await.unwrap().nodes.is_empty());
    assert!(nodes(&s, 2, LIST).await.unwrap().nodes.is_empty());

    c.close(0_u8.into(), b"");
    until("the node is gone", || s.meet.count() == 0).await;
    assert!(nodes(&s, 3, LIST).await.unwrap().nodes.is_empty());
}

#[tokio::test]
async fn it_gives_three_nodes_at_most() {
    let s = server();
    let mut all = Vec::new();
    for home in 10..18 {
        let name = home.to_string();
        all.push(says(&s, home, &here(&name, LIST)).await.unwrap());
    }
    until("all are here", || s.meet.count() == 8).await;
    let mut seen = std::collections::HashSet::new();
    for _ in 0..12 {
        let found = nodes(&s, 3, LIST).await.unwrap().nodes;
        assert_eq!(found.len(), 3);
        seen.extend(found.into_iter().map(|n| n.id));
    }
    assert!(seen.len() > 3, "by chance, and not always the same three");
}

#[tokio::test]
async fn without_a_good_pass_or_with_a_false_word_nobody_gets_an_answer() {
    let s = server();
    let old = pass::make(SECRET, now() - 3 * 86_400);
    let id = hash(b"a");
    let bad = [
        Say::Ask {
            pass: old.clone(),
            list: LIST,
        },
        Say::Ask {
            pass: String::new(),
            list: LIST,
        },
        Say::Here {
            pass: old,
            id,
            list: LIST,
        },
        // The pass is good, but the name is not a name.
        Say::Here {
            pass: pass::make(SECRET, now()),
            id: "../a".into(),
            list: LIST,
        },
        // One long line.
        Say::Ask {
            pass: "x".repeat(100_000),
            list: LIST,
        },
    ];
    for say in bad {
        // A refusal can come while the line is still on its way.
        if let Some((_end, _c, mut from)) = says(&s, 2, &say).await {
            let answer: Option<serde_json::Value> = quic::line(&mut from, &mut Vec::new()).await;
            assert_eq!(answer, None);
        }
        assert_eq!(s.meet.count(), 0);
    }
}

#[tokio::test]
async fn a_name_belongs_to_the_one_who_has_it_and_a_home_has_four() {
    let s = server();
    let _a = says(&s, 2, &here("a", LIST)).await.unwrap();
    until("the first", || s.meet.count() == 1).await;
    let (_end, thief, _) = says(&s, 3, &here("a", LIST)).await.unwrap();
    thief.closed().await;
    let mut more = Vec::new();
    for name in ["b", "c", "d"] {
        more.push(says(&s, 2, &here(name, LIST)).await.unwrap());
    }
    until("four", || s.meet.count() == 4).await;
    let (_end, fifth, _) = says(&s, 2, &here("e", LIST)).await.unwrap();
    fifth.closed().await;
    assert_eq!(s.meet.count(), 4);
}

#[tokio::test]
async fn one_address_cannot_ask_without_an_end() {
    let s = server();
    let mut answers = 0;
    for _ in 0..30 {
        answers += usize::from(nodes(&s, 3, LIST).await.is_some());
    }
    assert_eq!(answers, 20);
    // Others are not touched.
    assert!(nodes(&s, 4, LIST).await.is_some());
}

/// "Always able to moderate the main federated swarm" (Nova, 2026-12-30).
#[tokio::test]
async fn the_operator_can_refuse_a_node_an_address_and_all() {
    let s = server();
    let (_ea, a, _) = says(&s, 2, &here("a", LIST)).await.unwrap();
    let _b = says(&s, 3, &here("b", LIST)).await.unwrap();
    let _c = says(&s, 4, &here("c", LIST)).await.unwrap();
    until("three", || s.meet.count() == 3).await;
    let refuse = |text: &str| s.meet.refuse(Refused::read(text).unwrap());

    // By its name: it goes at once, and does not come back with it.
    refuse(&format!("# a bad one\n{}\n", hash(b"a")));
    a.closed().await;
    assert_eq!(s.meet.count(), 2);
    let (_end, again, _) = says(&s, 2, &here("a", LIST)).await.unwrap();
    again.closed().await;
    // A new start gives a node a new name, so an address counts too.
    refuse("127.0.0.2\n127.0.0.3/32");
    assert_eq!(s.meet.count(), 1);
    assert!(says(&s, 2, &here("a2", LIST)).await.is_none());
    assert!(nodes(&s, 3, LIST).await.is_none(), "it gets nothing too");
    assert_eq!(nodes(&s, 5, LIST).await.unwrap().nodes.len(), 1);
    // All of it, and then nobody.
    refuse("*");
    assert_eq!(s.meet.count(), 0);
    assert!(nodes(&s, 5, LIST).await.is_none());
    refuse("");
    assert!(nodes(&s, 5, LIST).await.is_some());
}

#[test]
fn a_list_of_the_refused_with_a_mistake_in_it_does_not_count() {
    let has = |text: &str| Refused::read(text);
    assert_eq!(has("\n  # only a note\n"), Some(Refused::default()));
    assert!(has("203.0.113.0/24\n0.0.0.0/0").is_some());
    for bad in ["203.0.113", "203.0.113.0/33", "203.0.113.0/", "sam", "::1"] {
        assert_eq!(has(bad), None, "{bad}");
    }
}
