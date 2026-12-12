//! Remote control over iroh, `SPEC.md` section 11.4: the same service, served to a paired device
//! with a `control` grant on `/sluice/control/1`, and the client a device drives it with.
//!
//! The engine accepts each connection's one stream and checks the grant before a byte of it is
//! read. Here that stream becomes one connection of the gRPC server, the same server the socket
//! has, and every call checks the grant again, so a call that races a revoke is refused.

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use hyper_util::rt::TokioIo;
use sluice_core::Home;
use sluice_core::device::{Devices, Grant};
use sluice_core::engine::{ControlDialer, ControlStream, Listener};
use sluice_core::paired::PairedDaemon;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::ReceiverStream;
use tonic::service::interceptor::InterceptedService;
use tonic::transport::server::Connected;
use tonic::transport::{Endpoint, Uri};
use tonic::{Request, Status};
use tower::service_fn;

use crate::client::Client;
use crate::error::ApiError;
use crate::grpc::{self, Grpc, MAX_MESSAGE_BYTES};
use crate::proto::control_service_client::ControlServiceClient;
use crate::service::Service;

/// The HTTP/2 window of one call. A watcher's full buffer is 256 events of a few hundred bytes
/// each, far less than this, so a call that is not read fills its own window and never the
/// connection's.
const STREAM_WINDOW: u32 = 1024 * 1024;

/// The HTTP/2 window of one connection: room for eight calls whose windows are full, so a watch
/// that is not read does not stall another call.
const CONNECTION_WINDOW: u32 = 8 * STREAM_WINDOW;

/// How long a device waits for the daemon to answer its control connection.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// How often the daemon pings a control connection over HTTP/2, and how long it waits for the
/// answer before it closes the connection, so a device that went away gives its place back.
const KEEPALIVE: Duration = Duration::from_secs(30);
const KEEPALIVE_TIMEOUT: Duration = Duration::from_secs(20);

/// The device at the other end of a control connection, which the server puts beside every call
/// it reads from that connection, with the calls that connection has in flight.
#[derive(Clone)]
pub(crate) struct Peer {
    pub(crate) id: [u8; 32],
    activity: Arc<idle::Activity>,
}

impl Peer {
    pub(crate) fn new(id: [u8; 32]) -> Self {
        Self {
            id,
            activity: idle::Activity::new(),
        }
    }
}

/// A control stream as the gRPC server reads it.
struct Io(ControlStream, Peer);

impl AsyncRead for Io {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_read(cx, buf)
    }
}

impl AsyncWrite for Io {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.0).poll_write(cx, data)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.0).poll_shutdown(cx)
    }
}

impl Connected for Io {
    type ConnectInfo = Peer;

    fn connect_info(&self) -> Self::ConnectInfo {
        self.1.clone()
    }
}

/// Refuses a call from a device that holds no `control` grant now. The grant is read from the
/// daemon's list on every call, not from the connection.
fn check_grant(devices: &Devices, request: &Request<()>) -> Result<(), Status> {
    match request.extensions().get::<Peer>() {
        Some(peer) if devices.allows(&peer.id, Grant::Control) => Ok(()),
        _ => Err(Status::permission_denied(
            "this device holds no control grant on this daemon",
        )),
    }
}

/// Serves `service` on the control streams `listener` accepts, until `shutdown` resolves. A
/// listener whose streams another server already took serves nothing here.
pub(crate) async fn serve(
    service: Service,
    listener: &Listener,
    shutdown: impl Future<Output = ()>,
) -> Result<(), ApiError> {
    let Some(streams) = listener.control_streams() else {
        return Ok(());
    };
    let devices = listener.devices().clone();
    let incoming = ReceiverStream::new(streams).map(|stream| {
        let peer = Peer::new(stream.peer());
        idle::watch(Arc::clone(&peer.activity), stream.closer());
        Ok::<_, io::Error>(Io(stream, peer))
    });
    let checked = InterceptedService::new(Grpc::server(service), move |request: Request<()>| {
        check_grant(&devices, &request)?;
        Ok(request)
    });
    grpc::builder()
        .initial_stream_window_size(STREAM_WINDOW)
        .initial_connection_window_size(CONNECTION_WINDOW)
        .http2_keepalive_interval(Some(KEEPALIVE))
        .http2_keepalive_timeout(Some(KEEPALIVE_TIMEOUT))
        .add_service(idle::Counted(checked))
        .serve_with_incoming_shutdown(incoming, shutdown)
        .await
        .map_err(|e| ApiError::Failed(format!("the control listener failed: {e}")))
}

/// A daemon this device paired with, driven over iroh. Each [`Remote::client`] is one connection
/// with one stream, so a caller that watches a job takes a second client for `WatchEvents` and
/// keeps its other calls on the first, as `SPEC.md` section 11.4 says.
pub struct Remote {
    dialer: Arc<ControlDialer>,
    name: String,
}

impl Remote {
    /// Binds this device's endpoint, with the home's identity, for `daemon`.
    pub async fn bind(home: &Home, daemon: PairedDaemon) -> Result<Self, ApiError> {
        let name = daemon.name.clone();
        let dialer = ControlDialer::bind(home, daemon)
            .await
            .map_err(|error| ApiError::from_core(&error, ""))?;
        Ok(Self {
            dialer: Arc::new(dialer),
            name,
        })
    }

    /// A client on a connection of its own.
    pub async fn client(&self) -> Result<Client, ApiError> {
        // The address is never dialled: the connector opens the control stream.
        let dialer = Arc::clone(&self.dialer);
        let channel = Endpoint::from_static("http://control.invalid")
            .connect_timeout(CONNECT_TIMEOUT)
            .initial_stream_window_size(STREAM_WINDOW)
            .initial_connection_window_size(CONNECTION_WINDOW)
            .connect_with_connector(service_fn(move |_: Uri| {
                let dialer = Arc::clone(&dialer);
                async move {
                    let stream = dialer
                        .open()
                        .await
                        .map_err(|e| io::Error::other(e.to_string()))?;
                    Ok::<_, io::Error>(TokioIo::new(stream))
                }
            }))
            .await
            .map_err(|error| {
                ApiError::Unavailable(format!(
                    "the paired daemon {} did not answer on its control connection: {}; it may \
                     be stopped, or this device holds no control grant there",
                    self.name,
                    deepest(&error)
                ))
            })?;
        Ok(ControlServiceClient::new(channel)
            .max_decoding_message_size(MAX_MESSAGE_BYTES)
            .max_encoding_message_size(MAX_MESSAGE_BYTES))
    }

    /// Closes this device's endpoint and every connection its clients hold.
    pub async fn close(&self) {
        self.dialer.close().await;
    }
}

/// The innermost cause of `error`, which is the sentence that says what went wrong.
fn deepest(error: &(dyn std::error::Error + 'static)) -> String {
    let mut at = error;
    while let Some(source) = at.source() {
        at = source;
    }
    at.to_string()
}

mod idle;

#[cfg(test)]
mod tests;
