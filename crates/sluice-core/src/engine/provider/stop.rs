//! The stops a send asks the provider for, and the grace period that follows a delivered root.

use std::{sync::Arc, time::Duration};

use crate::engine::{live::LiveLog, now_ms};

/// When `send` stops serving.
#[derive(Clone, Debug)]
pub enum Stop {
    /// After every content root has been served and the receiver has closed its connection.
    OneDownload(Vec<[u8; 32]>),
    /// A live stream: serve until its close is signed, then until every segment is delivered.
    Live(Arc<LiveLog>),
    /// On Ctrl+C or at the ticket expiry, and with a limit, once every place the send offers is
    /// taken and the connections of the endpoints holding them have closed. A place is taken by the
    /// first request the policy admits from an endpoint and is never returned; a holder that keeps
    /// a connection open doing nothing is waited for no longer than the grace period after its last
    /// request or byte, and activity pushes that wait back. `roots` is what a completion has to
    /// have asked for to count.
    Keep {
        /// How many places the send offers, or none for a wait that only Ctrl+C or the expiry ends.
        limit: Option<u32>,
        /// The content roots the transfer offers, which a completion code is checked against.
        roots: Vec<[u8; 32]>,
    },
}

/// Why serving ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ServeEnd {
    /// The one download finished.
    Downloaded,
    /// The ticket expired and the provider stopped serving it.
    Expired,
    /// Ctrl+C.
    Interrupted,
}

/// The grace period after the last content root is delivered, and every receiver still connected
/// has asked for every root, while a receiver keeps its connection open. A test uses a short one so the rule can be watched without waiting half a minute.
pub(super) const GRACE: Duration = Duration::from_secs(if cfg!(test) { 2 } else { 30 });

/// Waits for the grace period, or for ever when none has started. A plain `Option` cannot be
/// selected on, and a fresh sleep would restart the period on every loop pass.
pub(super) async fn wait_grace(grace: &mut Option<std::pin::Pin<Box<tokio::time::Sleep>>>) {
    match grace {
        Some(sleep) => sleep.as_mut().await,
        None => std::future::pending::<()>().await,
    }
}

/// What a deadline that just fired means: another wait when the wall clock moved back, or the end
/// of the ticket. A sleep can wake early across a clock change, so the clock and not the timer
/// decides, and the remainder is waited for again.
pub(super) fn elapsed(
    expiry: Option<u64>,
    deadline: &mut std::pin::Pin<Box<tokio::time::Sleep>>,
) -> Option<ServeEnd> {
    match expiry {
        Some(expiry) if now_ms() < expiry => {
            let left = Duration::from_millis(expiry - now_ms());
            deadline.as_mut().reset(tokio::time::Instant::now() + left);
            None
        }
        _ => Some(ServeEnd::Expired),
    }
}
