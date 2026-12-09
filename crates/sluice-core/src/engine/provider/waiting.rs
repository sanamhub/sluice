//! What a one-download wait knows: the roots still owed, every root of the transfer (a completion
//! code is checked against all of them, not only the outstanding ones), the grace that starts once
//! nobody is left mid-transfer, and which connections delivered or closed.

use std::collections::BTreeSet;

use iroh_blobs::Hash;

use super::{GRACE, policy};

pub(super) struct Waiting {
    remaining: BTreeSet<Hash>,
    pub(super) wanted: BTreeSet<Hash>,
    pub(super) grace: Option<std::pin::Pin<Box<tokio::time::Sleep>>>,
    closed: BTreeSet<u64>,
    connections: BTreeSet<u64>,
}

impl Waiting {
    pub(super) fn new(roots: Vec<Hash>) -> Result<Self, crate::Error> {
        let remaining: BTreeSet<Hash> = roots.into_iter().collect();
        if remaining.is_empty() {
            return Err(crate::Error::Bug(
                "a one-download send has no content to serve".to_string(),
            ));
        }
        Ok(Self {
            wanted: remaining.clone(),
            remaining,
            grace: None,
            closed: BTreeSet::new(),
            connections: BTreeSet::new(),
        })
    }

    /// One policy event: a delivered root is no longer owed, and a closed connection is recorded so
    /// the wait can end once every connection that delivered a root has gone. `asked` names the
    /// roots a connection has asked for so far, which decides when the grace starts.
    pub(super) fn event(
        &mut self,
        event: policy::ServeEvent,
        asked: impl Fn(u64) -> BTreeSet<Hash>,
    ) {
        match event {
            policy::ServeEvent::Downloaded { hash, connection } => {
                if self.remaining.remove(&hash) {
                    self.connections.insert(connection);
                }
            }
            policy::ServeEvent::Closed { connection } => {
                self.closed.insert(connection);
            }
        }
        if self.grace.is_none() && self.settled(asked) {
            self.grace = Some(Box::pin(tokio::time::sleep(GRACE)));
        }
    }

    /// Whether the grace may start: every root is delivered, and every connection that took one and
    /// is still open has asked for every root of the transfer. Roots are owed across connections, so
    /// the last owed root can go to a receiver that still has others to ask for, ones an earlier
    /// receiver took; a grace started then would close the send between that receiver's requests.
    /// Once it has asked for everything it is only holding the connection open, and the grace
    /// bounds that. A receiver that took part and never closes is waited for until the expiry.
    fn settled(&self, asked: impl Fn(u64) -> BTreeSet<Hash>) -> bool {
        self.remaining.is_empty()
            && self
                .connections
                .difference(&self.closed)
                .all(|connection| self.wanted.is_subset(&asked(*connection)))
    }

    /// Whether every root is delivered and every connection that took one has closed: nothing is
    /// left to ask for, and nobody is left who could.
    pub(super) fn delivered(&self) -> bool {
        self.remaining.is_empty() && self.connections.is_subset(&self.closed)
    }
}
