//! The gRPC face of the service: each call of the generated server trait is one method of
//! [`Service`], and the only code here is the conversion of its answer into a status.

use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use tokio::sync::{mpsc, oneshot};
use tokio_stream::Stream;
use tokio_stream::wrappers::ReceiverStream;
use tonic::{Request, Response, Status};

use crate::hub::STALL_LIMIT;
use crate::proto::control_service_server::{ControlService, ControlServiceServer};
use crate::proto::{self, WatchEventsResponse};
use crate::remote::Peer;
use crate::service::Service;

/// The largest message either side sends or accepts. The control plane carries no file byte, and
/// the biggest answer is a list of names, so a megabyte is far more than a call needs.
pub const MAX_MESSAGE_BYTES: usize = 1024 * 1024;

/// How many calls one connection may have open at once.
const MAX_STREAMS: u32 = 64;

/// How often a watch that waits for room in its call looks at its own buffer.
const STALL_CHECK: Duration = Duration::from_secs(1);

/// The service as the generated server wants it.
pub(crate) struct Grpc(pub(crate) Service);

impl Grpc {
    /// The server for `service`, with the message size limit in both directions.
    pub(crate) fn server(service: Service) -> ControlServiceServer<Self> {
        ControlServiceServer::new(Self(service))
            .max_decoding_message_size(MAX_MESSAGE_BYTES)
            .max_encoding_message_size(MAX_MESSAGE_BYTES)
    }
}

/// The transport's server builder with the daemon's limits.
pub(crate) fn builder() -> tonic::transport::Server {
    tonic::transport::Server::builder().max_concurrent_streams(Some(MAX_STREAMS))
}

#[tonic::async_trait]
impl ControlService for Grpc {
    async fn start_send(
        &self,
        request: Request<proto::StartSendRequest>,
    ) -> Result<Response<proto::StartSendResponse>, Status> {
        Ok(Response::new(
            self.0.start_send(request.into_inner()).await?,
        ))
    }

    async fn start_receive(
        &self,
        request: Request<proto::StartReceiveRequest>,
    ) -> Result<Response<proto::StartReceiveResponse>, Status> {
        Ok(Response::new(
            self.0.start_receive(request.into_inner()).await?,
        ))
    }

    async fn inspect_ticket(
        &self,
        request: Request<proto::InspectTicketRequest>,
    ) -> Result<Response<proto::InspectTicketResponse>, Status> {
        Ok(Response::new(
            self.0.inspect_ticket(request.into_inner()).await?,
        ))
    }

    async fn list_jobs(
        &self,
        request: Request<proto::ListJobsRequest>,
    ) -> Result<Response<proto::ListJobsResponse>, Status> {
        Ok(Response::new(self.0.list_jobs(&request.into_inner())))
    }

    type WatchEventsStream = Watch;

    async fn watch_events(
        &self,
        request: Request<proto::WatchEventsRequest>,
    ) -> Result<Response<Self::WatchEventsStream>, Status> {
        let mut watcher = self.0.watch_events(&request.into_inner())?;
        // One slot: the buffer that matters is the watcher's, which has a bound and a gap marker.
        let (tx, rx) = mpsc::channel(1);
        let (end_tx, end) = oneshot::channel();
        tokio::spawn(async move {
            loop {
                let next = tokio::select! {
                    () = tx.closed() => break,
                    next = watcher.next() => next,
                };
                let Some(event) = next else { break };
                // Waits for room in the call. A client that stops reading leaves the call without
                // room and the watcher's buffer filling, and once either has lasted the limit the
                // call ends with the count of what the client did not get, the event in hand
                // among them. A quiet job still ends a watch nobody reads at its next event.
                let waiting = std::time::Instant::now();
                let permit = loop {
                    tokio::select! {
                        permit = tx.reserve() => break permit.ok(),
                        () = tokio::time::sleep(STALL_CHECK) => {
                            let stalled = watcher.stalled(STALL_LIMIT).or_else(|| {
                                (waiting.elapsed() >= STALL_LIMIT).then(|| watcher.missed())
                            });
                            if let Some(missed) = stalled {
                                let _ = end_tx.send(Status::resource_exhausted(format!(
                                    "the watcher fell behind and missed {} events; read ListJobs \
                                     again",
                                    missed + 1
                                )));
                                return;
                            }
                        }
                    }
                };
                let Some(permit) = permit else { break };
                permit.send(Ok(WatchEventsResponse { event: Some(event) }));
            }
        });
        Ok(Response::new(Watch {
            events: ReceiverStream::new(rx),
            end: Some(end),
        }))
    }

