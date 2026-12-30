//! What an upload holds in memory doesn't grow with it (queue row 89). Alone in its binary, since
//! it measures the whole process. `UPLOAD_MIB=2048 cargo test --release -p n3xu5-web --test
//! upload_memory -- --nocapture` is the row's own measure, 2 GiB; it needs that much disk.

mod common;

use common::COOP;
use common::on_disk::*;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

/// The most resident memory this process has held since [`reset`], in KiB.
fn peak() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|l| l.starts_with("VmHWM:")).unwrap();
    line.split_whitespace().nth(1).unwrap().parse().unwrap()
}

/// Forget the peak so far, and what is held now.
fn reset() -> u64 {
    std::fs::write("/proc/self/clear_refs", "5").unwrap();
    peak()
}

/// `head`, then `body` bytes; the answer's head, and how many bytes came after it.
async fn ask(addr: std::net::SocketAddr, head: String, mut body: usize) -> (String, usize) {
    let mut c = tokio::net::TcpStream::connect(addr).await.unwrap();
    let head = format!(
        "{head}\r\nhost: {COOP}\r\norigin: https://{COOP}\r\ncookie: n3xu5_session=bob\r\nconnection: close\r\n\r\n"
    );
    c.write_all(head.as_bytes()).await.unwrap();
    let piece = vec![7u8; 256 * 1024];
    while body > 0 {
        let n = body.min(piece.len());
        c.write_all(&piece[..n]).await.unwrap();
        body -= n;
    }
    let mut buf = vec![0u8; 256 * 1024];
    let (mut answer, mut after) = (Vec::new(), None);
    loop {
        let n = c.read(&mut buf).await.unwrap();
        if n == 0 {
            let head = String::from_utf8_lossy(&answer).into_owned();
            return (head, after.unwrap_or(0));
        }
        if let Some(count) = &mut after {
            *count += n;
            continue;
        }
        answer.extend_from_slice(&buf[..n]);
        if let Some(i) = answer.windows(4).position(|w| w == b"\r\n\r\n") {
            after = Some(answer.len() - i - 4);
        }
    }
}

#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_big_file_goes_up_and_comes_down_in_little_memory() {
    let mib: usize = std::env::var("UPLOAD_MIB").map_or(300, |v| v.parse().unwrap());
    let size = mib << 20;
    let b = on_disk("", &format!("max_upload_bytes = {size}"), "").await;
    let addr = b.serve().await;
    // Everything a first request sets up is there before measuring.
    let path = "/api/files?name=AAAAAAAAAAAAAAAAAAAAAAAA";
    let small = format!("POST {path} HTTP/1.1\r\ncontent-length: 64");
    let (answer, _) = ask(addr, small, 64).await;
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");

    let before = reset();
    let t = std::time::Instant::now();
    let big = format!("POST {path} HTTP/1.1\r\ncontent-length: {size}");
    let (answer, _) = ask(addr, big, size).await;
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    let up = peak() - before;
    println!(
        "{mib} MiB up: {up} KiB more held at most, {:?}",
        t.elapsed()
    );

    let before = reset();
    let (answer, came) = ask(addr, "GET /api/files/dl?id=2 HTTP/1.1".into(), 0).await;
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    assert_eq!(came, size);
    let down = peak() - before;
    println!("{mib} MiB down: {down} KiB more held at most");
    assert!(
        up < 50 * 1024 && down < 50 * 1024,
        "{up} KiB up, {down} KiB down"
    );
}
