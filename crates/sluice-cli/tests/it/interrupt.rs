//! A receive or an inspection that is interrupted: the private temporary store it made is removed,
//! and the command ends as cancelled rather than as a failure.
//!
//! The interrupt is sent as `SIGINT`, which a test can deliver on Unix only; on Windows a process
//! cannot raise a console control event in another process without a console of its own.

use crate::common::{EXE, start_in};
use std::{
    process::{Command, Stdio},
    time::{Duration, Instant},
};

/// A sender that accepts the connection and answers nothing, which keeps `inspect` reading the
/// manifest long enough to interrupt it.
#[derive(Debug)]
struct Silent;

impl iroh::protocol::ProtocolHandler for Silent {
    async fn accept(
        &self,
        conn: iroh::endpoint::Connection,
    ) -> Result<(), iroh::protocol::AcceptError> {
        let _ = conn.closed().await;
        Ok(())
    }
}

/// An endpoint on loopback whose one handler is [`Silent`], with the ticket that dials it. The
/// router sets the endpoint's ALPNs when it is spawned and starts the accept loop on the runtime,
/// so it is spawned on that runtime and before the ticket is used.
fn silent_sender(
    runtime: &tokio::runtime::Runtime,
) -> (iroh::Endpoint, iroh::protocol::Router, String) {
    use sluice_core::ticket::{Body, Format, Ticket};

    runtime.block_on(async {
        let endpoint = iroh::Endpoint::builder(iroh::endpoint::presets::Minimal)
            .relay_mode(iroh::RelayMode::Disabled)
            .bind_addr((std::net::Ipv4Addr::LOCALHOST, 0))
            .expect("a loopback address")
            .bind()
            .await
            .expect("bind the sender");
        let router = iroh::protocol::Router::builder(endpoint.clone())
            .accept(iroh_blobs::ALPN, Silent)
            .spawn();
        let id = *endpoint.id().as_bytes();
        let direct = endpoint
            .bound_sockets()
            .into_iter()
            .find(|addr| addr.is_ipv4())
            .expect("no IPv4 socket");
        let ticket = Ticket::new(
            id,
            vec![direct],
            None,
            None,
            // A hash sequence that is never served: the handler never writes a byte.
            Body::Static {
                root: [3; 32],
                size: 0,
                format: Format::HashSequence,
            },
        )
        .expect("a ticket");
        (endpoint, router, ticket.encode())
    })
}

/// The entries of `dir` whose names start with `prefix`.
fn entries(dir: &std::path::Path, prefix: &str) -> Vec<std::path::PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(prefix))
        })
        .collect()
}

/// Waits until `check` returns a non-empty result, or fails the test naming what was awaited.
fn wait_for<T>(what: &str, mut check: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(found) = check() {
            return found;
        }
        assert!(Instant::now() < deadline, "{what} never happened");
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// A receive killed with Ctrl-C leaves its temporary store behind only if nobody removes it, so the
/// interrupt handler drops the future and the folder goes with it. The partial store of a file
/// receive is beside the output and stays, for a later run to continue.
#[cfg(unix)]
#[test]
fn an_interrupted_receive_removes_the_temporary_store_it_made() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("big.bin");
    std::fs::write(&file, crate::common::data(32 << 20, 9)).unwrap();
    let (sender, ticket) = start_in(
        dir.path(),
        &dir.path().join("home"),
        &["big.bin", "--expires", "1h", "--limit-rate", "4M"],
    );
    let recv_home = dir.path().join("recv-home");
    let mut child = Command::new(EXE)
        .env("SLUICE_HOME", &recv_home)
        .args(["recv", &ticket, "--out", "-", "--limit-rate", "1M"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start recv");

    // The temporary store is made once the transfer starts fetching, and it is big enough that the
    // cap keeps the receive running long enough to interrupt it.
    let tmp = recv_home.join("tmp");
    wait_for("a temporary store", || {
        let found = entries(&tmp, ".sluice-tmp-");
        (!found.is_empty()).then_some(found)
    });
    let status = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .expect("send the interrupt");
    assert!(status.success(), "{status:?}");
    let status = child.wait().expect("wait for recv");
    assert_eq!(status.code(), Some(130), "the exit code of an interrupt");

    // The interrupt drops the receive, so the folder it made is removed before the process ends.
    wait_for("the temporary store to be removed", || {
        entries(&tmp, ".sluice-tmp-").is_empty().then_some(())
    });
    drop(sender);
}

/// `inspect` reads the manifest into a throwaway store under the home's `tmp`. An interrupt while it
/// waits for that manifest ends the command as cancelled, and the store goes before the process
/// ends rather than staying for the next command's sweep.
#[cfg(unix)]
#[test]
fn an_interrupted_inspect_removes_the_temporary_store_it_made() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("inspect-home");
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .expect("a runtime");
    let (_sender, router, ticket) = silent_sender(&runtime);

    let mut child = Command::new(EXE)
        .env("SLUICE_HOME", &home)
        .args(["inspect", &ticket])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("start inspect");
    let tmp = home.join("tmp");
    wait_for("the temporary store", || {
        (!entries(&tmp, ".sluice-tmp-").is_empty()).then_some(())
    });
    let status = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .expect("send the interrupt");
    assert!(status.success(), "{status:?}");
    let status = child.wait().expect("wait for inspect");
    assert_eq!(status.code(), Some(130), "the exit code of an interrupt");

    wait_for("the temporary store to be removed", || {
        entries(&tmp, ".sluice-tmp-").is_empty().then_some(())
    });
    runtime
        .block_on(router.shutdown())
        .expect("close the sender");
}

/// A send without `--keep` waits for one download, so Ctrl+C before it means the send did not
/// finish: it ends as cancelled, not as a success a script would take for a delivery.
#[test]
fn an_interrupted_send_with_no_download_is_cancelled() {
    use std::io::{BufRead, BufReader};

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("a.bin"), crate::common::data(1024, 2)).unwrap();
    let mut child = Command::new(EXE)
        .env("SLUICE_HOME", dir.path().join("home"))
        .current_dir(dir.path())
        .args(["send", "a.bin", "--expires", "1h"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("start send");
    let mut ticket = String::new();
    BufReader::new(child.stdout.as_mut().unwrap())
        .read_line(&mut ticket)
        .expect("read the ticket");
    assert!(ticket.starts_with("sluice1"), "{ticket:?}");
    // The handler is installed when serving starts, a moment after the ticket is printed.
    std::thread::sleep(Duration::from_secs(1));

    let status = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .expect("send the interrupt");
    assert!(status.success(), "{status:?}");
    let status = child.wait().expect("wait for send");
    assert_eq!(status.code(), Some(130), "the exit code of an interrupt");
}
