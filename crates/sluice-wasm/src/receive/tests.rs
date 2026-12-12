//! A tab's receive against the native build, on the host: a native send of a folder, and the tab's
//! receive of its ticket into writers in memory. The tab's side is the code the page runs, with
//! the sender's direct addresses on loopback in place of a relay, which only a browser needs.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use iroh::{Endpoint, RelayMode, address_lookup::MemoryLookup, endpoint::presets};
use sluice_core::{
    Home,
    engine::{Congestion, Keep, Outgoing, RelayModeChoice, prepare_send_paths},
};
use tempfile::TempDir;

use super::{CANCELLED, Received, Sink, Summary, receive_into};
use crate::send::tests::{bytes, tree};
use crate::{Bad, hash, pq, sender_id, ticket::parts};

/// Writers in memory, which check that every write lands where the last one ended.
#[derive(Default)]
struct Memory {
    summary: Option<Summary>,
    files: BTreeMap<String, Vec<u8>>,
    closed: Vec<String>,
    /// Whether to go on at the start.
    decline: bool,
    /// Cancels after this many writes.
    cancel_after: Option<usize>,
    writes: usize,
    last_progress: Option<(u64, u64)>,
}

impl Sink for Memory {
    type File = String;

    async fn start(&mut self, summary: &Summary) -> Result<bool, Bad> {
        self.summary = Some(summary.clone());
        Ok(!self.decline)
    }

    async fn open(&mut self, path: &str, size: u64) -> Result<String, Bad> {
        assert!(
            self.files
                .insert(path.to_string(), Vec::with_capacity(size as usize))
                .is_none(),
            "{path} is opened once"
        );
        Ok(path.to_string())
    }

    async fn write(&mut self, file: &String, bytes: Vec<u8>, offset: u64) -> Result<(), Bad> {
        let written = self.files.get_mut(file).expect("the file is open");
        assert_eq!(written.len() as u64, offset, "{file}");
        written.extend_from_slice(&bytes);
        self.writes += 1;
        Ok(())
    }

    async fn close(&mut self, file: String) -> Result<(), Bad> {
        self.closed.push(file);
        Ok(())
    }

    fn progress(&mut self, done: u64, total: u64, _file: &str) {
        self.last_progress = Some((done, total));
    }

    fn cancelled(&self) -> bool {
        self.cancel_after.is_some_and(|after| self.writes >= after)
    }
}

/// A native send of `paths`, serving until one receiver has everything.
async fn native_send(dir: &Path, paths: &[PathBuf]) -> (Outgoing, String) {
    let home = Home::open(&dir.join("home")).unwrap();
    let mut outgoing = prepare_send_paths(
        &home,
        paths,
        RelayModeChoice::Disabled,
        Congestion::Cubic,
        None,
        None,
    )
    .await
    .unwrap();
    outgoing.reserve(Keep::One);
    let ticket = outgoing.ticket.encode();
    (outgoing, ticket)
}

/// The tab's receive of `ticket` into `sink`, dialling the sender at `addr`.
async fn tab_receive(
    ticket: &str,
    addr: iroh::EndpointAddr,
    sink: &mut Memory,
) -> Result<Received, Bad> {
    let parts = parts(ticket).unwrap();
    assert_eq!(parts.layout, "collection");
    let lookup = MemoryLookup::new();
    lookup.add_endpoint_info(addr);
    let endpoint = Endpoint::builder(presets::Empty)
        .crypto_provider(pq::provider())
        .relay_mode(RelayMode::Disabled)
        .address_lookup(lookup)
        .bind()
        .await
        .unwrap();
    let sender = sender_id(&parts.sender).unwrap();
    let root = hash(&parts.root).unwrap();
    let outcome = receive_into(&endpoint, sender, root, parts.size, sink).await;
    endpoint.close().await;
    outcome
}

/// A tab receives a native send of a folder tree: every file's bytes, packed ones split back into
/// their own writers, under the paths the manifest names, and the summary before any of it.
#[tokio::test]
async fn a_tab_receives_a_native_folder() {
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("source");
    fs::create_dir(&source).unwrap();
    let paths = tree(&source);
    let (outgoing, ticket) = native_send(dir.path(), &paths).await;
    let addr = outgoing.provider.addr();
    let events = tokio::sync::mpsc::unbounded_channel().0;
    let serving = tokio::spawn(async move { outgoing.serve(Keep::One, &events).await });

    let mut sink = Memory::default();
    let received = tab_receive(&ticket, addr, &mut sink).await.unwrap();

    let expected = [
        "notes.md",
        "photos/2026/big.bin",
        "photos/2026/empty",
        "photos/2026/june/c.bin",
        "photos/a.txt",
        "photos/same.txt",
    ];
    assert_eq!(received.files, expected.len() as u64);
    let summary = sink.summary.as_ref().unwrap();
    let mut listed: Vec<&str> = summary
        .files
        .iter()
        .map(|(path, _)| path.as_str())
        .collect();
    listed.sort_unstable();
    assert_eq!(listed, expected);
    assert_eq!(summary.bytes, received.bytes);
    for path in expected {
        let on_disk = fs::read(source.join(path)).unwrap();
        assert_eq!(sink.files[path], on_disk, "{path}");
    }
    let mut closed = sink.closed.clone();
    closed.sort_unstable();
    assert_eq!(closed, expected);
    assert_eq!(sink.last_progress, Some((received.bytes, received.bytes)));
    assert_eq!(pq::Probe::tab().agreed(), Some(pq::HYBRID_NAME));

    serving.await.unwrap().unwrap();
}

/// A receive the person declines at the summary opens no file, and one the page cancels stops
/// before its next window.
#[tokio::test]
async fn a_declined_or_cancelled_receive_stops() {
    let dir = TempDir::new().unwrap();
    let source = dir.path().join("source");
    fs::create_dir(&source).unwrap();
    let big = source.join("big.bin");
    fs::write(&big, bytes(20 << 20, 4)).unwrap();
    let (outgoing, ticket) = native_send(dir.path(), std::slice::from_ref(&big)).await;
    let addr = outgoing.provider.addr();

    let mut declined = Memory {
        decline: true,
        ..Memory::default()
    };
    let refused = tab_receive(&ticket, addr.clone(), &mut declined)
        .await
        .unwrap_err();
    assert_eq!(refused.0, CANCELLED);
    assert_eq!(declined.summary.unwrap().bytes, 20 << 20);
    assert!(declined.files.is_empty());

    let mut cancelled = Memory {
        cancel_after: Some(1),
        ..Memory::default()
    };
    let refused = tab_receive(&ticket, addr, &mut cancelled)
        .await
        .unwrap_err();
    assert_eq!(refused.0, CANCELLED);
    assert_eq!(cancelled.writes, 1);
    assert_eq!(
        cancelled.files["big.bin"].len() as u64,
        crate::fetch::WINDOW
    );

    outgoing.provider.shutdown().await.unwrap();
}
