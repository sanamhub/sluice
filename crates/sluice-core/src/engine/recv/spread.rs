//! Fetching one transfer from several providers at once. Every mirror ticket names the same content
//! as the main ticket, so each blob can be split into stripes, one per connection, and each stripe is
//! verified against the same root as it arrives. A stripe a mirror fails to deliver is fetched again
//! from the main provider, so a mirror can only make a receive faster, never break it.

use std::sync::atomic::{AtomicU64, Ordering};

use iroh::endpoint::Connection;
use iroh_blobs::{
    Hash,
    protocol::{ChunkRanges, ChunkRangesExt},
    store::fs::FsStore,
};
use n0_future::join_all;
use tokio::sync::mpsc::UnboundedSender;

use super::content::Session;
use crate::{
    Error,
    engine::{Event, emit, fetch},
    ticket::Ticket,
};

/// A blob smaller than this is fetched whole from one provider: below it, the extra requests cost
/// more than the parallel bytes save.
pub(super) const SPREAD_FROM: u64 = 4 * 1024 * 1024;

/// The stripes are whole multiples of this, the 16 KiB block `iroh-blobs` verifies.
const STRIPE_ALIGN: u64 = 16 * 1024;

/// Refuses a mirror that names anything other than what the main ticket names. A mirror is another
/// provider of the same content, so its body must be identical; only its endpoint may differ.
pub(in crate::engine) fn check_mirrors(ticket: &Ticket, mirrors: &[Ticket]) -> Result<(), Error> {
    for mirror in mirrors {
        if mirror.body() != ticket.body() {
            return Err(Error::Policy(
                "a mirror ticket names different content from the ticket it mirrors".to_string(),
            ));
        }
        if mirror.is_expired(crate::engine::now_ms()) {
            return Err(Error::Policy(
                "a mirror ticket has expired; ask its sender for a new one".to_string(),
            ));
        }
    }
    Ok(())
}

/// Connects to every mirror the session was given. A mirror that cannot be reached is a warning and
/// is left out: the main provider still has everything.
pub(super) async fn open_mirrors(session: &Session<'_>) -> Vec<Connection> {
    let mut open = Vec::new();
    for mirror in session.mirrors {
        match session
            .receiver
            .connect(mirror, session.events.clone())
            .await
        {
            Ok(conn) => open.push(conn),
            Err(e) => emit(
                session.events,
                Event::Warning {
                    message: format!("a mirror was left out: {e}"),
                },
            ),
        }
    }
    open
}

/// Splits `size` bytes into `parts` contiguous stripes aligned to whole blocks. The last stripe takes
/// the remainder; a stripe that would be empty is dropped.
pub(super) fn stripes(size: u64, parts: u64) -> Vec<std::ops::Range<u64>> {
    let parts = parts.max(1);
    let step = size.div_ceil(parts).div_ceil(STRIPE_ALIGN) * STRIPE_ALIGN;
    let mut out = Vec::new();
    let mut start = 0;
    while start < size {
        let end = start.saturating_add(step.max(STRIPE_ALIGN)).min(size);
        out.push(start..end);
        start = end;
    }
    out
}

/// Fetches a content blob of `expected` bytes over `main` and every connection in `mirrors`, after
/// proving its size on `main`. Progress is reported as `base` plus the bytes of every stripe.
#[allow(clippy::too_many_arguments)]
pub(super) async fn content_blob(
    store: &FsStore,
    main: &Connection,
    mirrors: &[Connection],
    hash: Hash,
    expected: u64,
    base: u64,
    total: u64,
    rate: Option<&crate::engine::Rate>,
    events: &UnboundedSender<Event>,
) -> Result<(), Error> {
    if mirrors.is_empty() || expected < SPREAD_FROM {
        return fetch::content_blob(store, main, hash, expected, base, total, rate, events).await;
    }
    let size = fetch::verified_size(store, main, hash).await?;
    if size != expected {
        return Err(Error::Verify(format!(
            "a blob has {size} bytes and the manifest says {expected}"
        )));
    }
    let conns: Vec<&Connection> = std::iter::once(main).chain(mirrors).collect();
    let parts = stripes(size, conns.len() as u64);
    let seen: Vec<AtomicU64> = parts.iter().map(|_| AtomicU64::new(0)).collect();
    let report = |stripe: usize, bytes: u64| {
        seen[stripe].store(bytes, Ordering::Relaxed);
        if total > 0 {
            let sum: u64 = seen.iter().map(|s| s.load(Ordering::Relaxed)).sum();
            emit(
                events,
                Event::Progress {
                    bytes: base.saturating_add(sum.min(size)),
                    total,
                },
            );
        }
    };
    let results = join_all(parts.iter().enumerate().map(|(i, range)| {
        let conn = conns[i % conns.len()];
        let ranges = ChunkRanges::bytes(range.clone());
        let report = &report;
        async move {
            fetch::fetch_range_reporting(store, conn, hash, ranges, rate, |b| report(i, b)).await
        }
    }))
    .await;
    // A stripe that failed on a mirror is fetched again from the main provider. A verification
    // failure is not retried: the bytes a mirror sent did not match the root, and that is an error
    // the user has to see.
    for (i, result) in results.into_iter().enumerate() {
        match result {
            Ok(()) => {}
            Err(Error::Network(_)) if i % conns.len() != 0 => {
                emit(
                    events,
                    Event::Warning {
                        message: "a mirror stopped; its part is fetched from the main sender"
                            .to_string(),
                    },
                );
                let ranges = ChunkRanges::bytes(parts[i].clone());
                fetch::fetch_range(store, main, hash, ranges, rate).await?;
            }
            Err(e) => return Err(e),
        }
    }
    let got = fetch::complete_size(store, hash).await?;
    if got != size {
        return Err(Error::Verify(format!(
            "the blob has {got} bytes and its first chunk proved {size}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::stripes;

    #[test]
    fn stripes_cover_the_blob_once_and_align_to_blocks() {
        for (size, parts) in [(10 << 20, 3), (5 << 20, 2), (16 * 1024 + 1, 4), (1, 3)] {
            let all = stripes(size, parts);
            assert!(all.len() as u64 <= parts);
            assert_eq!(all.first().map(|r| r.start), Some(0));
            assert_eq!(all.last().map(|r| r.end), Some(size));
            for pair in all.windows(2) {
                assert_eq!(pair[0].end, pair[1].start);
                assert_eq!(pair[0].end % (16 * 1024), 0);
            }
        }
    }
}
