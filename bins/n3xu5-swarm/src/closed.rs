//! The closed box of the worker. It has the network and one folder, and nothing else of the owner. If the system does not
//! give this, the worker does not start.

use std::path::Path;

use n3xu5_swarm_base::quic::Failure;

/// Linux: Landlock for files, and a filter for the calls of the system. Both hold for this thread and all that it starts,
/// so this comes before any other thread.
#[cfg(target_os = "linux")]
pub fn close(folder: &Path) -> Result<(), Failure> {
    use std::collections::BTreeMap;

    use landlock::{
        ABI, Access as _, AccessFs, CompatLevel, Compatible as _, PathBeneath, PathFd, Ruleset,
        RulesetAttr as _, RulesetCreatedAttr as _, RulesetStatus, Scope, path_beneath_rules,
    };
    use seccompiler::{
        SeccompAction, SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompFilter, SeccompRule,
    };

    // Programs' libraries, the certificates, the clock, and how to find names. No home, and no other process.
    let system = [
        "/usr",
        "/lib",
        "/lib64",
        "/etc",
        "/dev/urandom",
        "/dev/null",
        "/proc/self",
        "/proc/net",
        "/proc/sys",
        "/run/systemd/resolve",
        "/run/resolvconf",
        "/run/NetworkManager/resolv.conf",
    ];
    let abi = ABI::V2;
    let done = Ruleset::default()
        .set_compatibility(CompatLevel::HardRequirement)
        .handle_access(AccessFs::from_all(abi))?
        // Newer systems also close the way to other programs.
        .set_compatibility(CompatLevel::BestEffort)
        .handle_access(AccessFs::from_all(ABI::V5))?
        .scope(Scope::from_all(ABI::V6))?
        .create()?
        .add_rules(path_beneath_rules(system, AccessFs::from_read(ABI::V5)))?
        .add_rule(PathBeneath::new(
            PathFd::new(folder)?,
            AccessFs::from_read(ABI::V5) | AccessFs::from_write(ABI::V5),
        ))?
        .restrict_self()?;
    if done.ruleset == RulesetStatus::NotEnforced || !done.no_new_privs {
        return Err("Landlock is off".into());
    }

    let local = SeccompCondition::new(0, SeccompCmpArgLen::Dword, SeccompCmpOp::Eq, LOCAL_SOCKET)?;
    let [execve, execveat, ptrace, socket] = CALLS;
    let never = BTreeMap::from([
        // No other program, and no look into one.
        (execve, vec![]),
        (execveat, vec![]),
        (ptrace, vec![]),
        // No socket to the programs of the desktop, which would do all that they are asked.
        (socket, vec![SeccompRule::new(vec![local])?]),
    ]);
    let filter = SeccompFilter::new(
        never,
        SeccompAction::Allow,
        SeccompAction::Errno(NOT_PERMITTED),
        std::env::consts::ARCH.try_into()?,
    )?;
    let program: seccompiler::BpfProgram = filter.try_into()?;
    seccompiler::apply_filter(&program)?;
    Ok(())
}

#[cfg(target_os = "linux")]
const LOCAL_SOCKET: u64 = 1; // AF_UNIX
#[cfg(target_os = "linux")]
const NOT_PERMITTED: u32 = 1; // EPERM
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const CALLS: [i64; 4] = [59, 322, 101, 41];
#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const CALLS: [i64; 4] = [221, 281, 117, 198];

/// A Mac: the keeper starts the worker inside `sandbox-exec` ([`crate::keeper`]). Here it makes sure of that: the home
/// folder of the owner is closed.
#[cfg(target_os = "macos")]
pub fn close(_: &Path) -> Result<(), Failure> {
    let home = std::env::var_os("HOME").ok_or("no home folder")?;
    match std::fs::read_dir(home) {
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => Ok(()),
        _ => Err("the box is open".into()),
    }
}

/// Windows: the installer gives this program the label "low", and Windows then lets it write only where the same label is.
#[cfg(windows)]
pub fn close(_: &Path) -> Result<(), Failure> {
    let me = std::process::Command::new("whoami")
        .args(["/groups", "/fo", "csv"])
        .output()?;
    if String::from_utf8_lossy(&me.stdout).contains("S-1-16-4096") {
        Ok(())
    } else {
        Err("this program does not have the label \"low\"".into())
    }
}
