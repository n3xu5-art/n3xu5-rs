//! Get one of our files from up to three nodes and from our server. Each piece is examined, so a bad node can only waste
//! some seconds. The nodes have a start of [`START`], because our server alone would send all of it before they begin.

use std::net::Ipv4Addr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, mpsc};
use std::time::Duration;

use n3xu5_release::{File, List, Site, Trouble};
use n3xu5_swarm_base::quic::{self, Failure};
use n3xu5_swarm_base::unhex;
use n3xu5_swarm_base::wire::{MEET, Node, Nodes, PIECES, Request, Say};
use quinn::Endpoint;
use tokio::sync::Notify;

use crate::node::{read_list, site};
use crate::order::{Order, Start, got};

/// How long our server waits for the nodes, at most.
pub const START: Duration = Duration::from_secs(5);
/// A node that needs more time for one piece is too slow. At 1 Mbit/s, a piece takes 9 seconds.
const PIECE_TIME: Duration = Duration::from_secs(20);

#[derive(Clone, Copy, PartialEq)]
enum Piece {
    Open,
    /// A node works on it.
    Taken,
    Done,
}

struct Board {
    pieces: Mutex<Vec<Piece>>,
    /// Something changed on the board.
    news: Notify,
}

impl Board {
    fn pieces(&self) -> MutexGuard<'_, Vec<Piece>> {
        self.pieces.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Nodes begin at the end of the file, and our server at the start.
    fn take_last(&self) -> Option<usize> {
        let mut pieces = self.pieces();
        let i = pieces.iter().rposition(|p| *p == Piece::Open)?;
        pieces[i] = Piece::Taken;
        Some(i)
    }

    /// For our server: an open one, or else one that a node still works on. It does not wait for a slow node.
    fn take_first(&self) -> Option<usize> {
        let pieces = self.pieces();
        let find = |what| pieces.iter().position(|p| *p == what);
        find(Piece::Open).or_else(|| find(Piece::Taken))
    }

    fn give_back(&self, i: usize) {
        let mut pieces = self.pieces();
        if pieces[i] == Piece::Taken {
            pieces[i] = Piece::Open;
        }
    }

    /// `false` if somebody else was faster.
    fn done(&self, i: usize) -> bool {
        let before = std::mem::replace(&mut self.pieces()[i], Piece::Done);
        self.news.notify_waiters();
        before != Piece::Done
    }

    fn all_done(&self) -> bool {
        self.pieces().iter().all(|p| *p == Piece::Done)
    }
}

type Pieces = mpsc::Sender<(usize, Vec<u8>)>;

/// The file, examined, in the folder of the add-on. The app takes it from there.
pub async fn get(
    start: &Start,
    name: &str,
    can_meet: fn(Ipv4Addr) -> bool,
) -> Result<PathBuf, Failure> {
    let order = &start.order;
    let s = start.clone();
    let (site, list) = tokio::task::spawn_blocking(move || {
        let site = site(&s.order, &s.server)?;
        let list = read_list(&s.order.folder, &site)?;
        Ok::<_, Failure>((site, Arc::new(list)))
    })
    .await??;
    let file = Arc::new(
        list.file(name)
            .ok_or("this file is not in the list")?
            .clone(),
    );
    let to = order.folder.join(got(name));
    let board = Arc::new(Board {
        pieces: Mutex::new(vec![Piece::Open; file.pieces.len()]),
        news: Notify::new(),
    });
    let (send, comes) = mpsc::channel();
    let (f, t) = (file.clone(), to.clone());
    let writes = tokio::task::spawn_blocking(move || {
        let mut left = f.pieces.len();
        f.assemble(&t, || {
            if left == 0 {
                return Ok(None);
            }
            left -= 1;
            // All senders are gone, and pieces are missing.
            let none = |_| Trouble::Failed("no source has all of the file".into());
            comes.recv().map(Some).map_err(none)
        })
    });
    let (l, f, b, s) = (list.clone(), file.clone(), board.clone(), send.clone());
    let o = order.clone();
    let mut nodes = tokio::spawn(async move { from_nodes(&o, &l, &f, &b, &s, can_meet).await });
    // The start of the nodes ends early when none is there, or when they have all of it.
    let ended = tokio::time::timeout(START, &mut nodes).await.is_ok();
    if !board.all_done() {
        let server = from_server(site, list, file, board.clone(), send.clone());
        let _ = tokio::task::spawn_blocking(server).await;
        // Our server went away in the middle: the nodes can still have the rest.
        if !board.all_done() && !ended {
            let _ = (&mut nodes).await;
        }
    }
    nodes.abort();
    drop(send);
    writes.await??;
    Ok(to)
}

