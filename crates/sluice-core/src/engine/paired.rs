//! The daemon's identity endpoint: one endpoint for the life of the daemon, the three ALPNs ADR 0039
//! adds, and the content protocols a send installs while it runs. `SPEC.md` sections 11.2 to 11.4.
//!
//! A send in this process attaches here instead of binding a second endpoint with the same key, so
//! one endpoint id answers for the daemon whether or not a send is running. The registration is by
//! home, so only a process that started a listener for that home attaches.

use std::{
    collections::HashMap,
    net::SocketAddr,
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock, Weak,
        atomic::{AtomicBool, Ordering},
    },
};

use iroh::{Endpoint, protocol::Router};
use n0_future::task::AbortOnDropHandle;
use tokio::sync::{Mutex as AsyncMutex, broadcast};

use super::conn::ConnIds;
use super::endpoint::Receiver;
use super::paired::control::{ControlGate, ControlHandler};
use super::paired::limits::{Held, Limits};
use super::paired::pair::{DEFAULT_TTL, MAX_TTL, PairHandler, Pairing};
use super::{
    ALPN, ALPN_BLOBS, ALPN_CONTROL, ALPN_DELIVER, ALPN_PAIR, Congestion, RelayModeChoice, endpoint,
    now_ms,
};
use crate::device::{Devices, Grant};
use crate::ticket::{Body, Ticket};
use crate::{Error, Home};
pub use deliver::Delivery;
use deliver::{DeliverHandler, Deliverer, Inbox};

mod attached;
mod control;
mod deliver;
mod limits;
mod pair;

pub use attached::Attached;
pub(in crate::engine) use attached::attach_for;
use attached::{AttachedBlobs, AttachedSluice, Slots};
pub use control::{ControlCloser, ControlStream, MAX_CONTROL_CONNECTIONS};

/// How many connection reports the daemon holds for an attached send that has fallen behind. A
/// report is a few bytes and a send reads them as they arrive, so this is far more than it needs.
const REPORTS_BUFFER: usize = 256;
/// How many delivery reports wait for a watcher that has fallen behind. A watcher that falls
/// further behind misses progress, never the content.
const DELIVERIES_BUFFER: usize = 1024;
/// How many accepted control streams wait for the control service. Each one already holds one of
/// the 32 places, so this only paces the handoff.
const CONTROL_QUEUE: usize = 1;

pub use deliver::Inbox as InboxFolder;

/// The room an inbox has unless `--inbox-quota` says otherwise: 10 GiB.
pub const DEFAULT_INBOX_QUOTA: u64 = 10 * 1024 * 1024 * 1024;

/// A pairing ticket, ready to print once.
pub struct PairTicket {
    /// The text to show. A secret: never written to a log.
    pub text: String,
    /// When it stops working, in UTC milliseconds since the Unix epoch.
    pub expires_ms: u64,
}

/// The daemon's long-lived endpoint.
pub struct Listener {
    dir: PathBuf,
    endpoint: Endpoint,
    _router: Router,
    devices: Devices,
    pairing: Arc<Pairing>,
    held: Held,
    /// Held while a send's handlers are installed, so two sends cannot share the content ALPNs.
    send_lock: Arc<AsyncMutex<()>>,
    slots: Slots,
    /// The ids of this endpoint's content connections, shared with every send that attaches: a
    /// request is credited to the connection the daemon's own handshake reported.
    ids: Arc<ConnIds>,
    /// Every content connection's open and close, to the sends that are attached now. A report
    /// with no subscriber is dropped, because no send can use a connection it is not serving.
    reports: broadcast::Sender<Receiver>,
    /// The task that reads the endpoint's reports and broadcasts them, stopped with the listener.
    _reports_task: AbortOnDropHandle<()>,
    /// What each delivery into the inbox does, for a window or a log that shows it.
    deliveries: broadcast::Sender<Delivery>,
    /// Whether the control ALPN is offered, which follows the `control` grants.
    control: Arc<ControlGate>,
    /// The control streams the gate accepted, until the control service takes them.
    control_streams: Mutex<Option<tokio::sync::mpsc::Receiver<control::ControlStream>>>,
    stopped: AtomicBool,
}

