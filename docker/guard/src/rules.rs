//! The checks of ADR 0019 on a config's text: it parses with every key known, every
//! setting that would open something by default is written out, and the config is what its mode
//! says. A closed relay has a closed `access`, and an open one has `--open`, a per-client byte
//! limit and the per-IP limits of `[visitor]`. The relay half is always on, because this image
//! carries traffic.
//!
//! No message prints a value from the config. A `shared_token` entry or `access.http.bearer_token`
//! is a secret, and so may be the query of `access.http.url`, and a misplaced one would turn up in
//! the error of whatever key it was put under. toml's own messages quote values, so they are read
//! for the kind of error and the line, and never passed on.

mod access;
mod messages;

use crate::schema::{AccessConfig, CertMode, Config};
use crate::{Mode, Refusal};

/// The whole check of a config's text.
pub(crate) fn check(
    text: &str,
    mode: Mode,
    access_token: Option<&str>,
    behind_proxy: bool,
) -> Result<(), Refusal> {
    let readme = readme();
    // iroh-relay 1.7.0 stops at start on an empty token: an empty value replaces the list with one
    // empty entry, and `bail_any!` refuses it (main.rs:236-243). The guard refuses it first so the
    // operator gets exit 64 and one line that names the variable.
    if access_token == Some("") {
        return Err(Refusal::new(
            "IROH_RELAY_ACCESS_TOKEN is set but empty: unset it, or set it to the token clients \
             present",
        ));
    }
    // A syntax error first, so the message can say the file is not TOML at all.
    if let Err(err) = text.parse::<toml::Table>() {
        return Err(Refusal::new(format!(
            "the config is not valid TOML{}: check it against {readme}",
            messages::at_line(text, &err)
        )));
    }
    let config: Config =
        toml::from_str(text).map_err(|err| messages::schema_error(text, &err, readme))?;
    check_relay_half_on(&config)?;
    if let Some(access) = &config.access {
        access::check(access, access_token)?;
    }
    check_tls(&config, behind_proxy)?;
    check_metrics(&config)?;
    check_meet(&config)?;
    check_visitor(&config)?;
    check_access(&config, mode)
}

/// `[meet]` is off unless it says `enable = true`. When it is on, the three limits are required
/// and must be inside the ranges ADR 0041 sets, and the certificate has to be Manual: the meeting
/// place is served on the relay's TLS listener, and T89 does not carry ACME into that binary.
fn check_meet(config: &Config) -> Result<(), Refusal> {
    let Some(meet) = &config.meet else {
        return Ok(());
    };
    if !meet.enable {
        return Ok(());
    }
    let (Some(rate), Some(plates), Some(ttl)) =
        (meet.rate_per_ip, meet.max_plates, meet.ttl_seconds)
    else {
        return Err(Refusal::new(
            "`[meet] enable = true` needs `rate_per_ip`, `max_plates` and `ttl_seconds`: add all \
             three, or set `enable = false`",
        ));
    };
    if !(1..=600).contains(&rate) {
        return Err(Refusal::new(
            "`meet.rate_per_ip` must be from 1 to 600 claims and joins per minute",
        ));
    }
    if !(1..=9999).contains(&plates) {
        return Err(Refusal::new("`meet.max_plates` must be from 1 to 9999"));
    }
    if !(60..=600).contains(&ttl) {
        return Err(Refusal::new("`meet.ttl_seconds` must be from 60 to 600"));
    }
    if config
        .tls
        .as_ref()
        .is_some_and(|tls| matches!(tls.cert_mode, CertMode::LetsEncrypt))
    {
        return Err(Refusal::new(
            "`cert_mode = \"LetsEncrypt\"` cannot be used with `[meet] enable = true`: ACME is not \
             supported with the meeting place yet; use `cert_mode = \"Manual\"`",
        ));
    }
    Ok(())
}

/// `[visitor]`, when it is there, is inside the bounds below: a limit of 0 would refuse everyone,
/// and a window over a day would make one heavy hour cost a visitor the next day too.
fn check_visitor(config: &Config) -> Result<(), Refusal> {
    let Some(visitor) = &config.visitor else {
        return Ok(());
    };
    if !(1..=256).contains(&visitor.connections_per_ip) {
        return Err(Refusal::new(
            "`visitor.connections_per_ip` must be from 1 to 256 connections at once",
        ));
    }
    if visitor.bytes_per_ip < 1 << 20 {
        return Err(Refusal::new(
            "`visitor.bytes_per_ip` must be at least 1048576 (1 MiB)",
        ));
    }
    if !(60..=86_400).contains(&visitor.window_seconds) {
        return Err(Refusal::new(
            "`visitor.window_seconds` must be from 60 to 86400",
        ));
    }
    Ok(())
}

/// What the operator is told to compare a config with: the README of the image.
fn readme() -> &'static str {
    "docker/relay/README.md"
}

/// `enable_relay` defaults to true (main.rs:107 and 379-381), so a config that turns it off would
/// serve address discovery only. The image exists to carry traffic, so that config is refused
/// rather than started as something else.
fn check_relay_half_on(config: &Config) -> Result<(), Refusal> {
    if config.enable_relay == Some(false) {
        return Err(Refusal::new(
            "`enable_relay` is false, so the relay half is off and no traffic can pass: write \
             `enable_relay = true`, or leave the setting out, which iroh-relay reads as true",
        ));
    }
    Ok(())
}

