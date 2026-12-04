//! A ticket from the receiver's side: prove the sequence and the manifest, check every destination
//! before the first content request, then write the tree into a per-transfer store beside it.

mod claim;
mod content;
mod finish;
mod plan;
mod spread;
mod write;

use claim::{claim_store, hex, read_manifest};
use finish::{announce, close_content, did_not_close, finished, keeps_store, single_path};
pub(super) use plan::check_one;
pub(in crate::engine) use plan::{check_promised, choose, size_overflow, totals};
pub(super) use write::write_range;

use std::{fs, path::PathBuf, time::Instant};

use iroh_blobs::{Hash, store::fs::FsStore};
use tokio::sync::mpsc::UnboundedSender;

use super::{
    Congestion, Event, Pins, Receiver, RelayModeChoice, Selection, emit, fetch, receipts, storage,
};
use crate::{
    Error,
    manifest::{Limits, Manifest, parse_sequence},
    receipt::Receipt,
    ticket::{Body, Format, Ticket},
};

use content::Session;
use plan::Plan;

/// The top-level rules of a receive, as a decision that touches no file system: whether `name` (a
/// path from a manifest) is allowed to be written at the top of the output folder. `Err("hidden")`
/// is a hidden name the user did not allow, and `Err("clash")` a name already there.
///
/// # Examples
///
/// ```
/// use sluice_core::engine::top_level_rule;
///
/// assert!(top_level_rule("proj", false, false, false, false).is_ok());
/// assert_eq!(top_level_rule(".ssh", false, false, false, false), Err("hidden"));
/// assert_eq!(top_level_rule("proj", true, false, false, false), Err("clash"));
/// assert!(top_level_rule("proj", true, false, true, false).is_ok());
/// assert!(top_level_rule("proj/a", true, false, false, false).is_ok());
/// ```
pub fn top_level_rule(
    name: &str,
    exists: bool,
    allow_hidden: bool,
    replace: bool,
    resume: bool,
) -> Result<(), &'static str> {
    plan::top_level(name, exists, allow_hidden, replace, resume)
}

/// Where and how a receive writes.
#[derive(Clone, Debug)]
pub struct ReceiveOptions {
    /// The folder to write into.
    pub out: PathBuf,
    /// Replace a path that is already there instead of refusing.
    pub force: bool,
    /// Do not restore the modification time.
    pub no_times: bool,
    /// Create symlinks the sender recorded. Off unless the user asked.
    pub links: bool,
    /// Accept a top-level name that starts with a dot. Off unless the user asked.
    pub allow_hidden: bool,
    /// The manifest and sequence limits to apply.
    pub limits: Limits,
    /// Use this many free bytes instead of asking the volume. A test sets it to simulate a full
    /// disk; a real caller leaves it as `None`.
    pub free_bytes: Option<u64>,
    /// The largest file a live receive writes. A stream that would pass it stops with a `Storage`
    /// error and leaves the bytes that arrived. A fixed transfer carries its own size, so this is
    /// only for a live one.
    pub max_size: Option<u64>,
    /// The congestion controller to run.
    pub congestion: Congestion,
    /// The byte rate this command may use. Every receive of the command shares it.
    pub rate: Option<std::sync::Arc<super::Rate>>,
    /// Fail a write after this many bytes, with the error a full disk gives. A test simulates a
    /// disk that fills mid-transfer; a real caller leaves it as `None`.
    pub write_limit: Option<u64>,
    /// How many network failures in a row a receive retries before it gives up. A real caller uses
    /// [crate::queue::MAX_NETWORK_FAILURES]; a test lowers it to reach the end quickly.
    pub max_network_failures: u32,
    /// The entries this receive takes, or `None` for all of them. A selection is matched against the
    /// manifest's paths and can never take anything the sender did not list.
    pub include: Option<Selection>,
    /// Where to write the sender's signed receipt once the content is in place, or `None` to not
    /// ask for one. A receiver asks only when this is set.
    pub receipt: Option<ReceiptTarget>,
    /// A file, or a folder holding files at the paths the ticket names, to rebuild what this receive
    /// fetches from where it can. It is only read. `None` is a receive that never asks a sender
    /// for signatures and moves exactly the bytes it did before.
    pub delta_from: Option<PathBuf>,
    /// How long a receive waits for a signature list before it fetches plainly. A real caller leaves
    /// it as `None`, which is a minute and a second for every 64 MiB of the file; a test shortens
    /// it to reach the end of the wait quickly.
    pub delta_wait: Option<std::time::Duration>,
    /// Tickets of other senders of the same content, fetched from at once (`recv --mirror`).
    pub mirrors: Vec<Ticket>,
}

/// The file a receive writes the sender's receipt to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReceiptTarget {
    /// The file to write. It is not replaced unless the receive was given `--force`.
    pub path: PathBuf,
}

/// What arrived.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Received {
    /// The file that was written, or the output folder for a tree.
    pub path: PathBuf,
    /// The bytes written.
    pub bytes: u64,
    /// How many files were written.
    pub files: u64,
    /// Where the bytes came from, for a receive that was given `delta_from`; `None` otherwise.
    pub delta: Option<super::DeltaReport>,
}

