//! `X25519MLKEM768` for rustls's `ring` provider in the browser build, and the probe that says
//! which group a handshake agreed on.
//!
//! `ring` has no ML-KEM group. `noq` 1.7 ships one: `noq_proto::crypto::rustls::X25519MLKEM768`,
//! RustCrypto's `ml-kem` for ML-KEM-768 and `ring` for X25519, in the layout rustls uses for the
//! same group and interop-tested upstream against `aws-lc-rs` in both directions. This crate takes
//! that group as it is and adds two things the browser build needs and `noq` does not have:
//!
//! - A provider that offers the hybrid and nothing else, so a tab can never agree on a classical
//!   exchange and passes the rule a native peer applies (`SPEC.md` section 3, ADR 0040):
//!   [`provider`].
//! - A [`Probe`] that records which group completed, because neither `iroh` nor `rustls` hands the
//!   negotiated group back through the connection.
//!
//! The relay image no longer needs it: `iroh-relay` 1.7's server feature puts the same group first
//! on `ring` (`iroh_relay::tls::default_provider`).
//!
//! It stays a hybrid on purpose. The December 2026 results on structured lattices lowered long-term
//! confidence in ML-KEM without breaking it; a secret that needs both halves is still X25519's at
//! worst.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use rustls::{
    Error, NamedGroup, ProtocolVersion,
    crypto::{
        ActiveKeyExchange, CompletedKeyExchange, CryptoProvider, SharedSecret, SupportedKxGroup,
    },
};

/// The hybrid group's name as the draft spells it, which is also what a report prints.
pub const HYBRID_NAME: &str = "X25519MLKEM768";

/// The classical group's name, which a handshake reports only against a peer that refused the
/// hybrid and offered a classical share of its own; a tab never offers one, so it never completes.
pub const CLASSICAL_NAME: &str = "X25519";

/// The group a key exchange completed with, recorded as it completes.
///
/// A handshake that succeeds does not otherwise say which group it agreed on: rustls picks one from
/// the provider, and neither `iroh` nor `rustls` hands the negotiated group back through the
/// connection. Recording it where it is completed is the shortest way to make a run say what
/// happened instead of assuming it.
#[derive(Debug, Default)]
pub struct Probe {
    /// 0 for none, 1 for `X25519`, 2 for `X25519MLKEM768`.
    group: AtomicU8,
}

impl Probe {
    /// A probe that lives for the rest of the process, which is what a provider needs.
    pub fn new() -> &'static Probe {
        Box::leak(Box::new(Probe::default()))
    }

    /// The probe of the tab's own provider, which `key_exchange` reads.
    pub fn tab() -> &'static Probe {
        static TAB: Probe = Probe {
            group: AtomicU8::new(0),
        };
        &TAB
    }

    /// The group that completed a key exchange, or `None` if none has.
    pub fn agreed(&self) -> Option<&'static str> {
        match self.group.load(Ordering::SeqCst) {
            1 => Some(CLASSICAL_NAME),
            2 => Some(HYBRID_NAME),
            _ => None,
        }
    }

    /// Record a completed group. A group this module does not name is left unrecorded.
    fn record(&self, group: NamedGroup) {
        let code = match group {
            NamedGroup::X25519 => 1,
            NamedGroup::X25519MLKEM768 => 2,
            _ => 0,
        };
        if code != 0 {
            self.group.store(code, Ordering::SeqCst);
        }
    }
}

/// A group wrapped so that [`Probe::record`] runs when it completes, which is how the native peer
/// reports the group it agreed on without touching its own crypto.
pub fn wrap(
    inner: &'static dyn SupportedKxGroup,
    probe: &'static Probe,
) -> &'static dyn SupportedKxGroup {
    Box::leak(Box::new(Recorded { inner, probe }))
}

/// The hybrid group `noq` ships for `ring`.
pub fn hybrid() -> &'static dyn SupportedKxGroup {
    noq_proto::crypto::rustls::X25519MLKEM768
}

/// `ring`'s provider with `X25519MLKEM768` as its only key exchange, recording into `probe`. A peer
/// that cannot do the hybrid fails the handshake, which is the rule a native peer applies too.
pub fn provider_with(probe: &'static Probe) -> Arc<CryptoProvider> {
    // rustls 0.23.48 deprecates `ring::default_provider` because its key exchanges are classical.
    // Every one of them is replaced here; the cipher suites, signature algorithms and random source
    // it carries have no other public constructor.
    #[allow(deprecated)]
    let ring = rustls::crypto::ring::default_provider();
    Arc::new(CryptoProvider {
        kx_groups: vec![wrap(hybrid(), probe)],
        ..ring
    })
}

/// The tab's provider: [`provider_with`] the tab's own probe, made once.
pub fn provider() -> Arc<CryptoProvider> {
    static PROVIDER: std::sync::OnceLock<Arc<CryptoProvider>> = std::sync::OnceLock::new();
    Arc::clone(PROVIDER.get_or_init(|| provider_with(Probe::tab())))
}

/// A group with a probe behind it.
#[derive(Debug)]
struct Recorded {
    inner: &'static dyn SupportedKxGroup,
    probe: &'static Probe,
}

impl SupportedKxGroup for Recorded {
    fn start(&self) -> Result<Box<dyn ActiveKeyExchange>, Error> {
        Ok(Box::new(RecordingActive {
            inner: self.inner.start()?,
            probe: self.probe,
        }))
    }

    fn start_and_complete(&self, peer_pub_key: &[u8]) -> Result<CompletedKeyExchange, Error> {
        let completed = self.inner.start_and_complete(peer_pub_key)?;
        self.probe.record(completed.group);
        Ok(completed)
    }

    fn name(&self) -> NamedGroup {
        self.inner.name()
    }

    fn usable_for_version(&self, version: ProtocolVersion) -> bool {
        self.inner.usable_for_version(version)
    }
}

/// An exchange in progress, with a probe behind it.
struct RecordingActive {
    inner: Box<dyn ActiveKeyExchange>,
    probe: &'static Probe,
}

impl ActiveKeyExchange for RecordingActive {
    fn complete(self: Box<Self>, peer_pub_key: &[u8]) -> Result<SharedSecret, Error> {
        let group = self.inner.group();
        let secret = self.inner.complete(peer_pub_key)?;
        self.probe.record(group);
        Ok(secret)
    }

    fn hybrid_component(&self) -> Option<(NamedGroup, &[u8])> {
        self.inner.hybrid_component()
    }

    fn complete_hybrid_component(
        self: Box<Self>,
        peer_pub_key: &[u8],
    ) -> Result<SharedSecret, Error> {
        // The classical half completed, not the hybrid: record the component's group.
        let Some((group, _)) = self.inner.hybrid_component() else {
            return self.inner.complete_hybrid_component(peer_pub_key);
        };
        let secret = self.inner.complete_hybrid_component(peer_pub_key)?;
        self.probe.record(group);
        Ok(secret)
    }

    fn pub_key(&self) -> &[u8] {
        self.inner.pub_key()
    }

    fn group(&self) -> NamedGroup {
        self.inner.group()
    }
}

#[cfg(test)]
mod tests;
