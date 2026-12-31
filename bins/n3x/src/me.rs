//! `n3x me`: a member's own client (`docs/design/CLIENT-AND-TOOLS.md`, step 3, RS-92).
//!
//! The terminal around `n3xu5-member`, which does the work: arguments, prompts and printing.

use std::io::{BufRead as _, IsTerminal, Read as _, Write as _};
use std::path::{Path, PathBuf};

use anyhow::{Context as _, Result, anyhow};
use clap::Subcommand;
use n3xu5_member::{
    Endpoints, Keep, MailFolder, Member, SignIn, Unlocked, safe_file_name, write_new_file,
};

/// The server's default upload limit (`limits.files.max_upload_bytes`), checked here first to
/// save a wasted upload. An operator may set another; the server's answer is the final word.
const MAX_UPLOAD: u64 = 100 * 1024 * 1024;

#[derive(Subcommand, Debug)]
pub enum MeCmd {
    /// Sign in with your browser, and keep the session on this computer.
    Login,
    /// Open your data key with your password, or with a recovery phrase.
    Unlock,
    /// Lock your data here and on the server. The next command asks for your password again.
    Lock,
    /// List your encrypted files. This computer decrypts their names.
    Files {
        #[command(subcommand)]
        cmd: Option<FilesCmd>,
    },
    /// List the newest messages in your inbox, 200 at most: the id, the sender and the subject. A `*` shows a new message.
    Mail {
        #[command(subcommand)]
        cmd: Option<MailCmd>,
    },
}

#[derive(Subcommand, Debug)]
pub enum FilesCmd {
    /// Get one file and decrypt it.
    Get {
        /// The id of the file. `n3x me files` shows it.
        id: i64,
        /// The new file for the decrypted data. The command stops if the file is there already.
        path: PathBuf,
    },
    /// Encrypt a file and send it to n3xu5.
    Put {
        /// The file to send.
        path: PathBuf,
    },
}

#[derive(Subcommand, Debug)]
pub enum MailCmd {
    /// Get one message and decrypt it.
    Read {
        /// The id of the message. `n3x me mail` shows it.
        id: i64,
    },
    /// Send a message. The command reads the text of the message from standard input.
    Send {
        /// The address that gets the message.
        #[arg(long)]
        to: String,
        /// The subject of the message.
        #[arg(long)]
        subject: String,
    },
    /// Save one attachment in a folder. If a file with that name is there, the new name gets a number.
    Save {
        /// The id of the attachment. `n3x me mail read <message id>` shows it.
        id: i64,
        /// The id of the message with the attachment. The command gets the file name from it.
        #[arg(long)]
        from: i64,
        /// The folder for the file. Without this, the command uses the current folder.
        #[arg(long)]
        to: Option<PathBuf>,
    },
}

