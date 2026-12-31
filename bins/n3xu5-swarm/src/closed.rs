//! The closed box of the worker. It has the network and one folder, and nothing else of the owner. If the system does not
//! give this, the worker does not start.

use std::path::Path;

use n3xu5_swarm_base::quic::Failure;

/// Linux: Landlock for files, and a short list of the calls to the system that the worker can make. Both hold for this
/// thread and all that it starts, so this comes before any other thread.
#[cfg(target_os = "linux")]
pub fn close(folder: &Path) -> Result<(), Failure> {
    use landlock::{
        ABI, Access as _, AccessFs, CompatLevel, Compatible as _, PathBeneath, PathFd, Ruleset,
        RulesetAttr as _, RulesetCreatedAttr as _, RulesetStatus, Scope, path_beneath_rules,
    };
    use seccompiler::{SeccompAction, SeccompFilter};

    // Programs' libraries, the certificates, the clock. No home, no other process, and nothing of the desktop.
    let system = [
        "/usr",
        "/lib",
        "/lib64",
        "/etc",
        "/dev/urandom",
        "/dev/null",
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

    // "There is no such call" for all others: then a library takes an older way, if it has one.
    let filter = SeccompFilter::new(
        calls()?,
        SeccompAction::Errno(libc::ENOSYS as u32),
        SeccompAction::Allow,
        std::env::consts::ARCH.try_into()?,
    )?;
    let program: seccompiler::BpfProgram = filter.try_into()?;
    seccompiler::apply_filter(&program)?;
    Ok(())
}

/// What a program needs to read and write in its folder, to use the network, and to have threads. Not here, for example: to
/// start a program or a second process, to change who can open a file, `io_uring`, which does all calls again in its own
/// way, new namespaces, and signals to other programs.
#[cfg(target_os = "linux")]
fn calls() -> Result<std::collections::BTreeMap<i64, Vec<seccompiler::SeccompRule>>, Failure> {
    use seccompiler::{SeccompCmpArgLen, SeccompCmpOp, SeccompCondition, SeccompRule};

    #[rustfmt::skip]
    let free = [
        // Files. Landlock says which.
        libc::SYS_openat, libc::SYS_close, libc::SYS_read, libc::SYS_write, libc::SYS_readv, libc::SYS_writev,
        libc::SYS_pread64, libc::SYS_pwrite64, libc::SYS_lseek, libc::SYS_fstat, libc::SYS_newfstatat, libc::SYS_statx,
        libc::SYS_getdents64, libc::SYS_mkdirat, libc::SYS_unlinkat, libc::SYS_renameat, libc::SYS_renameat2,
        libc::SYS_ftruncate, libc::SYS_fsync, libc::SYS_fdatasync, libc::SYS_faccessat, libc::SYS_faccessat2,
        libc::SYS_readlinkat, libc::SYS_getcwd, libc::SYS_dup, libc::SYS_dup3, libc::SYS_fcntl, libc::SYS_flock,
        libc::SYS_fadvise64,
        // Memory, threads and time.
        libc::SYS_mmap, libc::SYS_munmap, libc::SYS_mremap, libc::SYS_mprotect, libc::SYS_madvise, libc::SYS_brk,
        libc::SYS_futex, libc::SYS_set_robust_list, libc::SYS_rseq, libc::SYS_sched_yield, libc::SYS_membarrier,
        libc::SYS_sched_getaffinity, libc::SYS_exit, libc::SYS_exit_group, libc::SYS_restart_syscall,
        libc::SYS_rt_sigaction, libc::SYS_rt_sigprocmask, libc::SYS_rt_sigreturn, libc::SYS_sigaltstack,
        libc::SYS_nanosleep, libc::SYS_clock_nanosleep, libc::SYS_clock_gettime, libc::SYS_clock_getres,
        libc::SYS_gettimeofday, libc::SYS_getrandom,
        // What it is, and what the computer is.
        libc::SYS_getpid, libc::SYS_gettid, libc::SYS_getuid, libc::SYS_geteuid, libc::SYS_getgid, libc::SYS_getegid,
        libc::SYS_uname, libc::SYS_sysinfo,
        // The network. A pair of sockets reaches only this process.
        libc::SYS_bind, libc::SYS_connect, libc::SYS_sendto, libc::SYS_sendmsg, libc::SYS_sendmmsg, libc::SYS_recvfrom,
        libc::SYS_recvmsg, libc::SYS_recvmmsg, libc::SYS_getsockname, libc::SYS_getpeername, libc::SYS_getsockopt,
        libc::SYS_setsockopt, libc::SYS_shutdown, libc::SYS_socketpair, libc::SYS_epoll_create1, libc::SYS_epoll_ctl,
        libc::SYS_epoll_pwait, libc::SYS_epoll_pwait2, libc::SYS_eventfd2, libc::SYS_pipe2, libc::SYS_ppoll,
    ];
    #[cfg(target_arch = "x86_64")]
    #[rustfmt::skip]
    let older = [
        libc::SYS_open, libc::SYS_stat, libc::SYS_lstat, libc::SYS_access, libc::SYS_readlink, libc::SYS_mkdir,
        libc::SYS_unlink, libc::SYS_rmdir, libc::SYS_rename, libc::SYS_epoll_wait, libc::SYS_poll, libc::SYS_time,
    ];
    #[cfg(target_arch = "aarch64")]
    let older: [i64; 0] = [];

    let when = |argument, length, how, value: u64| -> Result<SeccompRule, Failure> {
        let one = SeccompCondition::new(argument, length, how, value)?;
        Ok(SeccompRule::new(vec![one])?)
    };
    let is = |argument, value| when(argument, SeccompCmpArgLen::Dword, SeccompCmpOp::Eq, value);
    let thread = libc::CLONE_THREAD as u64;
    let some = [
        // A thread, and no other process.
        (
            libc::SYS_clone,
            vec![when(
                0,
                SeccompCmpArgLen::Qword,
                SeccompCmpOp::MaskedEq(thread),
                thread,
            )?],
        ),
        // The internet, and the question which connections there are. No socket to the programs of the desktop.
        (
            libc::SYS_socket,
            vec![
                is(0, libc::AF_INET as u64)?,
                is(0, libc::AF_INET6 as u64)?,
                is(0, libc::AF_NETLINK as u64)?,
            ],
        ),
        (
            libc::SYS_ioctl,
            vec![is(1, libc::FIONBIO)?, is(1, libc::FIONREAD)?],
        ),
        (libc::SYS_prctl, vec![is(0, libc::PR_SET_NAME as u64)?]),
        // Its own limits, and the end of itself.
        (libc::SYS_prlimit64, vec![is(0, 0)?]),
        (
            libc::SYS_tgkill,
            vec![is(0, u64::from(std::process::id()))?],
        ),
    ];
    let all = free.into_iter().chain(older).map(|call| (call, vec![]));
    Ok(all.chain(some).collect())
}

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

#[cfg(all(test, target_os = "linux"))]
mod tests {
    /// `tests/closed.rs` tries most of them. These need `unsafe` to try.
    #[test]
    fn the_calls_that_go_round_the_others_are_not_in_the_list() {
        let calls = super::calls().unwrap();
        for call in [
            libc::SYS_io_uring_setup,
            libc::SYS_io_uring_enter,
            libc::SYS_io_uring_register,
            libc::SYS_execve,
            libc::SYS_execveat,
            libc::SYS_clone3,
            libc::SYS_ptrace,
            libc::SYS_process_vm_readv,
            libc::SYS_process_vm_writev,
            libc::SYS_pidfd_getfd,
            libc::SYS_bpf,
            libc::SYS_setsid,
            libc::SYS_truncate,
            libc::SYS_unshare,
            libc::SYS_setns,
            libc::SYS_mount,
            libc::SYS_setxattr,
            libc::SYS_utimensat,
        ] {
            assert!(!calls.contains_key(&call), "{call}");
        }
    }
}
