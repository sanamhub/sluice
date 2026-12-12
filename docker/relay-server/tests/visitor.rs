//! `[visitor]` on a running relay: an IP holds at most its connections at once, and once its
//! connections have moved the window's bytes it is cut off and refused, while another IP is not.
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};

use sluice_relay::config::Config;

fn config(connections: u32, bytes: u64) -> Config {
    Config::parse(&format!(
        "enable_metrics = false\nhttp_bind_addr = \"127.0.0.1:0\"\n\n[visitor]\n\
         connections_per_ip = {connections}\nbytes_per_ip = {bytes}\nwindow_seconds = 600\n"
    ))
    .unwrap()
}

/// One `/ping` on `stream`, kept alive; `None` when the relay closed the connection.
fn ping(stream: &mut TcpStream, addr: SocketAddr) -> Option<String> {
    write!(stream, "GET /ping HTTP/1.1\r\nHost: {addr}\r\n\r\n").ok()?;
    let mut answer = Vec::new();
    let mut byte = [0u8; 1];
    // The answer has no body, so it ends at the blank line.
    while !answer.ends_with(b"\r\n\r\n") {
        match stream.read(&mut byte) {
            Ok(1) => answer.push(byte[0]),
            _ => return None,
        }
    }
    Some(String::from_utf8(answer).unwrap())
}

fn connect(addr: SocketAddr) -> TcpStream {
    let stream = TcpStream::connect(addr).unwrap();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    stream
}

/// Retries `check` for up to 10 s, since a closed connection gives its place back a moment later.
fn eventually(mut check: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + Duration::from_secs(10);
    while Instant::now() < end {
        if check() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ip_holds_at_most_its_connections() {
    let running = sluice_relay::server::start(config(1, 1 << 20), None)
        .await
        .unwrap();
    let addr = running.addr;
    tokio::task::spawn_blocking(move || {
        let mut first = connect(addr);
        assert!(ping(&mut first, addr).unwrap().starts_with("HTTP/1.1 200"));
        let mut second = connect(addr);
        assert!(
            ping(&mut second, addr).is_none(),
            "a second connection is refused"
        );
        drop(first);
        assert!(eventually(|| ping(&mut connect(addr), addr).is_some()));
    })
    .await
    .unwrap();
    running.shutdown().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ip_that_spent_its_bytes_is_cut_off_and_refused() {
    let running = sluice_relay::server::start(config(4, 2000), None)
        .await
        .unwrap();
    let addr = running.addr;
    tokio::task::spawn_blocking(move || {
        let mut stream = connect(addr);
        let mut answered = 0;
        while ping(&mut stream, addr).is_some() {
            answered += 1;
            assert!(answered < 100, "the budget never ran out");
        }
        // A ping and its answer are over 100 bytes, so 2000 bytes are at most 20 of them.
        assert!((1..20).contains(&answered), "{answered}");
        assert!(ping(&mut connect(addr), addr).is_none());
    })
    .await
    .unwrap();
    running.shutdown().await.unwrap();
}
