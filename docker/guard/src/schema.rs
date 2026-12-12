//! iroh-relay 1.6.0's config file, as `src/main.rs` of that crate reads it, with every unknown key
//! refused at every level. iroh-relay itself ignores a key it does not know, so `[acess]` would be
//! read there as no access setting at all, which it runs as open (ADR 0019).
//!
//! Each type names the lines of `iroh-relay-1.6.0/src/main.rs` it mirrors. The field names, the
//! types, which fields may be left out and the serde shape of the enums are copied from there. Two
//! types differ, and parse the same TOML: `EndpointId` and `Url` are read as strings, so that the
//! guard checks them itself, with messages that never print them. `relay_urls` and
//! `min_protocol_version` are read as strings too: the relay binary parses them, and refuses a
//! value iroh-relay would refuse. Each field with a default that
//! opens something, `enable_relay` and `enable_metrics`, is an `Option` here, so that a missing one
//! can be named.
//!
//! The guard reads `access`, `limits`, `enable_relay`, `enable_metrics` and
//! `tls.dangerous_http_only`. The other fields are here so that a misspelling of them is refused,
//! and their defaults do not matter, only whether one may be left out, which `#[serde(default)]`
//! says as iroh-relay does.

// Most fields are never read: they exist to be parsed, and refused if misspelled.
#![allow(dead_code)]

use std::net::SocketAddr;
use std::path::PathBuf;

use serde::Deserialize;

/// `struct Config`, main.rs:96-177.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Config {
    /// `true` by default there (main.rs:108-109, 486-488). Here a missing one stays `None`, so that
    /// the guard can refuse a config that writes `false` (ADR 0019).
    pub enable_relay: Option<bool>,
    pub http_bind_addr: Option<SocketAddr>,
    pub tls: Option<TlsConfig>,
    #[serde(default)]
    pub enable_quic_addr_discovery: bool,
    pub limits: Option<Limits>,
    /// `true` by default there (main.rs:146-147, 494-496). Here a missing one stays `None`, so the
    /// guard can say that it was left out (ADR 0019).
    pub enable_metrics: Option<bool>,
    pub metrics_bind_addr: Option<SocketAddr>,
    pub key_cache_capacity: Option<usize>,
    pub listen_backlog: Option<u32>,
    /// `#[serde(default)]` there, with `Everyone` as the default. Here a missing `access` stays
    /// `None`, so the guard can say that it was left out.
    pub access: Option<AccessConfig>,
    /// `Option<RelayUrls>` there, a non-empty list of relay URLs.
    pub relay_urls: Option<Vec<String>>,
    /// `Option<ProtocolVersion>` there, such as `"iroh-relay-v3"`.
    pub min_protocol_version: Option<String>,
    /// The meeting place of ADR 0041. It is the guard's own table, not iroh-relay's: the relay
    /// binary reads it and starts `GET /meet`, and iroh-relay itself has no such setting.
    pub meet: Option<MeetConfig>,
    /// What one source IP may take from an open relay (ADR 0040 point 3). The guard's own table
    /// as well: the relay binary counts it, and iroh-relay has no per-IP limit.
    pub visitor: Option<VisitorConfig>,
}

/// `[visitor]` in `relay.toml`: the per-IP limits of an open relay. Every key is required.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct VisitorConfig {
    /// Connections one IP holds at once, 1..=256.
    pub connections_per_ip: u32,
    /// Bytes one IP's connections move in a window, both ways, at least 1 MiB.
    pub bytes_per_ip: u64,
    /// How long a window lasts, 60..=86400 seconds.
    pub window_seconds: u64,
}

/// `[meet]` in `relay.toml`: the meeting place beside `/relay`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MeetConfig {
    /// Whether `/meet` is served. Required, so a typo cannot leave it off by accident.
    pub enable: bool,
    /// Claims and joins one IP may make per minute, 1..=600.
    pub rate_per_ip: Option<u32>,
    /// Plates held at once, 1..=9999.
    pub max_plates: Option<u32>,
    /// How long a plate lives, 60..=600 seconds.
    pub ttl_seconds: Option<u32>,
}

/// `enum AccessConfig`, main.rs:236-274: lower case names, and `shared_token` renamed.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub(crate) enum AccessConfig {
    Everyone,
    /// `Vec<EndpointId>` there.
    Allowlist(Vec<String>),
    /// `Vec<EndpointId>` there.
    Denylist(Vec<String>),
    Http(HttpAccessConfig),
    #[serde(rename = "shared_token")]
    SharedToken(Vec<String>),
}

/// `struct HttpAccessConfig`, main.rs:277-287.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HttpAccessConfig {
    /// `Url` there. The guard never reads it, and never prints it: its query may hold a secret.
    pub url: String,
    pub bearer_token: Option<String>,
}

/// `enum CertMode`, main.rs:67-72. `Reloading` is behind the `server` feature there, which the
/// binary in the image is built with.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) enum CertMode {
    Manual,
    LetsEncrypt,
    Reloading,
}

/// `struct TlsConfig`, main.rs:510-572. `cert_mode` has no default there, so it is required.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TlsConfig {
    pub https_bind_addr: Option<SocketAddr>,
    pub quic_bind_addr: Option<SocketAddr>,
    #[serde(default, deserialize_with = "string_or_seq")]
    pub hostname: Vec<String>,
    pub cert_mode: CertMode,
    pub cert_dir: Option<PathBuf>,
    pub manual_cert_path: Option<PathBuf>,
    pub manual_key_path: Option<PathBuf>,
    /// `true` by default there (main.rs:499-501 and 558-559), and `false` here, which differs. It only
    /// picks the LetsEncrypt directory, so the guard never reads it: no rule depends on what it
    /// says, and the field exists so that a misspelling of it is refused.
    #[serde(default)]
    pub prod_tls: bool,
    pub contact: Option<String>,
    #[serde(default)]
    pub dangerous_http_only: bool,
}

/// `fn string_or_seq`, main.rs:603-618: one host name, or a list of them.
fn string_or_seq<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<String>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum StringOrVec {
        One(String),
        Many(Vec<String>),
    }

    Ok(match StringOrVec::deserialize(deserializer)? {
        StringOrVec::One(s) => vec![s],
        StringOrVec::Many(v) => v,
    })
}

/// `struct Limits`, main.rs:621-628.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Limits {
    pub accept_conn_limit: Option<f64>,
    pub accept_conn_burst: Option<usize>,
    pub client: Option<PerClientRateLimitConfig>,
}

/// `struct PerClientRateLimitConfig`, main.rs:638-641.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PerClientRateLimitConfig {
    pub rx: Option<RateLimitConfig>,
}

/// `struct RateLimitConfig`, main.rs:644-649.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RateLimitConfig {
    pub bytes_per_second: Option<u32>,
    pub max_burst_bytes: Option<u32>,
}