/// Receives what a static ticket names. A folder and a single file take the same path through the
/// manifest, so the checks and the partial store cannot differ between them.
pub async fn receive(
    text: &str,
    options: &ReceiveOptions,
    events: &UnboundedSender<Event>,
) -> Result<Received, Error> {
    receive_checked(text, options, Pins::default(), events).await
}

/// [`receive`] for a caller that opened the output folder, and the folder of a receipt file, by a
/// route it trusts. The folders are checked against `pins` where the receive first opens them by
/// path, so a folder swapped for another in between is refused and nothing is written there.
pub async fn receive_checked(
    text: &str,
    options: &ReceiveOptions,
    pins: Pins,
    events: &UnboundedSender<Event>,
) -> Result<Received, Error> {
    let ticket = Ticket::decode(text)?;
    refuse_expired(&ticket)?;
    let root = static_root(&ticket)?;
    spread::check_mirrors(&ticket, &options.mirrors)?;
    if let Some(target) = &options.receipt {
        // A receipt names a static ticket's root and length. A live stream has neither, and a raw
        // stream's root is not the root a send of a file names.
        if !matches!(
            ticket.body(),
            Body::Static {
                format: Format::HashSequence,
                ..
            }
        ) {
            return Err(Error::Policy(
                "a receipt is written for a static ticket of a file or folder, and not for a raw or \
                 live one"
                    .to_string(),
            ));
        }
        // Before any folder is made, so a refused run leaves nothing behind, and before the
        // check that the receipt's own folder exists, which would fail first for a folder under
        // an `--out` that is not there yet.
        receipts::refuse_under_out(&target.path, &options.out)?;
        receipts::ready(&target.path, options.force)?;
    }
    fs::create_dir_all(&options.out)
        .map_err(|e| storage::policy_path("create", &options.out, e))?;
    super::object::check_pinned(&options.out, pins.out)?;
    // The ticket's size is the sum of the manifest's files, and a manifest that disagrees with it
    // is refused before any content. Checking the room here means a transfer that cannot fit never
    // opens a store, so its refusal leaves nothing behind. A selection takes part of the ticket and
    // may fetch whole packs, so its room is checked once the manifest says what it takes.
    if let Body::Static { size, .. } = ticket.body()
        && options.include.is_none()
    {
        // A delta writes the file once more in the store's work area before it imports it, so the
        // transfer needs room for the largest file as well. The ticket's size is the bound that
        // is known before the manifest is.
        let extra = if options.delta_from.is_some() {
            *size
        } else {
            0
        };
        plan::check_space(options, size.saturating_add(extra))?;
    }
    let relay = if pins.loopback {
        RelayModeChoice::Loopback
    } else {
        relay_of(&ticket)
    };
    let receiver = Receiver::open(relay, options.congestion).await?;
    let result = run(&receiver, &ticket, root, options, events).await;
    // Closing the endpoint tells the sender that the last bytes arrived, so it can stop without
    // cutting the response off a moment after writing it.
    let closed = receiver.shutdown().await;
    let (received, receipt) = result?;
    if let Some(message) = did_not_close(Ok::<(), Error>(()), closed) {
        emit(events, Event::Warning { message });
    }
    // The receipt is asked for before the completion code, so the files are in place by now. A
    // receive that asked for one and did not get it, or could not write it, has still received
    // everything, so each of those is one warning and not a failed receive.
    if let Some(target) = &options.receipt {
        let message = match receipt {
            Some(receipt) => match super::object::check_pinned(
                target.path.parent().unwrap_or(&target.path),
                pins.receipt_parent,
            )
            .and_then(|()| receipts::write_file(&target.path, &receipt, options.force))
            {
                Ok(leftover) => leftover,
                Err(e) => Some(format!("the receipt arrived but was not written: {e}")),
            },
            None => Some(format!(
                "no receipt arrived, so {} was not written",
                taken(&target.path)
            )),
        };
        if let Some(message) = message {
            emit(events, Event::Warning { message });
        }
    }
    Ok(received)
}

/// One receive, with the partial store beside the output. The manifest is read into a store of its
/// own, because the checks come before this receive may claim a place: a refusal must not leave a
/// store that a later run would resume, and a resume runs every check a first run does.
async fn run(
    receiver: &Receiver,
    ticket: &Ticket,
    root: [u8; 32],
    options: &ReceiveOptions,
    events: &UnboundedSender<Event>,
) -> Result<(Received, Option<Receipt>), Error> {
    let selection = options.include.clone().unwrap_or_default();
    let owner = hex(&root);
    let partial = storage::partial_dir(&options.out, &owner);
    let conn = receiver.connect(ticket, events.clone()).await?;
    let manifest = read_manifest(&conn, ticket, options, events).await?;
    let (store, resume, plan) =
        claim_store(&partial, &owner, &manifest, ticket, options, &selection).await?;
    let outcome = exchange(
        receiver, ticket, root, &manifest, plan, &store, &partial, options, resume, conn, events,
        &selection,
    )
    .await;
    let closed = store.close().await;
    let endpoint = receiver.shutdown().await;
    match outcome {
        Ok((received, seconds, receipt)) => Ok((
            finished(
                received, seconds, closed, endpoint, events, &selection, &partial,
            )
            .await,
            receipt,
        )),
        Err(e) => {
            if !keeps_store(&e) {
                storage::discard_apart(&partial).await;
            }
            Err(e)
        }
    }
}

