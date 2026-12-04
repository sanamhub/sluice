//! The options one static receive runs with, and the refusals a receipt brings to the modes that do
//! not take a whole ticket.

use std::path::PathBuf;

use sluice_core::{
    Error,
    engine::{Rate, ReceiptTarget, ReceiveOptions, Selection},
    manifest::Limits,
    range::ByteSize,
    ticket::{Body, Ticket},
};

use super::RecvArgs;

/// Refuses a receipt for anything that is not one whole static transfer: a receipt names the ticket's
/// whole root and length, and the modes below take part of it or no file at all.
pub(super) fn refuse_receipt_without_a_whole_transfer(
    args: &RecvArgs,
    ticket: &Ticket,
    has_range: bool,
    include: &Option<Selection>,
) -> Result<(), Error> {
    if args.receipt.is_none() {
        return Ok(());
    }
    let why = match ticket.body() {
        Body::Live { .. } => Some("a live ticket has no root for a receipt to name"),
        Body::Pairing { .. } => Some("a pairing ticket names no content"),
        Body::Static { .. } if args.out.as_path() == std::path::Path::new("-") => {
            Some("standard output carries the content, and a receipt goes to a file")
        }
        Body::Static { .. } if has_range => {
            Some("a byte range takes part of the content, and a receipt names all of it")
        }
        Body::Static { .. } if include.is_some() => {
            Some("a selection takes part of the content, and a receipt names all of it")
        }
        Body::Static { .. } => None,
    };
    match why {
        Some(why) => Err(Error::Policy(format!(
            "--receipt needs the whole transfer: {why}"
        ))),
        None => Ok(()),
    }
}

/// Refuses `--delta-from` for a receive that has no file to rebuild: a live stream, standard output
/// and a byte range each take the bytes another way, and a path that is not there names nothing.
pub(super) fn refuse_delta_without_a_transfer(
    args: &RecvArgs,
    ticket: &Ticket,
    has_range: bool,
) -> Result<(), Error> {
    let Some(from) = &args.delta_from else {
        return Ok(());
    };
    let why = match ticket.body() {
        Body::Live { .. } => Some("a live stream is not a file to rebuild"),
        Body::Pairing { .. } => Some("a pairing ticket names no content"),
        Body::Static { .. } if args.out.as_path() == std::path::Path::new("-") => {
            Some("standard output carries the content, and nothing is assembled for it")
        }
        Body::Static { .. } if has_range => {
            Some("a byte range takes part of a file, and a delta rebuilds whole files")
        }
        Body::Static { .. } => None,
    };
    if let Some(why) = why {
        return Err(Error::Policy(format!(
            "--delta-from needs a file transfer: {why}"
        )));
    }
    std::fs::metadata(from).map_err(|e| {
        Error::Policy(format!(
            "--delta-from {} cannot be read: {e}",
            from.display()
        ))
    })?;
    Ok(())
}

/// The options of a receive, with the receipt path made absolute once.
pub(super) fn options(
    args: &RecvArgs,
    out: PathBuf,
    rate: Option<std::sync::Arc<Rate>>,
    include: Option<Selection>,
) -> Result<ReceiveOptions, Error> {
    let max_size = args
        .max_size
        .as_deref()
        .map(ByteSize::parse)
        .transpose()?
        .map(ByteSize::bytes);
    Ok(ReceiveOptions {
        out,
        force: args.force,
        no_times: args.no_times,
        links: args.links,
        allow_hidden: args.allow_hidden,
        limits: Limits::default(),
        free_bytes: None,
        max_size,
        congestion: args.congestion.into(),
        rate,
        write_limit: None,
        max_network_failures: sluice_core::queue::MAX_NETWORK_FAILURES,
        include,
        receipt: args
            .receipt
            .as_deref()
            .map(|path| {
                std::path::absolute(path)
                    .map(|path| ReceiptTarget { path })
                    .map_err(|e| Error::Policy(format!("cannot resolve {}: {e}", path.display())))
            })
            .transpose()?,
        delta_from: args
            .delta_from
            .as_deref()
            .map(|path| {
                std::path::absolute(path)
                    .map_err(|e| Error::Policy(format!("cannot resolve {}: {e}", path.display())))
            })
            .transpose()?,
        delta_wait: None,
        mirrors: args
            .mirror
            .iter()
            .map(|text| Ticket::decode(text.trim()))
            .collect::<Result<_, _>>()?,
    })
}

/// The flags that name one transfer's content, refused when several tickets run through the queue.
pub(super) fn refuse_for_queue(args: &RecvArgs) -> Result<(), Error> {
    if args.max_size.is_some() {
        return Err(Error::Policy(
            "--max-size bounds one live stream, not a queue of transfers".to_string(),
        ));
    }
    if args.receipt.is_some() {
        return Err(Error::Policy(
            "--receipt writes one receipt for one ticket, so receive them one at a time"
                .to_string(),
        ));
    }
    if args.delta_from.is_some() {
        return Err(Error::Policy(
            "--delta-from names the older version of one ticket's content, so receive them \
             one at a time"
                .to_string(),
        ));
    }
    if !args.mirror.is_empty() {
        return Err(Error::Policy(
            "--mirror names other senders of one ticket's content, so receive them one at a time"
                .to_string(),
        ));
    }
    Ok(())
}

/// Refuses `--mirror` for anything but a whole static receive into a folder: a range, standard
/// output and a live stream each read from one sender.
pub(super) fn refuse_mirror_outside_a_transfer(
    args: &RecvArgs,
    ticket: &Ticket,
    range: bool,
) -> Result<(), Error> {
    if args.mirror.is_empty() {
        return Ok(());
    }
    if range || args.out.as_os_str() == "-" || !matches!(ticket.body(), Body::Static { .. }) {
        return Err(Error::Policy(
            "--mirror fetches a whole file or folder, not a range, standard output or a live stream"
                .to_string(),
        ));
    }
    Ok(())
}
