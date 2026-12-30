//! What a worker can still do in its closed box, if somebody breaks it. The box holds for one thread here, so the rest
//! of the test is outside.
#![cfg(target_os = "linux")]

use std::io::ErrorKind::PermissionDenied;
use std::net::UdpSocket;
use std::os::unix::net::UnixDatagram;

use n3xu5_swarm::closed::close;

#[test]
fn the_worker_has_one_folder_and_the_network_and_nothing_else() {
    let dir = std::env::temp_dir().join(format!("n3xu5-closed-{}", std::process::id()));
    let (folder, home) = (dir.join("swarm"), dir.join("home"));
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::create_dir_all(&home).unwrap();
    std::fs::write(home.join("diary"), "secret").unwrap();
    let (f, h) = (folder.clone(), home.clone());
    let inside = std::thread::spawn(move || {
        close(&f).unwrap();
        // Its own folder: all.
        std::fs::write(f.join("a.part"), "x").unwrap();
        std::fs::rename(f.join("a.part"), f.join("a")).unwrap();
        assert_eq!(std::fs::read_to_string(f.join("a")).unwrap(), "x");
        std::fs::remove_file(f.join("a")).unwrap();
        // The owner's files: no reading, no list of names, no writing. A way out through a link neither.
        let no = |r: std::io::Result<()>| assert_eq!(r.unwrap_err().kind(), PermissionDenied);
        no(std::fs::read(h.join("diary")).map(drop));
        no(std::fs::read_dir(&h).map(drop));
        no(std::fs::write(h.join("new"), "x"));
        no(std::fs::write(std::env::temp_dir().join("n3xu5-out"), "x"));
        no(std::fs::remove_file(h.join("diary")));
        std::os::unix::fs::symlink(&h, f.join("link")).unwrap();
        no(std::fs::read(f.join("link/diary")).map(drop));
        std::fs::remove_file(f.join("link")).unwrap();
        // What another program of the owner has in memory.
        no(std::fs::read(format!(
            "/proc/{}/environ",
            std::os::unix::process::parent_id()
        ))
        .map(drop));
        // Other programs: it cannot start one, and cannot talk to those of the desktop.
        no(std::process::Command::new("/bin/true").status().map(drop));
        no(UnixDatagram::unbound().map(drop));
        // It can still do its work: the network, names, certificates, the clock.
        UdpSocket::bind("127.0.0.1:0").unwrap();
        std::fs::read("/etc/hosts").unwrap();
        std::fs::read_dir("/etc/ssl").unwrap();
        std::fs::read_dir("/usr/share").unwrap();
    });
    let done = inside.join();
    std::fs::remove_dir_all(dir).unwrap();
    done.unwrap();
}
