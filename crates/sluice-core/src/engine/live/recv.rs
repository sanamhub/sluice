//! Watching a live stream: every segment is fetched as its frame is accepted, appended to a
//! private file, and the close proves the whole file before it takes its name.

use std::{fs, path::Path, time::Instant};

use sluice_live::Receiver as LogReceiver;
use tokio::{io::AsyncWriteExt, sync::mpsc::UnboundedSender};

mod limits;
mod records;

use super::read_record;

use crate::{
    Error,
    engine::{Event, ReceiveOptions, Received, Receiver, RelayModeChoice, emit, hello, storage},
    ticket::{Body, Ticket},
};
use limits::Bounds;
use records::records;

/// Writes the file a live ticket follows to `options.out`, which is the file's path: a live ticket
/// carries no name. Each segment is written as it verifies, and the file is installed only after
/// the close's root and length match what arrived.
pub async fn receive_live(
    text: &str,
    options: &ReceiveOptions,
    store_root: &Path,
    events: &UnboundedSender<Event>,
) -> Result<Received, Error> {
    let ticket = Ticket::decode(text)?;
    let stream = live_ids(&ticket)?;
    super::super::recv::refuse_expired(&ticket)?;
    let opened = open(&ticket, options, store_root).await?;
    let started = Instant::now();
    emit(
        events,
        Event::Started {
            name: None,
            files: 1,
            bytes: 0,
            congestion: options.congestion,
        },
    );
    let outcome = exchange(&opened, &ticket, stream, options, events).await;
    finish(opened, outcome, options, events, started).await
}

/// What a live ticket names the stream by: its id, the sender's Ed25519 key and, for a version 2
/// stream, the hash of the sender's composite key.
#[derive(Clone, Copy)]
struct LiveIds {
    stream_id: [u8; 16],
    sender_key: [u8; 32],
    key_hash: Option<[u8; 32]>,
}

impl LiveIds {
    /// The log of the version the ticket names, from the opening record. A version 2 ticket reads
    /// only a version 2 stream, so a provider cannot strip the ML-DSA-65 half.
    fn receiver(&self, open: &[u8]) -> Result<LogReceiver, sluice_live::Error> {
        match self.key_hash {
            None => LogReceiver::new(self.stream_id, self.sender_key, open),
            Some(key_hash) => {
                LogReceiver::new_hybrid(self.stream_id, self.sender_key, key_hash, open)
            }
        }
    }
}

/// The stream a live ticket names.
fn live_ids(ticket: &Ticket) -> Result<LiveIds, Error> {
    match ticket.body() {
        Body::Live {
            stream_id,
            sender_key,
            key_hash,
        } => Ok(LiveIds {
            stream_id: *stream_id,
            sender_key: *sender_key,
            key_hash: *key_hash,
        }),
        Body::Static { .. } => Err(Error::Policy("this ticket is not live".to_string())),
        Body::Pairing { .. } => Err(Error::Policy("this ticket is not live".to_string())),
    }
}

/// The socket, the store in its folder, and the private folder the file is written in. They are
/// declared in the order they have to go: the store is closed before its folder is removed.
struct Opened {
    receiver: Receiver,
    store: storage::TempStore,
    file_tmp: storage::Temp,
}

/// Opens everything a live receive needs, refusing a target that is a folder or a link first.
async fn open(
    ticket: &Ticket,
    options: &ReceiveOptions,
    store_root: &Path,
) -> Result<Opened, Error> {
    check_target(&options.out, options.force)?;
    let parent = limits::parent_of(&options.out);
    fs::create_dir_all(&parent).map_err(|e| storage::policy_path("create", &parent, e))?;
    let relay = ticket.relay_url().map_or(RelayModeChoice::Disabled, |url| {
        RelayModeChoice::Url(url.to_string())
    });
    let receiver = Receiver::open(relay, options.congestion).await?;
    let file_tmp = match storage::temp_dir(&parent) {
        Ok(tmp) => tmp,
        Err(e) => {
            let _ = receiver.shutdown().await;
            return Err(e);
        }
    };
    match storage::TempStore::open(store_root, storage::Collector::On).await {
        Ok(store) => Ok(Opened {
            receiver,
            store,
            file_tmp,
        }),
        Err(e) => {
            let _ = receiver.shutdown().await;
            file_tmp.remove_now().await;
            Err(Error::Storage(format!(
                "cannot open a temporary store: {}",
                crate::plain(&e)
            )))
        }
    }
}