pub fn run(cmd: &MeCmd, site: &str, idp: &str) -> Result<()> {
    let eps = Endpoints::new(site, idp);
    let keep = Keep::for_site(&eps.site);
    match cmd {
        MeCmd::Login => {
            let sign_in = SignIn::start(&eps, keep.clone())?;
            println!("{}", sign_in.url());
            std::io::stdout().flush().ok();
            // Best-effort: there may be no browser, and the URL is printed above anyway.
            let _ = n3xu5_member::open_in_browser(sign_in.url());
            sign_in.finish()?;
            println!("signed in to {} (kept in {})", eps.site, keep.place());
            Ok(())
        }
        MeCmd::Unlock => {
            unlocked(&eps, keep)?;
            println!("unlocked");
            Ok(())
        }
        MeCmd::Lock => {
            signed_in(&eps, keep)?.lock()?;
            println!("locked");
            Ok(())
        }
        MeCmd::Files { cmd: None } => {
            let drive = unlocked(&eps, keep)?.drive()?;
            for f in drive.files.into_iter().filter(|f| !f.trashed) {
                let name = f.name.unwrap_or_else(|| "(unreadable)".into());
                // A file in parts is a folder to the server, so its number is not a file's.
                let id = f
                    .parts
                    .map_or_else(|| f.id.to_string(), |_| "(desktop app)".into());
                println!("{id} {} {}", f.size, printable(&name));
            }
            Ok(())
        }
        MeCmd::Files {
            cmd: Some(FilesCmd::Get { id, path }),
        } => {
            let plain = unlocked(&eps, keep)?.download(*id, &Default::default())?;
            write_new(path, &plain)?;
            println!("wrote {}", path.display());
            Ok(())
        }
        MeCmd::Files {
            cmd: Some(FilesCmd::Put { path }),
        } => {
            let meta =
                std::fs::metadata(path).with_context(|| format!("reading {}", path.display()))?;
            if !meta.is_file() {
                return Err(anyhow!("{} isn't a file", path.display()));
            }
            if meta.len() > MAX_UPLOAD {
                return Err(anyhow!("{} is over 100 MB", path.display()));
            }
            let bytes =
                std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .ok_or_else(|| anyhow!("{} has no file name", path.display()))?;
            let id = unlocked(&eps, keep)?.upload(name, &bytes, None, &Default::default())?;
            println!("uploaded {}", id);
            Ok(())
        }
        MeCmd::Mail { cmd: None } => {
            for m in unlocked(&eps, keep)?.letters(MailFolder::Inbox, None)? {
                let new = if m.read { ' ' } else { '*' };
                let (from, subject) = (printable(&m.from), printable(&m.subject));
                println!("{}{new} {from}: {subject}", m.id);
            }
            Ok(())
        }
        MeCmd::Mail {
            cmd: Some(MailCmd::Read { id }),
        } => {
            let open = unlocked(&eps, keep)?;
            let letter = open.letter(*id)?;
            for (what, text) in [
                ("Subject", &letter.subject),
                ("From", &letter.from),
                ("Date", &letter.date),
            ] {
                if !text.is_empty() {
                    println!("{what}: {}", printable(text));
                }
            }
            println!("\n{}", printable(&letter.body));
            let attachments = open.attachments(*id)?;
            if !attachments.is_empty() {
                println!("attachments:");
                for a in &attachments {
                    println!(
                        "  {} {} KB {}",
                        a.id,
                        (a.size + 1023) / 1024,
                        printable(&a.name)
                    );
                }
            }
            Ok(())
        }
        MeCmd::Mail {
            cmd: Some(MailCmd::Save { id, from, to }),
        } => {
            let open = unlocked(&eps, keep)?;
            let attachments = open.attachments(*from)?;
            let att = attachments
                .iter()
                .find(|a| a.id == *id)
                .ok_or_else(|| anyhow!("no attachment {id} in message {from}"))?;
            let bytes = open.attachment(*id)?;
            let dir = to.clone().unwrap_or_else(|| PathBuf::from("."));
            let path = write_new_file(&dir, &safe_file_name(&att.name), &bytes)?;
            println!("wrote {}", path.display());
            Ok(())
        }
        MeCmd::Mail {
            cmd: Some(MailCmd::Send { to, subject }),
        } => {
            let mut body = String::new();
            std::io::stdin()
                .read_to_string(&mut body)
                .context("reading the message body from standard input")?;
            let report = signed_in(&eps, keep)?.send_mail(to, subject, &body, false, &[])?;
            println!(
                "sent, {}",
                if report.encrypted {
                    "encrypted"
                } else {
                    "not encrypted"
                }
            );
            Ok(())
        }
    }
}

fn signed_in(eps: &Endpoints, keep: Keep) -> Result<Member> {
    Member::load(eps, keep)?.ok_or_else(|| anyhow!("not signed in: run `n3x me login` first"))
}

/// The keys, opened from a kept unlock, or by asking.
fn unlocked(eps: &Endpoints, keep: Keep) -> Result<Unlocked> {
    let member = signed_in(eps, keep)?;
    if let Some(open) = member.remembered()? {
        return Ok(open);
    }
    let typed = read_secret("password or recovery phrase: ")?;
    Ok(member.unlock(&typed)?)
}

/// Mail and file names come from strangers: an escape sequence printed as it arrived could rewrite
/// the terminal, so control characters other than a newline or tab become `?`.
fn printable(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_control() && c != '\n' && c != '\t' {
                '?'
            } else {
                c
            }
        })
        .collect()
}

/// A new file only this user can read. Never replaces one, even in a race.
fn write_new(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;
        options.mode(0o600);
    }
    let mut file = options.open(path).with_context(|| {
        format!(
            "refusing to overwrite {}, or can't write it",
            path.display()
        )
    })?;
    file.write_all(bytes)?;
    Ok(())
}

/// Read a secret from the terminal without echoing it. On a pipe (tests, scripts) it just reads
/// a line, so automation can feed it.
fn read_secret(prompt: &str) -> Result<String> {
    eprint!("{prompt}");
    std::io::stderr().flush().ok();
    let stdin = std::io::stdin();
    let echo = EchoOff::new(stdin.is_terminal());
    let mut line = String::new();
    stdin
        .lock()
        .read_line(&mut line)
        .context("reading the secret")?;
    drop(echo);
    eprintln!();
    Ok(line.trim_end_matches(['\r', '\n']).to_string())
}

/// `stty -echo` while reading, restored by `Drop` even on an error path.
struct EchoOff {
    on: bool,
}

impl EchoOff {
    fn new(on: bool) -> EchoOff {
        if on {
            let _ = std::process::Command::new("stty").arg("-echo").status();
        }
        EchoOff { on }
    }
}

impl Drop for EchoOff {
    fn drop(&mut self) {
        if self.on {
            let _ = std::process::Command::new("stty").arg("echo").status();
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_strangers_escape_sequence_cant_reach_the_terminal() {
        assert_eq!(super::printable("a\x1b[2Jb\nc\td\r"), "a?[2Jb\nc\td?");
    }
}
