//! Remote control between a daemon and paired devices, in one process, on loopback addresses.

use std::sync::Arc;

use sluice_core::engine::{Event, PairOutcome, RelayModeChoice, redeem};
use sluice_core::ticket::Ticket;
use tokio::task::JoinHandle;

use super::*;
use crate::proto::{self, ListJobsRequest, VersionRequest, WatchEventsRequest};
use crate::roots::Roots;

/// A daemon on loopback, with its control listener served until the test ends.
struct Daemon {
    service: Service,
    listener: Arc<Listener>,
    _serving: JoinHandle<Result<(), ApiError>>,
}

impl Daemon {
    async fn start(dir: &std::path::Path) -> Self {
        let home = Home::open(&dir.join("daemon")).unwrap();
        let listener = Listener::bind(&home, RelayModeChoice::Loopback, None)
            .await
            .unwrap();
        let service = Service::new(
            home,
            Roots::open(&[]).unwrap(),
            RelayModeChoice::Loopback,
            Some(listener.clone()),
        );
        let serving = tokio::spawn({
            let service = service.clone();
            let listener = listener.clone();
            async move { serve(service, &listener, std::future::pending()).await }
        });
        Self {
            service,
            listener,
            _serving: serving,
        }
    }

    /// Pairs a new device home called `name` with `grant`, and answers the device's home and the
    /// daemon as the device saved it.
    async fn pair(
        &self,
        dir: &std::path::Path,
        name: &str,
        grant: proto::Grant,
    ) -> (Home, PairedDaemon) {
        let text = self
            .service
            .create_pairing(
                proto::CreatePairingRequest {
                    grant: grant as i32,
                    ttl_seconds: 0,
                    label: name.to_string(),
                },
                None,
            )
            .unwrap()
            .ticket
            .unwrap()
            .text;
        let home = Home::open(&dir.join(name)).unwrap();
        let outcome = redeem(&home, &text).await.unwrap();
        assert!(matches!(outcome, PairOutcome::Accepted(_)), "{outcome:?}");
        (home, saved(&text, name))
    }

    /// Revokes the device called `label`.
    fn revoke(&self, label: &str) {
        let devices = self.service.list_devices().unwrap().devices;
        let device = devices.iter().find(|d| d.label == label).unwrap();
        let revoked = self
            .service
            .revoke_device(proto::RevokeDeviceRequest {
                endpoint_id: device.endpoint_id.clone(),
            })
            .unwrap();
        assert!(revoked.revoked);
    }
}

/// The daemon a pairing ticket names, as `sluice pair --redeem` saves it.
fn saved(text: &str, name: &str) -> PairedDaemon {
    let ticket = Ticket::decode(text).unwrap();
    PairedDaemon {
        name: name.to_string(),
        endpoint_id: *ticket.endpoint_id(),
        addrs: ticket.addrs().to_vec(),
        relay: None,
        grant: Grant::Deliver,
        paired_ms: 0,
    }
}

/// A call that never reached the service: the daemon closed the stream before reading one, so the
/// per-call check never saw it either.
async fn refused_before_a_call(home: &Home, daemon: PairedDaemon) {
    let remote = Remote::bind(home, daemon).await.unwrap();
    let answer = match remote.client().await {
        Ok(mut client) => client.version(VersionRequest {}).await.err(),
        Err(_) => None,
    };
    if let Some(status) = answer {
        assert_ne!(
            status.code(),
            tonic::Code::PermissionDenied,
            "the call was read: {status:?}"
        );
    }
    remote.close().await;
}

/// A device with a `control` grant makes a unary call on one connection and watches a job on a
/// second; a revoke ends the watch and the next call is refused, and the listener goes off with
/// the last grant.
#[tokio::test(flavor = "multi_thread")]
async fn a_control_device_calls_and_watches_until_it_is_revoked() {
    let dir = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(dir.path()).await;
    assert!(!daemon.listener.serves_control(), "off with no grant");
    let (home, saved) = daemon
        .pair(dir.path(), "phone", proto::Grant::Control)
        .await;
    assert!(daemon.listener.serves_control(), "on with the first grant");

    let remote = Remote::bind(&home, saved).await.unwrap();
    let mut calls = remote.client().await.unwrap();
    let version = calls.version(VersionRequest {}).await.unwrap().into_inner();
    assert_eq!(version.version, env!("CARGO_PKG_VERSION"));

    let job = daemon
        .service
        .jobs()
        .start(proto::JobKind::Receive, None)
        .unwrap();
    let mut watch = remote.client().await.unwrap();
    let mut events = watch
        .watch_events(WatchEventsRequest {
            job_id: job.id.clone(),
        })
        .await
        .unwrap()
        .into_inner();
    let jobs = calls.list_jobs(ListJobsRequest::default()).await.unwrap();
    assert_eq!(
        jobs.into_inner().jobs.len(),
        1,
        "the other connection still answers"
    );
    job.observe(&Event::Progress { bytes: 1, total: 2 });
    let event = events.message().await.unwrap().unwrap();
    assert_eq!(event.event.unwrap().job_id, job.id);

    daemon.revoke("phone");
    let after = tokio::time::timeout(Duration::from_secs(10), events.message())
        .await
        .expect("the revoke ended the watch");
    assert!(!matches!(after, Ok(Some(_))), "{after:?}");
    assert!(calls.version(VersionRequest {}).await.is_err());
    assert!(!daemon.listener.serves_control(), "off with the last grant");
    remote.close().await;
    daemon.listener.stop();
}

