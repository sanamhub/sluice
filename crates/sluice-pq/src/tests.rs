// The provider's shape and the probe. The group itself is `noq`'s, interop-tested there against
// `aws-lc-rs`; `crates/sluice-wasm/tests/interop.rs` runs a tab's handshake against a native peer.

use super::{HYBRID_NAME, Probe, provider_with};
use rustls::NamedGroup;

/// The tab offers the hybrid and nothing else, so no handshake of its can be classical.
#[test]
fn the_provider_offers_the_hybrid_alone() {
    let provider = provider_with(Probe::new());
    let groups: Vec<_> = provider.kx_groups.iter().map(|g| g.name()).collect();
    assert_eq!(groups, [NamedGroup::X25519MLKEM768]);
}

/// The two halves of the wrapped group complete each other, and the probe names the hybrid once
/// they have, with the share and secret sizes rustls gives for this group.
#[test]
fn a_completed_exchange_is_recorded_as_the_hybrid() {
    let probe = Probe::new();
    assert_eq!(probe.agreed(), None);
    let group = provider_with(probe).kx_groups[0];
    let client = group.start().unwrap();
    assert_eq!(client.pub_key().len(), 1184 + 32);
    let server = group.start_and_complete(client.pub_key()).unwrap();
    assert_eq!(server.pub_key.len(), 1088 + 32);
    let secret = client.complete(&server.pub_key).unwrap();
    assert_eq!(secret.secret_bytes(), server.secret.secret_bytes());
    assert_eq!(probe.agreed(), Some(HYBRID_NAME));
}

/// A share of the wrong length is a peer that misbehaved, not a panic.
#[test]
fn a_short_share_is_refused() {
    let group = provider_with(Probe::new()).kx_groups[0];
    let client = group.start().unwrap();
    assert!(client.complete(&[0u8; 8]).is_err());
    assert!(group.start_and_complete(&[0u8; 8]).is_err());
}