impl Listener {
    /// Binds the daemon's endpoint from `$SLUICE_HOME/identity.key` and serves pairing and delivery
    /// on it. A delivery listener exists only when `inbox` is given, and the control listener only
    /// while a device holds a `control` grant.
    pub async fn bind(
        home: &Home,
        relay: RelayModeChoice,
        inbox: Option<Inbox>,
    ) -> Result<Arc<Self>, Error> {
        let seed = home.identity()?.secret_seed();
        let saved = home.saved_port();
        // The daemon's endpoint reports every content connection, and each attached send gets those
        // reports: a limited send places its receivers from them, and one send is attached at a
        // time, so every report belongs to it.
        let ids = Arc::new(ConnIds::default());
        let (reports, _) = broadcast::channel(REPORTS_BUFFER);
        let (completed, mut completed_rx) = tokio::sync::mpsc::unbounded_channel();
        let reports_for_task = reports.clone();
        let reports_task = AbortOnDropHandle::new(n0_future::task::spawn(async move {
            while let Some(report) = completed_rx.recv().await {
                // No subscriber is a daemon with no send attached, and it is not an error.
                let _ = reports_for_task.send(report);
            }
        }));
        let completion = endpoint::Completion {
            sender: completed,
            ids: Arc::clone(&ids),
        };
        let endpoint = match endpoint::bind_with_completion(
            Some(seed),
            &relay,
            Congestion::Cubic,
            saved,
            completion.clone(),
        )
        .await
        {
            Ok(endpoint) => endpoint,
            // A port a previous send saved can be taken. A daemon that cannot start is worse than
            // one on another port, and its pairing ticket carries whatever port it got.
            Err(_) if saved.is_some() => {
                endpoint::bind_with_completion(
                    Some(seed),
                    &relay,
                    Congestion::Cubic,
                    None,
                    completion,
                )
                .await?
            }
            Err(e) => return Err(e),
        };
        if let Some(port) = endpoint
            .bound_sockets()
            .first()
            .map(std::net::SocketAddr::port)
        {
            home.save_port(port);
        }
        if !matches!(relay, RelayModeChoice::Disabled | RelayModeChoice::Loopback) {
            endpoint::wait_for_online(&endpoint).await?;
        }
        endpoint::wait_for_direct_addr(&endpoint).await?;

        let devices = Devices::open(home.path());
        let pairing = Arc::new(Pairing::new(devices.clone()));
        let held = Held::default();
        let slots = Slots::default();
        let (deliveries, _) = broadcast::channel(DELIVERIES_BUFFER);
        let (streams, control_streams) = tokio::sync::mpsc::channel(CONTROL_QUEUE);
        let control = Arc::new(ControlGate::new(
            endpoint.clone(),
            devices.clone(),
            inbox.is_some(),
            streams,
        ));
        let mut router = Router::builder(endpoint.clone())
            .accept(ALPN_BLOBS, AttachedBlobs(slots.clone()))
            .accept(ALPN, AttachedSluice(slots.clone()))
            .accept(
                ALPN_PAIR,
                PairHandler {
                    pairing: Arc::clone(&pairing),
                    limits: Limits::default(),
                    held: held.clone(),
                    control: Arc::clone(&control),
                },
            );
        if let Some(inbox) = inbox {
            std::fs::create_dir_all(&inbox.path)
                .map_err(|e| Error::Storage(format!("cannot create the inbox: {e}")))?;
            let deliver = Arc::new(Deliverer::new(inbox, devices.clone(), deliveries.clone()));
            router = router.accept(
                ALPN_DELIVER,
                DeliverHandler {
                    deliver,
                    devices: devices.clone(),
                    held: held.clone(),
                },
            );
        }
        let router = router
            .accept(
                ALPN_CONTROL,
                ControlHandler {
                    gate: Arc::clone(&control),
                    held: held.clone(),
                },
            )
            .spawn();
        // The router offers every ALPN it has a handler for, and the gate takes the control ALPN
        // back out unless a `control` grant is already on disk.
        control.refresh();
        let listener = Arc::new(Self {
            dir: home.path().to_path_buf(),
            endpoint,
            _router: router,
            devices,
            pairing,
            held,
            send_lock: Arc::default(),
            slots,
            ids,
            reports,
            _reports_task: reports_task,
            deliveries,
            control,
            control_streams: Mutex::new(Some(control_streams)),
            stopped: AtomicBool::new(false),
        });
        Ok(listener)
    }

    /// The endpoint id a pairing ticket names.
    pub fn id(&self) -> [u8; 32] {
        *self.endpoint.id().as_bytes()
    }

