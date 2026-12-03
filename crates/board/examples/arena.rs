//! `docs/design/ARENA.md` §5: play a game many times and print the results.
//!
//! ```text
//! cargo run --release -p n3xu5-board --example arena -- <game> <n> [--threads t] [--seed s]
//!     [--players a,b,c] [--json]
//! ```
//!
//! Games: `checkers`, `four`, `reversi`, `ttt`, `four3d`.
//! Players: `first`, `random`, `engineN` (for example `engine1`, `engine2`, `engine4`).

use std::collections::BTreeSet;

use n3xu5_board::arena::{Arena, Player, Report};
use n3xu5_board::place::{PlaceGame, PlaceRules};
use n3xu5_board::play::Play;
use n3xu5_board::{Game, Rules};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut game = None;
    let mut n = None;
    let mut threads = 1usize;
    let mut seed = 0u64;
    let mut names = vec!["engine2".to_string(), "random".to_string()];
    let mut json = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--threads" => {
                i += 1;
                threads = value(&args, i, "--threads")
                    .parse()
                    .unwrap_or_else(|_| usage("--threads needs a number"));
            }
            "--seed" => {
                i += 1;
                seed = value(&args, i, "--seed")
                    .parse()
                    .unwrap_or_else(|_| usage("--seed needs a number"));
            }
            "--players" => {
                i += 1;
                names = value(&args, i, "--players")
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
                if names.len() < 2 {
                    usage("give at least two players");
                }
            }
            "--json" => json = true,
            flag if flag.starts_with("--") => usage(&format!("unknown flag {flag}")),
            value => {
                if game.is_none() {
                    game = Some(value.to_string());
                } else if n.is_none() {
                    n = Some(
                        value
                            .parse()
                            .unwrap_or_else(|_| usage("how many games needs to be a number")),
                    );
                } else {
                    usage("too many arguments");
                }
            }
        }
        i += 1;
    }

    let game = game.unwrap_or_else(|| usage("which game?"));
    let n = n.unwrap_or_else(|| usage("how many games?"));
    let mut seen = BTreeSet::new();
    for name in &names {
        if !seen.insert(name.clone()) {
            usage("player names must be different");
        }
    }

    match game.as_str() {
        "checkers" => run_checkers(n, threads, seed, &names, json),
        "four" => run_place(
            n,
            threads,
            seed,
            &names,
            json,
            "four/line",
            PlaceRules::four(),
        ),
        "reversi" => run_place(
            n,
            threads,
            seed,
            &names,
            json,
            "reversi/majority",
            PlaceRules::reversi(),
        ),
        "ttt" => run_place(
            n,
            threads,
            seed,
            &names,
            json,
            "ttt/line",
            PlaceRules::tic_tac_toe(),
        ),
        "four3d" => run_place(
            n,
            threads,
            seed,
            &names,
            json,
            "four3d/line",
            PlaceRules::four_3d(),
        ),
        other => usage(&format!("unknown game {other}")),
    }
}

fn run_checkers(n: usize, threads: usize, seed: u64, names: &[String], json: bool) {
    let players: Vec<Player<Game>> = names
        .iter()
        .map(|name| match name.as_str() {
            "first" => Player::first(name),
            "random" => Player::random(name),
            other => {
                let depth = engine_depth(other)
                    .unwrap_or_else(|| usage(&format!("unknown player {other}")));
                Player::engine(name, depth, 1_000_000)
            }
        })
        .collect();
    let arena = build(
        Arena::new(players),
        n,
        threads,
        seed,
        "checkers/capture",
        names,
    );
    show(arena.run(Game::new(Rules::checkers())), json);
}

fn run_place(
    n: usize,
    threads: usize,
    seed: u64,
    names: &[String],
    json: bool,
    key: &str,
    rules: PlaceRules,
) {
    let players: Vec<Player<PlaceGame>> = names
        .iter()
        .map(|name| match name.as_str() {
            "first" => Player::first(name),
            "random" => Player::random(name),
            other => {
                let depth = engine_depth(other)
                    .unwrap_or_else(|| usage(&format!("unknown player {other}")));
                Player::engine(name, depth, 200_000)
            }
        })
        .collect();
    let arena = build(Arena::new(players), n, threads, seed, key, names);
    show(arena.run(PlaceGame::new(rules)), json);
}

fn build<G: Play>(
    arena: Arena<G>,
    n: usize,
    threads: usize,
    seed: u64,
    key: &str,
    names: &[String],
) -> Arena<G> {
    let arena = arena.games(n).threads(threads).seed(seed).key(key);
    if names.iter().any(|name| name == "engine1") {
        arena.anchor("engine1", 800)
    } else {
        arena
    }
}

fn engine_depth(name: &str) -> Option<u32> {
    name.strip_prefix("engine")?.parse().ok()
}

fn show(report: Report, json: bool) {
    if json {
        println!("{}", report.to_json());
    } else {
        print!("{report}");
    }
}

fn value<'a>(args: &'a [String], i: usize, flag: &str) -> &'a str {
    args.get(i)
        .map(String::as_str)
        .unwrap_or_else(|| usage(&format!("{flag} needs a value")))
}

fn usage(problem: &str) -> ! {
    eprintln!("arena: {problem}");
    eprintln!(
        "usage: arena <checkers|four|reversi|ttt|four3d> <n> [--threads t] [--seed s] [--players a,b,c] [--json]"
    );
    eprintln!("players: first, random, engineN (for example engine1, engine2, engine4)");
    std::process::exit(2);
}
