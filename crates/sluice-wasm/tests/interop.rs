//! The tab's hybrid group against the reference implementation, without a browser.
//!
//! A client with the provider the tab carries, `ring` plus RustCrypto's ML-KEM-768, and a server
//! with `aws-lc-rs`'s, which is the one the native build uses, complete a handshake on loopback and
//! both say which group they agreed on. The handshake would fail on a different secret, so a passing
//! test is the combiner matching the reference: the same shares, in the same order, hashed the same
//! way. A server that only knows `X25519` gets no handshake at all.
#![cfg(not(target_arch = "wasm32"))]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;

use iroh::{
    Endpoint, RelayMode,
    address_lookup::MemoryLookup,
    endpoint::{Connection, presets},
    protocol::{AcceptError, ProtocolHandler, Router},
};
use rustls::{NamedGroup, crypto::CryptoProvider};
use sluice_wasm::pq::{HYBRID_NAME, Probe, provider_with, wrap};

const ALPN: &[u8] = b"sluice-test/pq/1";

/// Answers two bytes with the same two, so the handshake is a connection both ends have used.
#[derive(Debug)]
struct Echo;

impl ProtocolHandler for Echo {
    async fn accept(&self, connection: Connection) -> Result<(), AcceptError> {
        let Ok((mut send, mut recv)) = connection.accept_bi().await else {
            return Ok(());
        };
        let mut bytes = [0u8; 2];
        if recv.read_exact(&mut bytes).await.is_ok() {
            let _ = send.write_all(&bytes).await;
            let _ = send.finish();
        }
        connection.closed().await;
        Ok(())
    }
}

/// The native provider with the groups `keep` allows, each wrapped so the probe records the one
/// that completes.
fn native(probe: &'static Probe, keep: fn(NamedGroup) -> bool) -> Arc<CryptoProvider> {
    let aws = rustls::crypto::aws_lc_rs::default_provider();
    let kx_groups = aws
        .kx_groups
        .iter()
        .filter(|group| keep(group.name()))
        .map(|group| wrap(*group, probe))
        .collect();
    Arc::new(CryptoProvider { kx_groups, ..aws })
}

async fn server(provider: Arc<CryptoProvider>) -> (Endpoint, Router) {
    let endpoint = Endpoint::builder(presets::Empty)
        .crypto_provider(provider)
        .relay_mode(RelayMode::Disabled)
        .bind()
        .await
        .unwrap();
    let router = Router::builder(endpoint.clone()).accept(ALPN, Echo).spawn();
    (endpoint, router)
}

async fn tab(probe: &'static Probe, server: &Endpoint) -> Endpoint {
    let lookup = MemoryLookup::new();
    lookup.add_endpoint_info(server.addr());
    Endpoint::builder(presets::Empty)
        .crypto_provider(provider_with(probe))
        .relay_mode(RelayMode::Disabled)
        .address_lookup(lookup)
        .bind()
        .await
        .unwrap()
}

#[tokio::test]
async fn the_tabs_hybrid_is_the_group_the_native_provider_agrees_on() {
    let server_probe = Probe::new();
    let (endpoint, router) = server(native(server_probe, |_| true)).await;
    let client_probe = Probe::new();
    let client = tab(client_probe, &endpoint).await;

    let connection = client.connect(endpoint.addr(), ALPN).await.unwrap();
    let (mut send, mut recv) = connection.open_bi().await.unwrap();
    send.write_all(b"pq").await.unwrap();
    send.finish().unwrap();
    let mut reply = [0u8; 2];
    recv.read_exact(&mut reply).await.unwrap();
    assert_eq!(&reply, b"pq");
    assert_eq!(client_probe.agreed(), Some(HYBRID_NAME));
    assert_eq!(server_probe.agreed(), Some(HYBRID_NAME));

    connection.close(0u32.into(), b"done");
    client.close().await;
    router.shutdown().await.unwrap();
}

#[tokio::test]
async fn a_peer_that_only_knows_x25519_gets_no_handshake() {
    let server_probe = Probe::new();
    let (endpoint, router) = server(native(server_probe, |g| g == NamedGroup::X25519)).await;
    let client_probe = Probe::new();
    let client = tab(client_probe, &endpoint).await;

    assert!(client.connect(endpoint.addr(), ALPN).await.is_err());
    assert_eq!(client_probe.agreed(), None);
    assert_eq!(server_probe.agreed(), None);

    client.close().await;
    router.shutdown().await.unwrap();
}