fn from_server(
    site: Site,
    list: Arc<List>,
    file: Arc<File>,
    board: Arc<Board>,
    send: Pieces,
) -> impl FnOnce() + Send + 'static {
    move || {
        while let Some(i) = board.take_first() {
            let stop = || board.pieces()[i] == Piece::Done;
            match site.piece(&list, &file, i, &stop) {
                Ok(bytes) => {
                    if board.done(i) && send.send((i, bytes)).is_err() {
                        return;
                    }
                }
                Err(Trouble::Stopped) => {}
                Err(_) => return,
            }
        }
    }
}

async fn from_nodes(
    order: &Order,
    list: &List,
    file: &File,
    board: &Board,
    send: &Pieces,
    can_meet: fn(Ipv4Addr) -> bool,
) -> Result<(), Failure> {
    let end = Endpoint::new(
        quinn::EndpointConfig::default(),
        None,
        order.way.socket()?,
        Arc::new(quinn::TokioRuntime),
    )?;
    let found = tokio::time::timeout(START, ask(order, list.number, &end, can_meet)).await??;
    let mut all = found.nodes.into_iter().filter(|n| can_meet(*n.at.ip()));
    let one = |node: Option<Node>| async {
        if let Some(node) = node {
            let _ = from_node(&end, &node, file, board, send).await;
        }
    };
    tokio::join!(one(all.next()), one(all.next()), one(all.next()));
    end.close(0_u8.into(), b"");
    let _ = tokio::time::timeout(Duration::from_millis(200), end.wait_idle()).await;
    Ok(())
}

async fn ask(
    order: &Order,
    list: u64,
    end: &Endpoint,
    can_meet: fn(Ipv4Addr) -> bool,
) -> Result<Nodes, Failure> {
    if !can_meet(*order.meet.at.ip()) {
        return Err("the meeting point is not on the open internet".into());
    }
    let config = quic::client(&order.meet.id, MEET)?;
    let there = end
        .connect_with(config, order.meet.at.into(), "n3xu5")?
        .await?;
    let (mut to, mut from) = there.open_bi().await?;
    let pass = order.pass.clone();
    quic::say(&mut to, &Say::Ask { pass, list }).await?;
    let nodes = quic::line(&mut from, &mut Vec::new()).await;
    there.close(0_u8.into(), b"");
    nodes.ok_or_else(|| "the meeting point gave no answer".into())
}

/// Pieces from one node, until there are no more, or until it does something wrong.
async fn from_node(
    end: &Endpoint,
    node: &Node,
    file: &File,
    board: &Board,
    send: &Pieces,
) -> Result<(), Failure> {
    let config = quic::client(&node.id, PIECES)?;
    let there = end.connect_with(config, node.at.into(), "n3xu5")?;
    let there = tokio::time::timeout(START, there).await??;
    let (token, hash) = (unhex(&node.token), unhex(&file.sha256));
    let (Some(token), Some(hash)) = (token, hash) else {
        return Err("a token that is not one".into());
    };
    while let Some(i) = board.take_last() {
        let request = Request {
            token,
            file: hash,
            piece: u32::try_from(i)?,
        };
        let one = async {
            let (mut to, mut from) = there.open_bi().await?;
            to.write_all(&request.bytes()).await?;
            to.finish()?;
            // One byte more than a piece is enough to see that it is false.
            let len = file.span(i).map_or(0, |(_, len)| len);
            Ok::<_, Failure>(from.read_to_end(len).await?)
        };
        // Our server can be faster.
        let gone = async {
            loop {
                let news = board.news.notified();
                if board.pieces()[i] == Piece::Done {
                    return;
                }
                news.await;
            }
        };
        let bytes = tokio::select! {
            bytes = tokio::time::timeout(PIECE_TIME, one) => bytes,
            () = gone => continue,
        };
        match bytes {
            Ok(Ok(bytes)) if file.is_piece(i, &bytes) => {
                if board.done(i) {
                    send.send((i, bytes))?;
                }
            }
            _ => {
                board.give_back(i);
                there.close(0_u8.into(), b"");
                return Err("a bad node".into());
            }
        }
    }
    Ok(())
}
