//! A tab serving what it sends: the `iroh-blobs` provider on the static content ALPN, behind the
//! policy `SPEC.md` section 5 asks of every provider, and the one-time rule of a native one-time
//! send (`sluice-core`'s `provider/waiting.rs`).
//!
//! Every request names a blob of this send or it is refused, push is refused before any policy sees
//! it, and the send is done once every blob has been served whole and the connections that took
//! them have closed, or [`GRACE`] after the last blob went out. A done send refuses every request
//! after it, so a ticket is good for one transfer.

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use iroh::{
    Endpoint, EndpointId,
    endpoint::{AfterHandshakeOutcome, Connection, EndpointHooks, Side, VarInt},
    protocol::Router,
};
use iroh_blobs::{
    BlobsProtocol, Hash,
    provider::events::{
        AbortReason, ConnectMode, EventMask, EventSender, ObserveMode, ProviderMessage,
        RequestMode, RequestUpdate, ThrottleMode,
    },
};
use noq_proto::rustls::NamedGroup;
use tokio::sync::watch;

use super::content::Content;
use super::delivery::{add, covered, front, requested};

/// How long a send waits for the receivers that took its last blob to close, once every blob has
/// gone out whole. A receiver that keeps its connection open is waited for no longer.
const GRACE: Duration = Duration::from_secs(30);

/// The application close code that refuses a connection whose key exchange was not post-quantum,
/// the one a native peer sends (`SPEC.md` section 3).
const POLICY_CLOSE: u32 = 0x534c_0002;

/// Where a send is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Phase {
    /// Serving, and no receiver has asked for anything yet.
    Waiting,
    /// At least one receiver has asked.
    Sending,
    /// One receiver has everything, and the send serves no more.
    Done,
}

/// What a page shows about a send.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Status {
    /// Where the send is.
    pub phase: Phase,
    /// The bytes of the send's blobs served so far, each byte once, with what requests in flight
    /// have sent.
    pub sent: u64,
    /// The bytes of every blob the send serves: the files, the manifest and the hash sequence.
    pub total: u64,
    /// How many receivers have asked for something.
    pub receivers: u32,
}

/// A send that is serving. Dropping it does not close the endpoint; [`Serving::close`] does.
#[derive(Clone)]
pub(crate) struct Serving {
    router: Router,
    status: watch::Receiver<Status>,
}

impl Serving {
    /// The send's status, which changes as it serves.
    pub(crate) fn status(&self) -> watch::Receiver<Status> {
        self.status.clone()
    }

    /// Stops serving and closes the endpoint.
    pub(crate) async fn close(&self) {
        let _ = self.router.shutdown().await;
    }
}

/// The hook that refuses a connection a tab accepts unless its key exchange was `X25519MLKEM768`,
/// read from the connection's own handshake as the native provider reads it (ADR 0040 point 1). The tab offers no other group, so a
/// handshake on another one cannot complete; the check is there so a change of provider cannot pass
/// quietly.
#[derive(Clone, Debug, Default)]
pub(crate) struct PostQuantum {
    /// Set once a receiver's handshake has agreed on the hybrid group. The tab's probe records a
    /// group where the tab dials, and a provider is dialled, so the send keeps its own record.
    agreed: Arc<AtomicBool>,
}

impl PostQuantum {
    /// `X25519MLKEM768` once a receiver has connected, and `None` before.
    pub(crate) fn agreed(&self) -> Option<&'static str> {
        self.agreed
            .load(Ordering::SeqCst)
            .then_some(sluice_pq::HYBRID_NAME)
    }
}

impl EndpointHooks for PostQuantum {
    async fn after_handshake<'a>(&'a self, conn: &'a Connection) -> AfterHandshakeOutcome {
        if conn.side() != Side::Server {
            return AfterHandshakeOutcome::accept();
        }
        if agreed(conn) == Some(NamedGroup::X25519MLKEM768) {
            self.agreed.store(true, Ordering::SeqCst);
            return AfterHandshakeOutcome::accept();
        }
        AfterHandshakeOutcome::Reject {
            error_code: VarInt::from(POLICY_CLOSE),
            reason: b"the connection was not post-quantum, and Sluice requires X25519MLKEM768"
                .to_vec(),
        }
    }
}

/// The group this connection's handshake agreed on, read from the connection itself and not from
/// the tab's probe, which any other connection of the page may have written since.
fn agreed(conn: &Connection) -> Option<NamedGroup> {
    let data = conn.handshake_data()?;
    data.downcast_ref::<noq_proto::crypto::rustls::HandshakeData>()?
        .negotiated_key_exchange_group
}

