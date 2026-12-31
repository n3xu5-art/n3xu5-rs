//! `n3xu5-swarm`: the helper of the swarm add-on. An app starts `stay` and `get`; `work` is for the keeper only.

use std::io::{BufRead as _, Read as _, Write as _};
use std::process::ExitCode;

use n3xu5_swarm::keeper::{self, OPEN_BOX};
use n3xu5_swarm::order::{Start, Word, Work};
use n3xu5_swarm::{closed, get, node, system};
use n3xu5_swarm_base::folder::Folder;
use n3xu5_swarm_base::wire;

const VERSION: &str = match option_env!("N3XU5_APP_VERSION") {
    Some(version) => version,
    None => "built from source",
};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let folder = || match Folder::of_user() {
        Ok(folder) => Some(folder),
        Err(e) => {
            eprintln!("n3xu5-swarm: {e}");
            None
        }
    };
    match args.as_slice() {
        ["--version"] => println!("n3xu5-swarm {VERSION}"),
        ["stay"] => {
            let Some(folder) = folder() else {
                return ExitCode::FAILURE;
            };
            keeper::stay(&folder);
        }
        ["get", name] => match folder().and_then(|f| keeper::get(&f, name)) {
            Some(path) => println!("{}", path.display()),
            None => return ExitCode::FAILURE,
        },
        // What the node would see of this computer, for the window. It stays here.
        ["look"] => {
            let mut system = system::System::default();
            let (now, _) = system.look();
            println!(
                "{}",
                serde_json::json!({ "network": now.network, "vpn": system.vpn })
            );
        }
        ["work"] => return work(),
        _ => {
            eprintln!("usage: n3xu5-swarm stay | get <name> | look | --version");
            return ExitCode::FAILURE;
        }
    }
    ExitCode::SUCCESS
}

/// To the keeper.
fn tell(word: &Word) -> bool {
    let Ok(mut line) = serde_json::to_vec(word) else {
        return false;
    };
    line.push(b'\n');
    let mut out = std::io::stdout().lock();
    out.write_all(&line).and_then(|()| out.flush()).is_ok()
}

fn work() -> ExitCode {
    let mut line = String::new();
    let mut input = std::io::BufReader::new(std::io::stdin());
    let read = input.read_line(&mut line).is_ok();
    let Some(start) = read
        .then(|| serde_json::from_str::<Start>(&line).ok())
        .flatten()
    else {
        return ExitCode::FAILURE;
    };
    // Before any other thread, and before the first packet.
    if let Err(e) = closed::close(&start.order.folder) {
        eprintln!("n3xu5-swarm: the system did not close the box: {e}");
        return ExitCode::from(OPEN_BOX);
    }
    let Ok(runtime) = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
    else {
        return ExitCode::FAILURE;
    };
    let (ended, end) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        // The keeper is gone, or wants no worker any more.
        let _ = input.read_to_end(&mut Vec::new());
        let _ = ended.send(());
    });
    let done = runtime.block_on(async {
        let work = async {
            match start.order.work.clone() {
                Work::Node { .. } => {
                    node::node(&start, node::Rules::new(wire::is_public), &tell).await
                }
                Work::Get { name } => {
                    get::get(&start, &name, wire::is_public).await?;
                    tell(&Word::Got);
                    Ok(())
                }
            }
        };
        tokio::select! {
            done = work => done.is_ok(),
            _ = end => true,
        }
    });
    // Not `drop`: a read of the disk or of our server can still wait.
    runtime.shutdown_background();
    if done {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
