//! Remote control, `SPEC.md` section 11.4: the daemon's side of `/sluice/control/1`. This module
//! decides who may open the one stream a connection carries and hands that stream on; the control
//! service that reads gRPC from it lives above the engine, which knows nothing of the schema.

use std::{
    io,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};

use iroh::{
    Endpoint,
    endpoint::{Connection, RecvStream, SendStream, VarInt},
    protocol::{AcceptError, ProtocolHandler},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, ReadBuf},
    sync::{OwnedSemaphorePermit, Semaphore, mpsc},
};

use super::limits::{Held, HeldGuard};
use crate::device::{Devices, Grant};
use crate::engine::{ALPN_CONTROL, ALPN_DELIVER, ALPN_REGISTERED};

/// How many control connections the daemon serves at once, the number the local listener has.
pub const MAX_CONTROL_CONNECTIONS: usize = 32;

/// The close reason a peer reads when it is not served. It says nothing of the grants.
const REFUSED: &[u8] = b"refused";

/// How long a connection may take to open its stream.
const OPEN_WAIT: Duration = Duration::from_secs(10);

/// One control connection's stream, which carries HTTP/2 both ways. It keeps the connection open
/// while it lives, and on the daemon's side it holds the connection's place among the 32 and its
/// entry in the list a revoke closes.
pub struct ControlStream {
    peer: [u8; 32],
    send: SendStream,
    recv: RecvStream,
    conn: Connection,
    _place: Option<OwnedSemaphorePermit>,
    _held: Option<HeldGuard>,
}

impl ControlStream {
    /// The endpoint id at the other end, from the authenticated connection.
    pub fn peer(&self) -> [u8; 32] {
        self.peer
    }

    /// A stream the device side opened on `conn`.
    pub(super) fn dialled(conn: Connection, send: SendStream, recv: RecvStream) -> Self {
        Self {
            peer: *conn.remote_id().as_bytes(),
            send,
            recv,
            conn,
            _place: None,
            _held: None,
        }
    }
}

impl Drop for ControlStream {
    fn drop(&mut self) {
        // The connection carries this one stream, so it ends with it.
        self.conn.close(VarInt::from_u32(0), b"done");
    }
}

impl AsyncRead for ControlStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        AsyncRead::poll_read(Pin::new(&mut self.recv), cx, buf)
    }
}

impl AsyncWrite for ControlStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        AsyncWrite::poll_write(Pin::new(&mut self.send), cx, data)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        AsyncWrite::poll_flush(Pin::new(&mut self.send), cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        AsyncWrite::poll_shutdown(Pin::new(&mut self.send), cx)
    }
}

/// Whether the control ALPN is offered, and the queue of streams the control service reads.
///
/// The listener is off until a `control` grant exists: the ALPN is left out of the endpoint's list,
/// so a connection that offers only it is closed at the handshake. It goes on when a pairing writes
/// the first `control` grant and off when a revoke removes the last.
pub(super) struct ControlGate {
    endpoint: Endpoint,
    devices: Devices,
    /// Whether the daemon serves delivery, so the list it sets keeps that ALPN.
    deliver: bool,
    places: Arc<Semaphore>,
    streams: mpsc::Sender<ControlStream>,
}

impl ControlGate {
    pub(super) fn new(
        endpoint: Endpoint,
        devices: Devices,
        deliver: bool,
        streams: mpsc::Sender<ControlStream>,
    ) -> Self {
        Self {
            endpoint,
            devices,
            deliver,
            places: Arc::new(Semaphore::new(MAX_CONTROL_CONNECTIONS)),
            streams,
        }
    }

    /// Whether any device holds a `control` grant. A grants file that cannot be read holds none.
    pub(super) fn is_on(&self) -> bool {
        self.devices
            .list()
            .is_ok_and(|devices| devices.iter().any(|d| d.grant.includes(Grant::Control)))
    }

    /// Sets the endpoint's ALPNs in the order of `SPEC.md` section 3, with the control ALPN only
    /// while a `control` grant exists.
    pub(super) fn refresh(&self) {
        let control = self.is_on();
        let alpns = ALPN_REGISTERED
            .iter()
            .map(|(alpn, _)| *alpn)
            .filter(|alpn| match *alpn {
                ALPN_DELIVER => self.deliver,
                ALPN_CONTROL => control,
                _ => true,
            })
            .map(<[u8]>::to_vec)
            .collect();
        self.endpoint.set_alpns(alpns);
    }
}

/// The handler of `/sluice/control/1` on the daemon's endpoint.
pub(super) struct ControlHandler {
    pub(super) gate: Arc<ControlGate>,
    pub(super) held: Held,
}

impl std::fmt::Debug for ControlHandler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ControlHandler").finish_non_exhaustive()
    }
}

impl ProtocolHandler for ControlHandler {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        let peer = *conn.remote_id().as_bytes();
        if !self.gate.devices.allows(&peer, Grant::Control) {
            conn.close(VarInt::from_u32(0), REFUSED);
            return Ok(());
        }
        let held = self.held.hold(&conn);
        let Ok(Ok((send, recv))) = tokio::time::timeout(OPEN_WAIT, conn.accept_bi()).await else {
            conn.close(VarInt::from_u32(0), REFUSED);
            return Ok(());
        };
        // The grant is read again when the stream opens, before a byte of it is read, because a
        // revoke can land in between, and the service reads it once more for every call.
        if !self.gate.devices.allows(&peer, Grant::Control) {
            conn.close(VarInt::from_u32(0), REFUSED);
            return Ok(());
        }
        let Ok(place) = Arc::clone(&self.gate.places).try_acquire_owned() else {
            conn.close(VarInt::from_u32(0), b"too many control connections");
            return Ok(());
        };
        let stream = ControlStream {
            peer,
            send,
            recv,
            conn: conn.clone(),
            _place: Some(place),
            _held: Some(held),
        };
        if self.gate.streams.send(stream).await.is_err() {
            // No control service reads the queue, so the daemon serves no call.
            conn.close(VarInt::from_u32(0), REFUSED);
            return Ok(());
        }
        // One stream per connection: a second one, either way, closes the connection.
        tokio::select! {
            _ = conn.accept_bi() => conn.close(VarInt::from_u32(0), b"one stream per connection"),
            _ = conn.accept_uni() => conn.close(VarInt::from_u32(0), b"one stream per connection"),
            _ = conn.closed() => {}
        }
        Ok(())
    }
}