/// Serves `content` from `endpoint` until the send is done or closed.
pub(crate) fn serve(endpoint: Endpoint, content: &Content) -> Serving {
    let (events, mut messages) = EventSender::channel(64, mask());
    let router = Router::builder(endpoint)
        .accept(
            iroh_blobs::ALPN,
            BlobsProtocol::new(&content.store, Some(events)),
        )
        .spawn();
    let ledger = Ledger::new(&content.roots);
    let (tell, status) = watch::channel(ledger.status());
    let shared = Shared {
        ledger: Arc::new(Mutex::new(ledger)),
        tell: Arc::new(tell),
    };
    n0_future::task::spawn(async move {
        while let Some(message) = messages.recv().await {
            shared.answer(message).await;
        }
    });
    Serving { router, status }
}

/// What the provider may answer at all: `SPEC.md` section 5's mask, with no pacing.
fn mask() -> EventMask {
    EventMask {
        connected: ConnectMode::Notify,
        get: RequestMode::InterceptLog,
        get_many: RequestMode::Intercept,
        push: RequestMode::Disabled,
        observe: ObserveMode::Intercept,
        throttle: ThrottleMode::None,
    }
}

/// The ledger and the channel its status goes out on, shared by the loop and each request's task.
#[derive(Clone)]
struct Shared {
    ledger: Arc<Mutex<Ledger>>,
    tell: Arc<watch::Sender<Status>>,
}

impl Shared {
    fn ledger(&self) -> MutexGuard<'_, Ledger> {
        self.ledger
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn publish(&self) {
        let status = self.ledger().status();
        self.tell.send_if_modified(|old| {
            let changed = *old != status;
            *old = status;
            changed
        });
    }

    async fn answer(&self, message: ProviderMessage) {
        match message {
            ProviderMessage::ClientConnectedNotify(msg) => {
                self.ledger()
                    .peers
                    .insert(msg.connection_id, msg.endpoint_id);
            }
            ProviderMessage::ConnectionClosed(msg) => {
                let finished = self.ledger().closed(msg.connection_id);
                if finished {
                    self.publish();
                }
            }
            ProviderMessage::GetManyRequestReceived(msg) => {
                let ok = self
                    .ledger()
                    .may_all(msg.connection_id, &msg.request.hashes);
                msg.tx.send(answer(ok)).await.ok();
                self.publish();
            }
            ProviderMessage::ObserveRequestReceived(msg) => {
                let ok = self
                    .ledger()
                    .may_all(msg.connection_id, &[msg.request.hash]);
                msg.tx.send(answer(ok)).await.ok();
                self.publish();
            }
            ProviderMessage::GetRequestReceived(mut msg) => {
                let hash = msg.request.hash;
                let (connection, request) = (msg.connection_id, msg.request_id);
                let asked = {
                    let mut ledger = self.ledger();
                    ledger
                        .may_all(connection, &[hash])
                        .then(|| requested(&msg.request.ranges, ledger.sizes[&hash]))
                };
                if msg.tx.send(answer(asked.is_some())).await.is_err() {
                    return;
                }
                self.publish();
                let Some(asked) = asked else {
                    return;
                };
                let shared = self.clone();
                n0_future::task::spawn(async move {
                    while let Ok(Some(update)) = msg.rx.recv().await {
                        let (sent, last) = match update {
                            RequestUpdate::Progress(progress) => (progress.end_offset, false),
                            RequestUpdate::Completed(_) => (u64::MAX, true),
                            RequestUpdate::Aborted(stopped) => {
                                (stopped.stats.payload_bytes_sent, true)
                            }
                            RequestUpdate::Started(_) => continue,
                        };
                        let grace = shared
                            .ledger()
                            .sent(connection, request, hash, &asked, sent, last);
                        shared.publish();
                        if grace {
                            let shared = shared.clone();
                            n0_future::task::spawn(async move {
                                n0_future::time::sleep(GRACE).await;
                                shared.ledger().finished = true;
                                shared.publish();
                            });
                        }
                        if last {
                            break;
                        }
                    }
                });
            }
            _ => {}
        }
    }
}

fn answer(ok: bool) -> Result<(), AbortReason> {
    if ok {
        Ok(())
    } else {
        Err(AbortReason::Permission)
    }
}

/// What the send has served, to whom, and whether it is done.
struct Ledger {
    /// The size of every blob the send serves.
    sizes: BTreeMap<Hash, u64>,
    /// The bytes of each blob served, merged and ascending.
    served: BTreeMap<Hash, Vec<(u64, u64)>>,
    /// The blobs not yet served whole.
    remaining: BTreeSet<Hash>,
    /// The bytes each request in flight has sent, by connection and request.
    in_flight: HashMap<(u64, u64), u64>,
    /// The endpoint behind each connection, as the provider reported it.
    peers: HashMap<u64, Option<EndpointId>>,
    /// The endpoints that have asked for something.
    receivers: BTreeSet<EndpointId>,
    /// The connections that took a blob's last bytes, and those that have closed.
    delivered: BTreeSet<u64>,
    closed: BTreeSet<u64>,
    /// Whether a request has been allowed.
    asked: bool,
    /// Whether the send is done and refuses every request.
    finished: bool,
}

