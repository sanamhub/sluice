//! The routes a client's net report reads beside `/relay`, served on plain HTTP as `iroh-relay`'s
//! own server serves them: without `/ping` a relay with no TLS was never chosen as a home relay.
#![allow(clippy::unwrap_used)]

use std::io::{Read, Write};

use sluice_relay::config::Config;

/// The raw head of one GET, read with a blocking socket so the test needs no HTTP client.
fn get(addr: std::net::SocketAddr, path: &str) -> String {
    let mut stream = std::net::TcpStream::connect(addr).unwrap();
    write!(
        stream,
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n"
    )
    .unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).unwrap();
    answer
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_plain_relay_answers_the_probes_a_net_report_makes() {
    let config =
        Config::parse("enable_metrics = false\nhttp_bind_addr = \"127.0.0.1:0\"\n").unwrap();
    let running = sluice_relay::server::start(config, None).await.unwrap();
    let addr = running.addr;
    let (ping, check) =
        tokio::task::spawn_blocking(move || (get(addr, "/ping"), get(addr, "/generate_204")))
            .await
            .unwrap();
    assert!(ping.starts_with("HTTP/1.1 200"), "{ping}");
    // A tab's report fetches it from another origin.
    assert!(
        ping.to_ascii_lowercase()
            .contains("access-control-allow-origin: *"),
        "{ping}"
    );
    assert!(check.starts_with("HTTP/1.1 204"), "{check}");
    running.shutdown().await.unwrap();
}
