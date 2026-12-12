//! The engine's side of remote control, `SPEC.md` section 11.4: who may open the one stream, how
//! long it may take, how many connections there are, and the tickets a revoked device leaves.

use std::time::Duration;

use iroh::endpoint::Connection;

use super::paired::{listener, peer, redeem};
use crate::device::Grant;
use crate::engine::ALPN_CONTROL;
use crate::engine::paired::Listener;

/// A device endpoint with a `control` grant on `listener`.
async fn control_device(listener: &Listener) -> iroh::Endpoint {
    let device = peer().await;
    let ticket = listener.pair(Grant::Control, None, None, None).unwrap();
    assert_eq!(redeem(&device, listener, &ticket.text).await, Some(0x00));
    device
}

async fn dial(device: &iroh::Endpoint, listener: &Listener) -> Connection {
    device
        .connect(listener.endpoint().addr(), ALPN_CONTROL)
        .await
        .unwrap()
}

/// Opens the connection's stream and writes one byte, so the daemon sees it open.
async fn open(conn: &Connection) -> (iroh::endpoint::SendStream, iroh::endpoint::RecvStream) {
    let (mut send, recv) = conn.open_bi().await.unwrap();
    send.write_all(b"x").await.unwrap();
    (send, recv)
}

/// The reason the daemon closed `conn` with, waiting at most a few seconds for it.
async fn closed_with(conn: &Connection) -> String {
    let error = tokio::time::timeout(Duration::from_secs(5), conn.closed())
        .await
        .expect("the daemon closed the connection");
    format!("{error:?}")
}

/// The ALPN is offered with the first `control` grant and withdrawn with the last.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_control_alpn_follows_the_control_grants() {
    let dir = tempfile::tempdir().unwrap();
    let (_home, listener) = listener(&dir).await;
    assert!(!listener.serves_control());
    let device = control_device(&listener).await;
    assert!(listener.serves_control());
    assert!(listener.revoke(device.id().as_bytes()).unwrap());
    assert!(!listener.serves_control());
    listener.stop();
}

/// A connection that does not open its stream in time is closed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_connection_that_opens_no_stream_is_closed() {
    let dir = tempfile::tempdir().unwrap();
    let (_home, listener) = listener(&dir).await;
    let _streams = listener.control_streams().unwrap();
    let device = control_device(&listener).await;
    let conn = dial(&device, &listener).await;
    assert!(closed_with(&conn).await.contains("refused"));
    listener.stop();
}

/// A second stream on a connection closes the connection.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_stream_closes_the_connection() {
    let dir = tempfile::tempdir().unwrap();
    let (_home, listener) = listener(&dir).await;
    let mut streams = listener.control_streams().unwrap();
    let device = control_device(&listener).await;
    let conn = dial(&device, &listener).await;
    let _first = open(&conn).await;
    let _served = streams.recv().await.unwrap();
    let _second = open(&conn).await;
    assert!(
        closed_with(&conn)
            .await
            .contains("one stream per connection")
    );
    listener.stop();
}

/// The daemon serves 32 control connections, and closes the 33rd.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_thirty_third_connection_is_closed() {
    let dir = tempfile::tempdir().unwrap();
    let (_home, listener) = listener(&dir).await;
    let mut streams = listener.control_streams().unwrap();
    let device = control_device(&listener).await;
    let mut kept = Vec::new();
    for _ in 0..crate::engine::MAX_CONTROL_CONNECTIONS {
        let conn = dial(&device, &listener).await;
        let opened = open(&conn).await;
        let served = streams.recv().await.unwrap();
        kept.push((conn, opened, served));
    }
    let extra = dial(&device, &listener).await;
    assert!(
        closed_with(&extra)
            .await
            .contains("too many control connections")
    );
    // One that ends gives its place back once the daemon's handler for it has ended.
    let (conn, _, served) = kept.pop().unwrap();
    drop(served);
    let _ = conn.closed().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let again = dial(&device, &listener).await;
    let _opened = open(&again).await;
    assert!(
        tokio::time::timeout(Duration::from_secs(5), streams.recv())
            .await
            .unwrap()
            .is_some(),
        "a place came free"
    );
    listener.stop();
}

/// A ticket a device asked for over remote control is forgotten when that device is revoked.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_revoked_device_leaves_no_ticket_behind() {
    let dir = tempfile::tempdir().unwrap();
    let (_home, listener) = listener(&dir).await;
    let issuer = control_device(&listener).await;
    let ticket = listener
        .pair(Grant::Deliver, None, None, Some(*issuer.id().as_bytes()))
        .unwrap();
    assert!(listener.revoke(issuer.id().as_bytes()).unwrap());
    let other = peer().await;
    assert_eq!(redeem(&other, &listener, &ticket.text).await, Some(0x01));
    listener.stop();
}