/// Fetches every content blob, writes the checked tree, and asks for a receipt before it says the
/// transfer is whole.
#[allow(clippy::too_many_arguments)]
async fn exchange(
    receiver: &Receiver,
    ticket: &Ticket,
    root: [u8; 32],
    manifest: &Manifest,
    plan: Plan,
    store: &FsStore,
    partial: &std::path::Path,
    options: &ReceiveOptions,
    resume: bool,
    conn: iroh::endpoint::Connection,
    events: &UnboundedSender<Event>,
    selection: &Selection,
) -> Result<(Received, f64, Option<Receipt>), Error> {
    announce(manifest, &plan, options, selection, events)?;
    let started = Instant::now();
    let totals = crate::engine::delta::Totals::default();
    let session = Session {
        receiver,
        ticket,
        store,
        manifest,
        plan: &plan,
        events,
        rate: options.rate.as_deref(),
        max_failures: options.max_network_failures,
        mirrors: &options.mirrors,
        delta: options.delta_from.as_deref().map(|from| content::DeltaRun {
            from,
            work: partial.join("delta"),
            wait: options.delta_wait,
            totals: &totals,
        }),
    };
    let conn = content::ensure_content(&session, conn).await?;
    write::write(manifest, &plan, store, options, partial, resume, events).await?;
    // The receipt is asked for before the completion code: a one-download sender stops serving when
    // it sees that code, and the ask travels on a connection of its own.
    let receipt = match (&options.receipt, ticket.body()) {
        (Some(_), Body::Static { size, .. }) => {
            receipts::ask(receiver, ticket, root, *size, events).await
        }
        _ => None,
    };
    close_content(conn, plan.chosen.len() == manifest.entries().len());
    Ok((
        Received {
            path: single_path(manifest, options),
            bytes: plan.bytes,
            files: plan.files,
            delta: options.delta_from.is_some().then(|| totals.report()),
        },
        started.elapsed().as_secs_f64(),
        receipt,
    ))
}

/// Fetches the hash sequence and the manifest and checks that one names the other. The store is
/// open by now because the manifest lives in it; nothing here looks at the output folder.
pub(super) async fn fetch_manifest(
    conn: &iroh::endpoint::Connection,
    ticket: &Ticket,
    store: &FsStore,
    limits: crate::manifest::Limits,
    events: &UnboundedSender<Event>,
) -> Result<Manifest, Error> {
    let sequence_root = static_root(ticket)?;
    let sequence = Hash::from(sequence_root);
    let sequence_bytes = fetch::bounded_blob(store, conn, sequence, limits, events).await?;
    let sequence = parse_sequence(&sequence_bytes, limits)?;
    let manifest_root = *sequence
        .first()
        .ok_or_else(|| Error::Policy("the hash sequence names no manifest root".to_string()))?;
    let manifest_hash = Hash::from(manifest_root);
    let manifest_bytes = fetch::bounded_blob(store, conn, manifest_hash, limits, events).await?;
    let manifest = Manifest::decode(&manifest_bytes, limits)?;
    if manifest.hash_sequence() != sequence {
        return Err(Error::Policy(
            "the hash sequence does not match the manifest".to_string(),
        ));
    }
    Ok(manifest)
}

fn static_root(ticket: &Ticket) -> Result<[u8; 32], Error> {
    match ticket.body() {
        Body::Static {
            root,
            format: Format::HashSequence,
            ..
        } => Ok(*root),
        Body::Static { .. } => Err(Error::Policy(
            "this ticket is a raw stream, not supported yet".to_string(),
        )),
        Body::Live { .. } => Err(Error::Policy(
            "this is a live ticket, not supported yet".to_string(),
        )),
        Body::Pairing { .. } => Err(Error::Policy(
            "a pairing ticket names no content to receive".to_string(),
        )),
    }
}

pub(super) fn refuse_expired(ticket: &Ticket) -> Result<(), Error> {
    if ticket.is_expired(super::now_ms()) {
        return Err(Error::Policy(
            "the ticket has expired; ask the sender for a new one".to_string(),
        ));
    }
    Ok(())
}

pub(super) fn relay_of(ticket: &Ticket) -> RelayModeChoice {
    ticket.relay_url().map_or(RelayModeChoice::Disabled, |url| {
        RelayModeChoice::Url(url.to_string())
    })
}

/// A path as a line prints it, through the same boundary as every other name a receive reports.
fn taken(path: &std::path::Path) -> String {
    crate::manifest::path::shown(&path.display().to_string())
}
