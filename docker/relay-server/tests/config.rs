#![allow(clippy::unwrap_used)]
//! The schema the guard checked and this binary read are one schema: every key guard accepts is a
//! key this parser accepts, and every unknown key either refuses. A few values that change the
//! listener are checked too.

use sluice_relay::config::{Config, ConfigError};
use sluice_relay_guard::{Mode, check_config};

const ALL: &str = "enable_relay = true\n\
                   enable_quic_addr_discovery = false\n\
                   enable_metrics = false\n\
                   http_bind_addr = \"127.0.0.1:8080\"\n\
                   metrics_bind_addr = \"127.0.0.1:9090\"\n\
                   key_cache_capacity = 64\n\
                   listen_backlog = 512\n\
                   relay_urls = [\"https://relay.example/\"]\n\
                   min_protocol_version = \"iroh-relay-v3\"\n\
                   [access]\nallowlist = []\n\
                   [limits]\naccept_conn_limit = 1.0\naccept_conn_burst = 2\n\
                   [limits.client.rx]\nbytes_per_second = 1024\nmax_burst_bytes = 2048\n\
                   [tls]\nhttps_bind_addr = \"127.0.0.1:8443\"\nquic_bind_addr = \"127.0.0.1:7842\"\n\
                   cert_mode = \"Manual\"\ncert_dir = \"/etc/relay/certs\"\n\
                   manual_cert_path = \"/etc/relay/certs/a.crt\"\n\
                   manual_key_path = \"/etc/relay/certs/a.key\"\nhostname = [\"relay.example\"]\n\
                   contact = \"ops@example\"\nprod_tls = true\n\
                   [meet]\nenable = false\n";

#[test]
fn every_key_the_guard_accepts_is_a_key_this_reader_accepts() {
    assert_eq!(check_config(ALL, Mode::Closed, None, false), Ok(()));
    assert!(Config::parse(ALL).is_ok());
}

#[test]
fn an_unknown_key_is_refused_by_both() {
    for text in [
        format!("{ALL}\nunknown = 1\n"),
        ALL.replace("[meet]", "[meet]\nunknown = 1"),
    ] {
        assert!(check_config(&text, Mode::Closed, None, false).is_err());
        assert!(Config::parse(&text).is_err(), "{text}");
    }
}

#[test]
fn the_meeting_place_is_the_same_three_limits_and_the_same_refusals() {
    let good = "enable_metrics = false\n[access]\nallowlist = []\n\
                [tls]\ncert_mode = \"Manual\"\n\
                [meet]\nenable = true\nrate_per_ip = 10\nmax_plates = 100\nttl_seconds = 600\n";
    assert!(check_config(good, Mode::Closed, None, false).is_ok());
    assert!(Config::parse(good).is_ok());

    let missing = "enable_metrics = false\n[access]\nallowlist = []\n\
                   [tls]\ncert_mode = \"Manual\"\n\
                   [meet]\nenable = true\nrate_per_ip = 10\n";
    assert!(check_config(missing, Mode::Closed, None, false).is_err());
    assert!(Config::parse(missing).is_err());

    let acme = "enable_metrics = false\n[access]\nallowlist = []\n\
                [tls]\ncert_mode = \"LetsEncrypt\"\n\
                [meet]\nenable = true\nrate_per_ip = 10\nmax_plates = 100\nttl_seconds = 600\n";
    assert!(check_config(acme, Mode::Closed, None, false).is_err());
    assert!(matches!(Config::parse(acme), Err(ConfigError::CertMode)));
}

#[test]
fn a_meeting_place_that_is_off_is_absent_and_needs_no_limits() {
    let off = "enable_metrics = false\n[access]\nallowlist = []\n\
               [tls]\ncert_mode = \"Manual\"\n[meet]\nenable = false\n";
    let config = Config::parse(off).unwrap();
    assert!(config.meet.is_none());
}

#[test]
fn no_tls_serves_the_relay_on_the_plain_address() {
    let text = "enable_metrics = false\nhttp_bind_addr = \"127.0.0.1:0\"\n\
                [access]\nallowlist = []\n";
    let config = Config::parse(text).unwrap();
    assert!(config.tls.is_none());
    assert_eq!(config.relay_bind_addr(), config.http_bind_addr);
    assert!(config.metrics_addr.is_none());
}

#[test]
fn the_relay_urls_come_from_the_file_or_from_the_tls_host_names() {
    let config = Config::parse(ALL).unwrap();
    let urls: Vec<_> = config.relay_urls.as_ref().unwrap().iter().collect();
    assert_eq!(urls, ["https://relay.example/"]);
    assert_eq!(config.listen_backlog, 512);

    // iroh-relay 1.7.0's own fallback test: only the plain host names make a URL, with the port
    // when it is not 443.
    let names = "enable_metrics = false\n[access]\nallowlist = []\n[tls]\ncert_mode = \"Manual\"\n\
                 hostname = [\"\", \".\", \"Relay.Example.com\", \"a.example.com:443\", \"b.example.com/c\"]\n";
    let config = Config::parse(names).unwrap();
    let urls: Vec<_> = config.relay_urls.as_ref().unwrap().iter().collect();
    assert_eq!(urls, ["https://relay.example.com/"]);
    assert_eq!(config.listen_backlog, 1024);

    let port = names.replace("[tls]\n", "[tls]\nhttps_bind_addr = \"0.0.0.0:8443\"\n");
    let config = Config::parse(&port).unwrap();
    let urls: Vec<_> = config.relay_urls.as_ref().unwrap().iter().collect();
    assert_eq!(urls, ["https://relay.example.com:8443/"]);

    let random = names.replace("[tls]\n", "[tls]\nhttps_bind_addr = \"0.0.0.0:0\"\n");
    assert!(Config::parse(&random).unwrap().relay_urls.is_none());
}

#[test]
fn protocol_v3_needs_relay_urls_and_a_bad_value_is_refused() {
    let base = "enable_metrics = false\n[access]\nallowlist = []\n";
    let v3 = format!("min_protocol_version = \"iroh-relay-v3\"\n{base}");
    assert!(matches!(
        Config::parse(&v3),
        Err(ConfigError::V3WithoutUrls)
    ));
    let v4 = format!("min_protocol_version = \"iroh-relay-v4\"\n{base}");
    assert!(matches!(
        Config::parse(&v4),
        Err(ConfigError::ProtocolVersion)
    ));
    for urls in [
        "[]",
        "[\"relay.example.com\"]",
        "[\"foo://relay.example.com\"]",
    ] {
        let text = format!("relay_urls = {urls}\n{base}");
        assert!(
            matches!(Config::parse(&text), Err(ConfigError::RelayUrls)),
            "{urls}"
        );
    }
}
