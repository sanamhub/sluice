//! One TLS listener that serves `iroh-relay` at `/relay` and the meeting place at `/meet`, the
//! plain-HTTP captive-portal check, QUIC address discovery on its own port, and metrics when the
//! config asks for them.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use bytes::Bytes;
use http::{HeaderMap, Method, Request, Response, StatusCode};
use http_body_util::Full;
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use iroh_relay::KeyCache;
use iroh_relay::server::http_server::{
    BytesBody, Handlers, HyperError, HyperResult, RelayService, TlsConfig,
};
use iroh_relay::server::{ClientRateLimit, Metrics, QuicConfig, Server, ServerConfig};
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio::net::{TcpListener, TcpSocket};
use tokio::task::JoinHandle;

use crate::config::Config;
use crate::meet::MeetHttp;
use crate::visitor::{Visitors, carry};

/// How long a connection has to finish TLS and the WebSocket handshake.
const ESTABLISH_TIMEOUT: Duration = Duration::from_secs(30);

/// A running relay. Dropping it aborts the listener tasks; [`Running::shutdown`] also stops QUIC.
pub struct Running {
    /// The address the relay service answers on, which a test connects to.
    pub addr: SocketAddr,
    listener: JoinHandle<()>,
    /// The loopback listener the counted connections reach the relay service through.
    inner: Option<JoinHandle<()>>,
    captive: Option<JoinHandle<()>>,
    server: Option<Server>,
}

impl Running {
    /// Stops every listener and the QUIC server.
    pub async fn shutdown(mut self) -> Result<()> {
        self.listener.abort();
        if let Some(inner) = self.inner.take() {
            inner.abort();
        }
        if let Some(captive) = self.captive.take() {
            captive.abort();
        }
        if let Some(server) = self.server.take() {
            server
                .shutdown()
                .await
                .context("cannot stop the QUIC server")?;
        }
        Ok(())
    }
}

