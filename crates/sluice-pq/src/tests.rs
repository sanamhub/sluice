// The group's self-test: the client and server halves complete each other, and a share of the
// wrong length is refused. It does not prove interop (`tests/interop.rs` does that against
// `aws-lc-rs`), only that the layout and the combiner agree with each other.

use super::{Hybrid, Probe, SupportedKxGroup, X25519_SHARE, provider_with};
use rustls::NamedGroup;

fn hybrid() -> Hybrid {
    Hybrid {
        classical: rustls::crypto::ring::kx_group::X25519,
        probe: Probe::new(),
    }
}

/// The client and the server halves complete each other, with the shares and the secret the
/// sizes rustls gives for this group.
#[test]
fn the_two_halves_complete_each_other() {
    let group = hybrid();
    let client = group.start().unwrap();
    assert_eq!(client.pub_key().len(), 1184 + X25519_SHARE);
    let server = group.start_and_complete(client.pub_key()).unwrap();
    assert_eq!(server.group, NamedGroup::X25519MLKEM768);
    assert_eq!(server.pub_key.len(), 1088 + X25519_SHARE);
    let secret = client.complete(&server.pub_key).unwrap();
    assert_eq!(secret.secret_bytes().len(), 64);
    assert_eq!(secret.secret_bytes(), server.secret.secret_bytes());
}

/// A share of the wrong length is a peer that misbehaved, not a panic.
#[test]
fn a_short_share_is_refused() {
    let group = hybrid();
    let client = group.start().unwrap();
    assert!(client.complete(&[0u8; 8]).is_err());
    assert!(group.start_and_complete(&[0u8; 8]).is_err());
}

/// The tab offers the hybrid and nothing else, so no handshake of its can be classical.
#[test]
fn the_provider_offers_the_hybrid_alone() {
    let provider = provider_with(Probe::new());
    let groups: Vec<_> = provider.kx_groups.iter().map(|g| g.name()).collect();
    assert_eq!(groups, [NamedGroup::X25519MLKEM768]);
}

/// The relay's provider puts the hybrid first and keeps `ring`'s groups after it, so a client that
/// offers the hybrid gets it and one that cannot still connects.
#[test]
fn the_relay_prefers_the_hybrid_and_keeps_the_classical_groups() {
    let provider = super::preferring(Probe::new());
    let groups: Vec<_> = provider.kx_groups.iter().map(|g| g.name()).collect();
    assert_eq!(groups[0], NamedGroup::X25519MLKEM768);
    assert!(groups.contains(&NamedGroup::X25519));
    assert_eq!(
        groups.len(),
        1 + rustls::crypto::ring::default_provider().kx_groups.len()
    );
}