    /// Makes one pairing ticket for `grant`, valid for `ttl` seconds or [`DEFAULT_TTL`] of them.
    /// More than one hour is refused: a pairing ticket is a bearer invitation. `label` names the
    /// device that redeems it, if its maker wants a name other than the default one. `issuer` is
    /// the paired device that asked for it over remote control, or `None` for the local user; a
    /// revoke of that device forgets the ticket.
    pub fn pair(
        &self,
        grant: Grant,
        ttl: Option<u64>,
        label: Option<&str>,
        issuer: Option<[u8; 32]>,
    ) -> Result<PairTicket, Error> {
        let label = match label {
            Some(label) => Some(crate::device::check_label(label)?),
            None => None,
        };
        let ttl = ttl.unwrap_or(DEFAULT_TTL);
        if ttl == 0 || ttl > MAX_TTL {
            return Err(Error::Policy(format!(
                "a pairing ticket lives 1 to {MAX_TTL} seconds"
            )));
        }
        let addr = self.endpoint.addr();
        let addrs: Vec<SocketAddr> = addr
            .addrs
            .iter()
            .filter_map(|addr| match addr {
                iroh::TransportAddr::Ip(ip) => Some(*ip),
                _ => None,
            })
            .collect();
        let relay = addr.addrs.iter().find_map(|addr| match addr {
            iroh::TransportAddr::Relay(url) => Some(url.to_string()),
            _ => None,
        });
        let secret = iroh::SecretKey::generate().to_bytes();
        let expires_ms = now_ms().saturating_add(ttl.saturating_mul(1000));
        let ticket = Ticket::new(
            self.id(),
            addrs,
            relay,
            Some(expires_ms),
            Body::Pairing { secret, grant },
        )?;
        let text = ticket.encode();
        self.pairing
            .remember(secret, grant, expires_ms, label, issuer);
        Ok(PairTicket { text, expires_ms })
    }

    /// The grants file, for the device calls.
    pub fn devices(&self) -> &Devices {
        &self.devices
    }

    /// Removes a grant, forgets the ticket that made it, and closes that peer's connections, its
    /// control connections and their watch streams among them. The control listener stops when
    /// this was the last `control` grant.
    pub fn revoke(&self, endpoint_id: &[u8; 32]) -> Result<bool, Error> {
        let removed = self.devices.revoke(endpoint_id)?;
        if removed.is_some() {
            self.pairing.forget(*endpoint_id);
            self.held.close(*endpoint_id);
            self.control.refresh();
        }
        Ok(removed.is_some())
    }

    /// Whether the endpoint offers the control ALPN now, which is while some device holds a
    /// `control` grant.
    pub fn serves_control(&self) -> bool {
        self.control.offers_control()
    }

    /// The control streams the listener accepts, each from a peer that held a `control` grant when
    /// it opened it. The first caller gets them, and a later one gets `None`.
    pub fn control_streams(&self) -> Option<tokio::sync::mpsc::Receiver<control::ControlStream>> {
        self.control_streams
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take()
    }

    /// Registers this listener for `home`, so a send started for that home attaches to it.
    pub fn register(self: &Arc<Self>) {
        let map = registry();
        let mut map = map.lock().unwrap_or_else(|p| p.into_inner());
        map.insert(self.dir.clone(), Arc::downgrade(self));
    }

    /// Stops taking sends for `home` and shuts the endpoint down.
    pub fn stop(&self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        registry()
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(&self.dir);
    }

    /// Every delivery from now on: when it starts, its progress, and how it ends.
    pub fn deliveries(&self) -> broadcast::Receiver<Delivery> {
        self.deliveries.subscribe()
    }

    /// The endpoint, for a caller that has to dial it in a test.
    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }
}

/// The listeners of this process, by the home they serve.
fn registry() -> &'static Mutex<HashMap<PathBuf, Weak<Listener>>> {
    static LISTENERS: OnceLock<Mutex<HashMap<PathBuf, Weak<Listener>>>> = OnceLock::new();
    LISTENERS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// The listener serving `home`, if this process started one.
fn listener_for(home: &Home) -> Option<Arc<Listener>> {
    let map = registry().lock().unwrap_or_else(|p| p.into_inner());
    map.get(home.path()).and_then(Weak::upgrade)
}

mod remote;
pub use remote::{ControlDialer, PairOutcome, deliver_to, redeem};