/// HTTPS stays on, and a relay with no `[tls]` at all needs `--behind-proxy`. `dangerous_http_only`
/// turns HTTPS off on a relay that has TLS (main.rs:596-603 and 696-714), which is what `--dev`
/// does, so a shared token would then cross the network in clear text. A config with no `[tls]`
/// serves plain HTTP only, which is right behind a proxy that ends TLS and wrong anywhere else: the
/// guard cannot tell those apart, so the operator says which one it is with the flag.
fn check_tls(config: &Config, behind_proxy: bool) -> Result<(), Refusal> {
    if config
        .tls
        .as_ref()
        .is_some_and(|tls| tls.dangerous_http_only)
    {
        return Err(Refusal::new(
            "`dangerous_http_only` is true, which turns HTTPS off as --dev does: remove it, or \
             leave out [tls] and start with --behind-proxy behind a proxy that ends TLS",
        ));
    }
    match (config.tls.is_none(), behind_proxy) {
        (true, false) => Err(Refusal::new(
            "there is no [tls] table, so iroh-relay serves plain HTTP only, and a shared token or \
             an HTTP bearer token would cross the network in clear text: add [tls], or start with \
             --behind-proxy when a proxy in front ends TLS",
        )),
        (false, true) => Err(Refusal::new(
            "--behind-proxy was given, but the config has a [tls] table, so iroh-relay ends TLS \
             itself: remove the flag, or leave out [tls] when a proxy in front ends TLS",
        )),
        _ => Ok(()),
    }
}

/// iroh-relay runs its metrics server unless the file says otherwise (main.rs:145 and 387-389),
/// on port 9090 with no login. Either value passes, as long as someone wrote it.
fn check_metrics(config: &Config) -> Result<(), Refusal> {
    match config.enable_metrics {
        Some(_) => Ok(()),
        None => Err(Refusal::new(
            "`enable_metrics` is not set, and iroh-relay 1.7.0 then serves metrics on port 9090 \
             with no login: write `enable_metrics = false`, or `true` to keep them on purpose",
        )),
    }
}

/// A relay's `access` is closed without `--open`, and open with it and a byte limit.
fn check_access(config: &Config, mode: Mode) -> Result<(), Refusal> {
    let name = access_name(config.access.as_ref());
    match (is_closed(config), mode) {
        (true, Mode::Open) => Err(Refusal::new(format!(
            "--open was given, but `access` is {name}, which is closed: remove --open, or point \
             --config-path at an open config such as /etc/relay/open.toml"
        ))),
        (false, Mode::Closed) => Err(Refusal::new(format!(
            "`access` is {name}: list the ids that may relay in `[access] allowlist`, or start \
             with --open to run it open on purpose"
        ))),
        (false, _) => check_rate(config).and_then(|()| check_visitor_set(config)),
        (true, _) => Ok(()),
    }
}

/// Closed is an allowlist, an HTTP check or shared tokens. Everything else lets in ids nobody
/// listed: everyone, a denylist, and no `access` at all, which iroh-relay reads as everyone.
fn is_closed(config: &Config) -> bool {
    matches!(
        config.access,
        Some(AccessConfig::Allowlist(_) | AccessConfig::Http(_) | AccessConfig::SharedToken(_))
    )
}

fn access_name(access: Option<&AccessConfig>) -> &'static str {
    match access {
        None => "not set, which iroh-relay 1.7.0 reads as everyone",
        Some(AccessConfig::Everyone) => "\"everyone\", which lets anyone relay",
        Some(AccessConfig::Allowlist(_)) => "an allowlist",
        Some(AccessConfig::Denylist(_)) => "a denylist, which lets in every id not on it",
        Some(AccessConfig::Http(_)) => "an HTTP check",
        Some(AccessConfig::SharedToken(_)) => "a list of shared tokens",
    }
}

/// An open relay needs `[visitor]` too: the byte limit is per client endpoint, and a tab makes a new
/// endpoint for every transfer, so only a limit per IP bounds what one visitor costs (ADR 0040).
fn check_visitor_set(config: &Config) -> Result<(), Refusal> {
    match config.visitor {
        Some(_) => Ok(()),
        None => Err(Refusal::new(
            "--open needs `visitor.connections_per_ip`, `visitor.bytes_per_ip` and \
             `visitor.window_seconds`, the most one IP may take: copy the table from \
             /etc/relay/open.toml",
        )),
    }
}

/// An open relay needs the per-client byte limit of ADR 0011. iroh-relay refuses a limit of zero
/// itself, at start, so the guard only asks that one is set.
fn check_rate(config: &Config) -> Result<(), Refusal> {
    let rate = config
        .limits
        .as_ref()
        .and_then(|limits| limits.client.as_ref())
        .and_then(|client| client.rx.as_ref())
        .and_then(|rx| rx.bytes_per_second);
    match rate {
        Some(_) => Ok(()),
        None => Err(Refusal::new(
            "--open needs `limits.client.rx.bytes_per_second`, the most each client may send into \
             the relay: set it under [limits.client.rx], as /etc/relay/open.toml does",
        )),
    }
}
