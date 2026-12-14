//! `n3xu5-cycle`: the weekly cycle's checks (`docs/CYCLE.md`).
//!
//! `n3xu5-cycle check [ROOT]`: the stage ledger and the week records (`just cycle`, part of `just check`).
//! `n3xu5-cycle pr-body`: a pull request's description, from `PR_BODY` or standard input (CI).

mod cycle;

use std::io::Read;
use std::path::PathBuf;
use std::process::ExitCode;

fn warn(msg: &str) {
    if std::env::var_os("GITHUB_ACTIONS").is_some() {
        println!("::warning::{msg}");
    } else {
        eprintln!("warning: {msg}");
    }
}

fn fail(msgs: &[String]) -> ExitCode {
    for m in msgs {
        if std::env::var_os("GITHUB_ACTIONS").is_some() {
            println!("::error::{m}");
        } else {
            eprintln!("error: {m}");
        }
    }
    eprintln!(
        "cycle: FAIL ({} problem(s); the rules are in docs/CYCLE.md)",
        msgs.len()
    );
    ExitCode::FAILURE
}

fn main() -> ExitCode {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("check") => {
            let root = args
                .next()
                .map_or_else(|| PathBuf::from("."), PathBuf::from);
            let report = cycle::check_repo(&root, cycle::Day::today());
            report.warnings.iter().for_each(|w| warn(w));
            if report.errors.is_empty() {
                eprintln!("cycle: PASS");
                ExitCode::SUCCESS
            } else {
                fail(&report.errors)
            }
        }
        Some("pr-body") => {
            let body = match std::env::var("PR_BODY") {
                Ok(b) => b,
                Err(_) => {
                    let mut b = String::new();
                    if std::io::stdin().read_to_string(&mut b).is_err() {
                        return fail(&["could not read the description".to_owned()]);
                    }
                    b
                }
            };
            let errors = cycle::check_pr_body(&body);
            if errors.is_empty() {
                eprintln!("cycle: description PASS");
                ExitCode::SUCCESS
            } else {
                fail(&errors)
            }
        }
        _ => {
            eprintln!("usage: n3xu5-cycle check [ROOT] | n3xu5-cycle pr-body");
            ExitCode::from(2)
        }
    }
}