    async fn cancel_job(
        &self,
        request: Request<proto::CancelJobRequest>,
    ) -> Result<Response<proto::CancelJobResponse>, Status> {
        Ok(Response::new(self.0.cancel_job(&request.into_inner())?))
    }

    async fn version(
        &self,
        _request: Request<proto::VersionRequest>,
    ) -> Result<Response<proto::VersionResponse>, Status> {
        Ok(Response::new(self.0.version()))
    }

    async fn doctor(
        &self,
        _request: Request<proto::DoctorRequest>,
    ) -> Result<Response<proto::DoctorResponse>, Status> {
        Ok(Response::new(self.0.doctor().await?))
    }

    async fn list_roots(
        &self,
        _request: Request<proto::ListRootsRequest>,
    ) -> Result<Response<proto::ListRootsResponse>, Status> {
        Ok(Response::new(self.0.list_roots()))
    }

    async fn list_entries(
        &self,
        request: Request<proto::ListEntriesRequest>,
    ) -> Result<Response<proto::ListEntriesResponse>, Status> {
        Ok(Response::new(
            self.0.list_entries(request.into_inner()).await?,
        ))
    }

    async fn create_pairing(
        &self,
        request: Request<proto::CreatePairingRequest>,
    ) -> Result<Response<proto::CreatePairingResponse>, Status> {
        // A paired device makes deliver tickets only: a control device that could make another
        // control device would outlive its own revoke. Its tickets are forgotten with it.
        let issuer = request.extensions().get::<Peer>().map(|peer| peer.id);
        let request = request.into_inner();
        if issuer.is_some() && request.grant == proto::Grant::Control as i32 {
            return Err(Status::permission_denied(
                "a paired device makes deliver tickets only; a control ticket is made on the \
                 daemon's own computer",
            ));
        }
        Ok(Response::new(self.0.create_pairing(request, issuer)?))
    }

    async fn list_devices(
        &self,
        _request: Request<proto::ListDevicesRequest>,
    ) -> Result<Response<proto::ListDevicesResponse>, Status> {
        Ok(Response::new(self.0.list_devices()?))
    }

    async fn rename_device(
        &self,
        request: Request<proto::RenameDeviceRequest>,
    ) -> Result<Response<proto::RenameDeviceResponse>, Status> {
        Ok(Response::new(self.0.rename_device(request.into_inner())?))
    }

    async fn revoke_device(
        &self,
        request: Request<proto::RevokeDeviceRequest>,
    ) -> Result<Response<proto::RevokeDeviceResponse>, Status> {
        // A paired device revokes only itself; the daemon's own user revokes any device.
        let caller = request.extensions().get::<Peer>().map(|peer| peer.id);
        let request = request.into_inner();
        if let Some(caller) = caller
            && !request
                .endpoint_id
                .eq_ignore_ascii_case(&sluice_core::paired::hex(&caller))
        {
            return Err(Status::permission_denied(
                "a paired device revokes only itself; other devices are revoked on the daemon's \
                 own computer",
            ));
        }
        Ok(Response::new(self.0.revoke_device(request)?))
    }

    async fn shutdown(
        &self,
        _request: Request<proto::ShutdownRequest>,
    ) -> Result<Response<proto::ShutdownResponse>, Status> {
        Ok(Response::new(self.0.shutdown()))
    }
}

/// The events of one watch, and then the status that ended it when the watcher fell behind.
pub struct Watch {
    events: ReceiverStream<Result<WatchEventsResponse, Status>>,
    end: Option<oneshot::Receiver<Status>>,
}

impl Stream for Watch {
    type Item = Result<WatchEventsResponse, Status>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        match Pin::new(&mut self.events).poll_next(cx) {
            Poll::Ready(None) => {}
            other => return other,
        }
        // The forwarding task has ended, and it sends a status before it does when it ends the
        // call, so the receiver is ready either way.
        match self.end.take().map(|mut end| end.try_recv()) {
            Some(Ok(status)) => Poll::Ready(Some(Err(status))),
            _ => Poll::Ready(None),
        }
    }
}