/// Starts the relay from `config`. The listeners bind their configured addresses; a test passes
/// port 0 and reads [`Running::addr`].
pub async fn start(config: Config, meet: Option<Arc<MeetHttp>>) -> Result<Running> {
    let tls = config
        .tls
        .as_ref()
        .map(load_tls)
        .transpose()
        .context("cannot read the TLS certificate")?;
    let mut handlers = Handlers::default();
    // The routes `iroh-relay`'s own server registers beside `/relay`: a client's net report times
    // `/ping` to choose its home relay, and without TLS there is no QUIC address discovery to stand
    // in for it, so a relay on plain HTTP was never chosen. A tab's report fetches it across
    // origins, which is what the CORS header is for; the body is empty.
    handlers.insert((Method::GET, "/ping"), Box::new(probe));
    handlers.insert((Method::GET, "/generate_204"), Box::new(no_content));
    if let Some(meet) = &meet {
        handlers.insert((Method::GET, "/meet"), Box::new(meet.handler()));
    }
    let access = crate::access::build(
        &config.access,
        std::env::var("IROH_RELAY_HTTP_BEARER_TOKEN").ok(),
    )?;
    let mut builder = RelayService::builder()
        .handlers(handlers)
        .headers(HeaderMap::new())
        .key_cache(KeyCache::new(config.key_cache_capacity.unwrap_or(1024)))
        .access(access)
        .metrics(Arc::new(Metrics::default()))
        .min_protocol_version(config.min_protocol_version);
    if let Some(rate) = config.limits.client_rx {
        let mut limit = ClientRateLimit::new(rate);
        limit.max_burst_bytes = config.limits.max_burst_bytes;
        builder = builder.client_rx_ratelimit(limit);
    }
    if let Some(urls) = config.relay_urls.clone() {
        builder = builder.relay_urls(urls);
    }
    let service = builder
        .build()
        .context("the minimum protocol version needs relay URLs")?;

    let relay_bind = config.relay_bind_addr();
    let listener = bind(relay_bind, config.listen_backlog)
        .with_context(|| format!("cannot listen on {relay_bind}"))?;
    let addr = listener
        .local_addr()
        .context("cannot read the relay address")?;
    let tls_for_conn = tls.as_ref().map(|tls| TlsConfig::new(tls.clone()));
    let (listener, inner) = match config.visitor {
        None => (spawn_direct(listener, service.clone(), tls_for_conn), None),
        Some(limits) => {
            let (outer, inner) = spawn_counted(
                listener,
                service.clone(),
                tls_for_conn,
                Visitors::new(limits),
            )
            .await
            .context("cannot listen on loopback for the visitor limits")?;
            (outer, Some(inner))
        }
    };

    let captive = match (&tls, config.captive_bind_addr() != addr) {
        (Some(_), true) => {
            let address = config.captive_bind_addr();
            let captive_listener = TcpListener::bind(address)
                .await
                .with_context(|| format!("cannot listen on {address}"))?;
            Some(tokio::spawn(async move {
                loop {
                    let Ok((stream, _)) = captive_listener.accept().await else {
                        break;
                    };
                    tokio::spawn(async move {
                        let io = TokioIo::new(stream);
                        let service = service_fn(|request: Request<Incoming>| async move {
                            let status = if request.uri().path() == "/generate_204" {
                                StatusCode::NO_CONTENT
                            } else {
                                StatusCode::NOT_FOUND
                            };
                            Ok::<_, std::convert::Infallible>(
                                Response::builder()
                                    .status(status)
                                    .body(Full::new(Bytes::new()))
                                    .expect("a fixed response"),
                            )
                        });
                        let _ = hyper::server::conn::http1::Builder::new()
                            .serve_connection(io, service)
                            .await;
                    });
                }
            }))
        }
        _ => None,
    };

    let mut quic_server = None;
    if let (Some(tls), Some(quic_addr)) =
        (&tls, config.tls.as_ref().and_then(|tls| tls.quic_bind_addr))
    {
        let mut server_config = ServerConfig::default();
        server_config.relay = None;
        let mut quic_config = QuicConfig::new(quic_addr);
        quic_config.server_config = Some((**tls).clone());
        server_config.quic = Some(quic_config);
        server_config.metrics_addr = config.metrics_addr;
        let server = Server::spawn(server_config)
            .await
            .context("cannot start the QUIC server")?;
        quic_server = Some(server);
    }

    Ok(Running {
        addr,
        listener,
        inner,
        captive,
        server: quic_server,
    })
}

/// Hands every connection to the relay service as it is accepted, with its peer's IP for the
/// meeting place's per-IP limit.
fn spawn_direct(
    listener: TcpListener,
    service: RelayService,
    tls: Option<TlsConfig>,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        loop {
            let Ok((stream, peer)) = listener.accept().await else {
                break;
            };
            tokio::spawn(
                crate::meet::PEER_IP.scope(
                    peer.ip(),
                    service
                        .clone()
                        .handle_connection(stream, tls.clone(), ESTABLISH_TIMEOUT),
                ),
            );
        }
    })
}

/// Admits each connection by its IP's `[visitor]` limits and carries it, counting every byte,
/// to a listener on loopback that hands it to the relay service. The service takes a TCP stream
/// and nothing else, so the count sits between two sockets. The loopback side is told which IP a
/// connection is for by the port it dials from, which is known before it connects.
async fn spawn_counted(
    listener: TcpListener,
    service: RelayService,
    tls: Option<TlsConfig>,
    visitors: Arc<Visitors>,
) -> std::io::Result<(JoinHandle<()>, JoinHandle<()>)> {
    let loopback = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0)).await?;
    let loopback_addr = loopback.local_addr()?;
    let peers: Arc<Mutex<HashMap<u16, IpAddr>>> = Arc::default();
    let inner_peers = Arc::clone(&peers);
    let inner = tokio::spawn(async move {
        loop {
            let Ok((stream, from)) = loopback.accept().await else {
                break;
            };
            // A connection that is not one of the accept loop's has no visitor and is closed.
            let Some(ip) = lock(&inner_peers).remove(&from.port()) else {
                continue;
            };
            tokio::spawn(
                crate::meet::PEER_IP.scope(
                    ip,
                    service
                        .clone()
                        .handle_connection(stream, tls.clone(), ESTABLISH_TIMEOUT),
                ),
            );
        }
    });
    let outer = tokio::spawn(async move {
        loop {
            let Ok((outside, peer)) = listener.accept().await else {
                break;
            };
            let Some(admitted) = visitors.admit(peer.ip()) else {
                continue;
            };
            let peers = Arc::clone(&peers);
            tokio::spawn(async move {
                let Ok(socket) = TcpSocket::new_v4() else {
                    return;
                };
                let Ok(port) = socket
                    .bind((std::net::Ipv4Addr::LOCALHOST, 0).into())
                    .and_then(|()| socket.local_addr())
                    .map(|addr| addr.port())
                else {
                    return;
                };
                lock(&peers).insert(port, peer.ip());
                if let Ok(inside) = socket.connect(loopback_addr).await {
                    carry(outside, inside, &admitted).await;
                }
                lock(&peers).remove(&port);
            });
        }
    });
    Ok((outer, inner))
}