impl Ledger {
    fn new(roots: &[(Hash, u64)]) -> Self {
        Self {
            sizes: roots.iter().copied().collect(),
            served: BTreeMap::new(),
            remaining: roots.iter().map(|(hash, _)| *hash).collect(),
            in_flight: HashMap::new(),
            peers: HashMap::new(),
            receivers: BTreeSet::new(),
            delivered: BTreeSet::new(),
            closed: BTreeSet::new(),
            asked: false,
            finished: false,
        }
    }

    fn status(&self) -> Status {
        let served: u64 = self.served.values().map(|spans| covered(spans)).sum();
        let total: u64 = self.sizes.values().sum();
        let flying: u64 = self.in_flight.values().sum();
        Status {
            phase: if self.finished {
                Phase::Done
            } else if self.asked {
                Phase::Sending
            } else {
                Phase::Waiting
            },
            sent: served.saturating_add(flying).min(total),
            total,
            receivers: self.receivers.len() as u32,
        }
    }

    /// The one access rule: a send that is not done, and blobs it serves, every one of them.
    fn may_all(&mut self, connection: u64, hashes: &[Hash]) -> bool {
        let ok = !self.finished && hashes.iter().all(|hash| self.sizes.contains_key(hash));
        if ok {
            self.asked = true;
            if let Some(Some(peer)) = self.peers.get(&connection) {
                self.receivers.insert(*peer);
            }
        }
        ok
    }

    /// One update of a get that asked for `asked` of `hash`: `sent` bytes of it are out, all of
    /// them when `last` is a completion. Returns whether this update started the grace.
    fn sent(
        &mut self,
        connection: u64,
        request: u64,
        hash: Hash,
        asked: &[(u64, u64)],
        sent: u64,
        last: bool,
    ) -> bool {
        if !last {
            // A progress update is the offset reached in the blob: what is asked below it is out.
            let reached = asked
                .iter()
                .map(|&(start, end)| end.min(sent).saturating_sub(start))
                .sum();
            self.in_flight.insert((connection, request), reached);
            return false;
        }
        self.in_flight.remove(&(connection, request));
        let spans = self.served.entry(hash).or_default();
        for (start, end) in front(asked, sent) {
            add(spans, start, end);
        }
        let size = self.sizes[&hash];
        if covered(spans) == size && self.remaining.remove(&hash) {
            self.delivered.insert(connection);
            if self.remaining.is_empty() {
                self.finish_if_closed();
                return !self.finished;
            }
        }
        false
    }

    /// A closed connection. Returns whether it finished the send.
    fn closed(&mut self, connection: u64) -> bool {
        self.closed.insert(connection);
        let was = self.finished;
        self.finish_if_closed();
        !was && self.finished
    }

    /// Every blob served whole, and every connection that took one has closed: nothing is left to
    /// ask for, and nobody is left who could.
    fn finish_if_closed(&mut self) {
        if self.remaining.is_empty() && self.delivered.is_subset(&self.closed) {
            self.finished = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use iroh_blobs::Hash;

    use super::{Ledger, Phase};

    /// The send is done once every blob is served and the connection that took them closed, and a
    /// done send refuses every request.
    #[test]
    fn a_send_is_done_after_every_blob_and_the_close() {
        let (a, b) = (Hash::new(b"a"), Hash::new(b"b"));
        let mut ledger = Ledger::new(&[(a, 100), (b, 50)]);
        assert_eq!(ledger.status().phase, Phase::Waiting);
        assert!(ledger.may_all(1, &[a]));
        assert!(!ledger.may_all(1, &[Hash::new(b"other")]));
        assert_eq!(ledger.status().phase, Phase::Sending);
        assert!(!ledger.sent(1, 1, a, &[(0, 100)], 60, false));
        assert_eq!(ledger.status().sent, 60);
        assert!(!ledger.sent(1, 1, a, &[(0, 100)], u64::MAX, true));
        assert!(
            ledger.sent(1, 2, b, &[(0, 50)], u64::MAX, true),
            "the grace starts"
        );
        assert_eq!(ledger.status().sent, 150);
        assert_ne!(ledger.status().phase, Phase::Done);
        assert!(ledger.closed(1));
        assert_eq!(ledger.status().phase, Phase::Done);
        assert!(!ledger.may_all(2, &[a]));
    }

    /// Two requests for the same half are one half, and a stopped request counts what it sent.
    #[test]
    fn half_a_blob_twice_is_not_the_blob() {
        let a = Hash::new(b"a");
        let mut ledger = Ledger::new(&[(a, 100)]);
        ledger.sent(1, 1, a, &[(0, 50)], u64::MAX, true);
        ledger.sent(2, 1, a, &[(0, 50)], u64::MAX, true);
        ledger.sent(3, 1, a, &[(0, 100)], 30, true);
        assert_eq!(ledger.status().sent, 50);
        assert!(!ledger.closed(1));
        assert_ne!(ledger.status().phase, Phase::Done);
    }
}