/// A device that holds only `deliver`, and one that never paired, are closed when they open the
/// stream, before a call is read, while the listener is on for another device.
#[tokio::test(flavor = "multi_thread")]
async fn a_deliver_device_and_an_unpaired_one_are_refused_before_a_call() {
    let dir = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(dir.path()).await;
    let (_control, _) = daemon
        .pair(dir.path(), "phone", proto::Grant::Control)
        .await;
    let (deliver, saved) = daemon
        .pair(dir.path(), "laptop", proto::Grant::Deliver)
        .await;
    assert!(daemon.listener.serves_control());

    refused_before_a_call(&deliver, saved.clone()).await;
    let stranger = Home::open(&dir.path().join("stranger")).unwrap();
    refused_before_a_call(&stranger, saved).await;
    daemon.listener.stop();
}

/// With no `control` grant the daemon does not offer the ALPN, so no control connection reaches
/// it; the engine's tests dial it.
#[tokio::test(flavor = "multi_thread")]
async fn the_listener_is_off_without_a_control_grant() {
    let dir = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(dir.path()).await;
    let _ = daemon
        .pair(dir.path(), "laptop", proto::Grant::Deliver)
        .await;
    assert!(!daemon.listener.serves_control());
    daemon.listener.stop();
}

/// Over remote control a device makes deliver tickets but not control ones, revokes itself but no
/// other device, and may stop the daemon; the tickets it made go with its revoke.
#[tokio::test(flavor = "multi_thread")]
async fn a_remote_device_has_the_least_it_needs() {
    let dir = tempfile::tempdir().unwrap();
    let daemon = Daemon::start(dir.path()).await;
    let (home, saved) = daemon
        .pair(dir.path(), "phone", proto::Grant::Control)
        .await;
    let _ = daemon
        .pair(dir.path(), "laptop", proto::Grant::Deliver)
        .await;
    let remote = Remote::bind(&home, saved).await.unwrap();
    let mut client = remote.client().await.unwrap();
    let ask = |grant: proto::Grant| proto::CreatePairingRequest {
        grant: grant as i32,
        ttl_seconds: 0,
        label: String::new(),
    };

    let control = client.create_pairing(ask(proto::Grant::Control)).await;
    assert_eq!(
        control.unwrap_err().code(),
        tonic::Code::PermissionDenied,
        "no control ticket over remote"
    );
    let deliver = client
        .create_pairing(ask(proto::Grant::Deliver))
        .await
        .unwrap()
        .into_inner()
        .ticket
        .unwrap()
        .text;

    let devices = daemon.service.list_devices().unwrap().devices;
    let id_of = |label: &str| {
        devices
            .iter()
            .find(|d| d.label == label)
            .unwrap()
            .endpoint_id
            .clone()
    };
    let other = client
        .revoke_device(proto::RevokeDeviceRequest {
            endpoint_id: id_of("laptop"),
        })
        .await;
    assert_eq!(other.unwrap_err().code(), tonic::Code::PermissionDenied);
    assert_eq!(daemon.service.list_devices().unwrap().devices.len(), 2);

    let stopped = client.shutdown(proto::ShutdownRequest {}).await;
    assert!(stopped.is_ok(), "{stopped:?}");

    // The revoke closes the connection the call came on, so the answer may not arrive; the list
    // says what happened.
    let _ = client
        .revoke_device(proto::RevokeDeviceRequest {
            endpoint_id: id_of("phone").to_uppercase(),
        })
        .await;
    let left = daemon.service.list_devices().unwrap().devices;
    assert!(
        left.iter().all(|d| d.label != "phone"),
        "a device may revoke itself"
    );

    // The deliver ticket the revoked device made is forgotten with it.
    let late = Home::open(&dir.path().join("late")).unwrap();
    assert_eq!(redeem(&late, &deliver).await.unwrap(), PairOutcome::Refused);
    remote.close().await;
    daemon.listener.stop();
}

/// The per-call check admits a `control` grant and nothing else, and a call with no peer.
#[test]
fn every_call_reads_the_grant_again() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path()).unwrap();
    let devices = Devices::open(dir.path());
    devices.grant_to([1; 32], Grant::Control, 1, None).unwrap();
    devices.grant_to([2; 32], Grant::Deliver, 1, None).unwrap();
    let call = |peer: Option<[u8; 32]>| {
        let mut request = Request::new(());
        if let Some(peer) = peer {
            request.extensions_mut().insert(Peer::new(peer));
        }
        check_grant(&devices, &request)
    };
    assert!(call(Some([1; 32])).is_ok());
    assert!(call(Some([2; 32])).is_err(), "deliver is not control");
    assert!(call(Some([3; 32])).is_err(), "no grant");
    assert!(call(None).is_err(), "no peer");
    devices.revoke(&[1; 32]).unwrap();
    assert!(
        call(Some([1; 32])).is_err(),
        "a revoke is seen by the next call"
    );
}