fn lock(peers: &Mutex<HashMap<u16, IpAddr>>) -> std::sync::MutexGuard<'_, HashMap<u16, IpAddr>> {
    peers
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Binds `addr` with a listen queue of `backlog`, as iroh-relay 1.7.0's own listener does.
/// `/ping`: an empty answer a client times, with the header that lets a tab read it.
fn probe(
    _request: Request<Incoming>,
    response: http::response::Builder,
) -> HyperResult<Response<BytesBody>> {
    let body: BytesBody = Box::new(Full::new(Bytes::new()));
    response
        .status(StatusCode::OK)
        .header("Access-Control-Allow-Origin", "*")
        .body(body)
        .map_err(|e| Box::new(e) as HyperError)
}

/// `/generate_204`: the captive-portal check, on the relay's own listener as well.
fn no_content(
    _request: Request<Incoming>,
    response: http::response::Builder,
) -> HyperResult<Response<BytesBody>> {
    let body: BytesBody = Box::new(Full::new(Bytes::new()));
    response
        .status(StatusCode::NO_CONTENT)
        .body(body)
        .map_err(|e| Box::new(e) as HyperError)
}

fn bind(addr: SocketAddr, backlog: u32) -> std::io::Result<TcpListener> {
    let socket = match addr {
        SocketAddr::V4(_) => TcpSocket::new_v4()?,
        SocketAddr::V6(_) => TcpSocket::new_v6()?,
    };
    #[cfg(not(windows))]
    socket.set_reuseaddr(true)?;
    socket.bind(addr)?;
    socket.listen(backlog)
}

fn load_tls(config: &crate::config::Tls) -> Result<Arc<rustls::ServerConfig>> {
    let cert_path = config
        .manual_cert_path
        .clone()
        .unwrap_or_else(|| config.cert_dir.join("default.crt"));
    let key_path = config
        .manual_key_path
        .clone()
        .unwrap_or_else(|| config.cert_dir.join("default.key"));
    let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(&cert_path)
        .with_context(|| format!("cannot read {}", cert_path.display()))?
        .collect::<Result<_, _>>()
        .with_context(|| format!("cannot read {}", cert_path.display()))?;
    let key: PrivateKeyDer<'static> = PrivateKeyDer::from_pem_file(&key_path)
        .with_context(|| format!("cannot read {}", key_path.display()))?;
    // iroh-relay's own provider: X25519MLKEM768 first, then `ring`'s own groups. A client that can
    // do the hybrid gets it, so the endpoint id it presents to the relay is not exposed to a later
    // quantum adversary, and one that cannot still connects (ADR 0044).
    let provider = iroh_relay::tls::default_provider();
    let server = rustls::ServerConfig::builder_with_provider(provider)
        // TLS 1.3 only, as the NSA's December 2026 advisory asks: the hybrid group needs it anyway,
        // and every iroh client and browser speaks it.
        .with_protocol_versions(&[&rustls::version::TLS13])
        .context("the TLS provider cannot do TLS 1.3")?
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .context("the certificate and key do not make a server config")?;
    Ok(Arc::new(server))
}