/// Closes the socket and the store on every path, removes both folders, and reports the file only
/// when the transfer closed cleanly.
async fn finish(
    opened: Opened,
    outcome: Result<u64, Error>,
    options: &ReceiveOptions,
    events: &UnboundedSender<Event>,
    started: Instant,
) -> Result<Received, Error> {
    let endpoint = opened.receiver.shutdown().await;
    // Closes the store and then removes the folder it lives in.
    let closed = opened.store.close().await;
    opened.file_tmp.remove_now().await;
    let bytes = outcome?;
    if endpoint.is_err() || closed.is_err() {
        return Err(Error::Storage(
            "the file is in place but the transfer did not close cleanly".to_string(),
        ));
    }
    emit(events, Event::Verified { bytes });
    emit(
        events,
        Event::Done {
            bytes,
            seconds: started.elapsed().as_secs_f64(),
        },
    );
    Ok(Received {
        path: options.out.clone(),
        bytes,
        files: 1,
        delta: None,
    })
}

/// A live ticket has no name, so the output is the file itself. A folder is refused, and so is a
/// link, which a later write must never go through.
fn check_target(target: &Path, force: bool) -> Result<(), Error> {
    if target.exists() && target.is_dir() {
        return Err(Error::Policy(format!(
            "a live ticket carries no file name, so --out must name the file to write; {} is a \
             folder",
            target.display()
        )));
    }
    let Ok(meta) = fs::symlink_metadata(target) else {
        return Ok(());
    };
    if meta.file_type().is_symlink() {
        return Err(Error::Policy(format!(
            "{} is a link; a live file is never written through one",
            target.display()
        )));
    }
    if !force {
        return Err(storage::clash(target));
    }
    Ok(())
}

/// The record stream and the log of one live ticket: the greeting proves the provider serves live
/// content, and the opening record names the stream this ticket is for.
async fn open_stream(
    opened: &Opened,
    ticket: &Ticket,
    stream: LiveIds,
    events: &UnboundedSender<Event>,
) -> Result<(iroh::endpoint::RecvStream, LogReceiver), Error> {
    let conn = opened.receiver.connect(ticket, events.clone()).await?;
    let (theirs, _send, mut recv) = hello::greet_stream(&conn)
        .await
        .map_err(|e| Error::Network(format!("the greeting failed: {}", crate::plain(&e))))?;
    if !theirs.both(&hello::Hello::ours(), hello::CAP_LIVE) {
        return Err(Error::Policy(
            "the provider does not serve live content".to_string(),
        ));
    }
    let open = read_record(&mut recv).await?;
    let log = stream.receiver(&open).map_err(|e| {
        Error::Verify(format!(
            "the live stream did not open: {}",
            crate::plain(&e)
        ))
    })?;
    Ok((recv, log))
}

async fn exchange(
    opened: &Opened,
    ticket: &Ticket,
    stream: LiveIds,
    options: &ReceiveOptions,
    events: &UnboundedSender<Event>,
) -> Result<u64, Error> {
    let incoming = opened.file_tmp.path().join("incoming");
    let (mut recv, mut log) = open_stream(opened, ticket, stream, events).await?;
    let blobs = opened
        .receiver
        .connect_static(ticket, events.clone())
        .await?;
    let mut file = tokio::fs::File::create(&incoming)
        .await
        .map_err(|e| storage::storage("create", &incoming, e))?;
    let mut hasher = blake3::Hasher::new();
    let bounds = Bounds::new(options, opened.store.path());
    let outcome = records(
        &mut log,
        &mut recv,
        opened.store.store(),
        &blobs,
        &mut file,
        &mut hasher,
        &bounds,
        options.rate.as_deref(),
        events,
    )
    .await;
    // Whatever arrived is flushed before anything is installed or reported: a stream stopped by the
    // size bound keeps the bytes it wrote, so they have to be on disk first.
    let flushed = flush(&mut file, &incoming).await;
    match outcome {
        Ok(total) => {
            flushed?;
            storage::install(&incoming, &options.out, options.force)?;
            Ok(total)
        }
        Err(stop) => {
            if stop.keep {
                // The bytes that arrived are the start of the file, so they take its name; the
                // temporary store around them is removed either way.
                let _ = flushed;
                let _ = storage::install(&incoming, &options.out, options.force);
            }
            Err(stop.error)
        }
    }
}

/// Flushes and syncs what was written, so an installed prefix is on disk.
async fn flush(file: &mut tokio::fs::File, incoming: &Path) -> Result<(), Error> {
    file.flush()
        .await
        .map_err(|e| storage::storage("write", incoming, e))?;
    file.sync_all()
        .await
        .map_err(|e| storage::storage("sync", incoming, e))
}
