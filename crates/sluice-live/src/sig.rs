//! The signed message of `SPEC.md` section 6: a label, a `0x00` byte, the `stream_id`, and the
//! record before its signature. Version 1 signs it with Ed25519 and version 2 with the hybrid of
//! [`crate::hybrid`].

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};

use crate::hybrid::{self, PqKey, PqSignature};

#[cfg(test)]
mod tests;

/// One label per kind of record, so a signature for one kind is never good for another.
#[derive(Clone, Copy)]
pub(crate) enum Label {
    Open,
    Entry,
    Close,
}

impl Label {
    /// The label of version 1, signed with Ed25519 alone, or of version 2, signed with the hybrid.
    /// A version 1 signature is never good for a version 2 record, or the other way round.
    fn text(self, hybrid: bool) -> &'static [u8] {
        match (self, hybrid) {
            (Self::Open, false) => b"sluice/live/open/1",
            (Self::Entry, false) => b"sluice/live/entry/1",
            (Self::Close, false) => b"sluice/live/close/1",
            (Self::Open, true) => b"sluice/live/open/2",
            (Self::Entry, true) => b"sluice/live/entry/2",
            (Self::Close, true) => b"sluice/live/close/2",
        }
    }
}

fn message(label: Label, hybrid: bool, stream_id: &[u8; 16], body: &[u8]) -> Vec<u8> {
    let label = label.text(hybrid);
    let mut out = Vec::with_capacity(label.len() + 1 + stream_id.len() + body.len());
    out.extend_from_slice(label);
    out.push(0);
    out.extend_from_slice(stream_id);
    out.extend_from_slice(body);
    out
}

/// The key a sender signs a stream with: Ed25519 alone for version 1, or the hybrid for version 2.
pub(crate) enum SignKey {
    Ed25519(Box<SigningKey>),
    Hybrid(Box<hybrid::SigningKey>),
}

impl SignKey {
    pub(crate) fn ed25519_key(&self) -> [u8; 32] {
        match self {
            Self::Ed25519(key) => key.verifying_key().to_bytes(),
            Self::Hybrid(key) => key.ed25519_key(),
        }
    }

    pub(crate) fn pq_key(&self) -> Option<PqKey> {
        match self {
            Self::Ed25519(_) => None,
            Self::Hybrid(key) => Some(key.pq_key().clone()),
        }
    }

    /// The ML-DSA-65 half, in version 2, and the Ed25519 signature or half.
    pub(crate) fn sign(
        &self,
        label: Label,
        stream_id: &[u8; 16],
        body: &[u8],
    ) -> (Option<PqSignature>, [u8; 64]) {
        match self {
            Self::Ed25519(key) => (
                None,
                key.sign(&message(label, false, stream_id, body)).to_bytes(),
            ),
            Self::Hybrid(key) => {
                let (pq_sig, sig) = key.sign(&message(label, true, stream_id, body));
                (Some(pq_sig), sig)
            }
        }
    }
}

/// The key a receiver checks a stream with, of the version the ticket names.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum VerifyKey {
    Ed25519(VerifyingKey),
    Hybrid(Box<hybrid::VerifyingKey>),
}

impl VerifyKey {
    pub(crate) fn is_hybrid(&self) -> bool {
        matches!(self, Self::Hybrid(_))
    }

    /// Strict verification of the record's signature. A record of the other version does not
    /// verify; the receiver refuses it by its length before it gets here.
    pub(crate) fn verifies(
        &self,
        label: Label,
        stream_id: &[u8; 16],
        body: &[u8],
        pq_sig: Option<&PqSignature>,
        sig: &[u8; 64],
    ) -> bool {
        match (self, pq_sig) {
            (Self::Ed25519(key), None) => verifies(key, label, stream_id, body, sig),
            (Self::Hybrid(key), Some(pq_sig)) => {
                key.verifies(&message(label, true, stream_id, body), pq_sig, sig)
            }
            _ => false,
        }
    }
}

/// The ticket's `sender_key` as a key, when it is one a signature can come from: in its one
/// encoding and not of small order (rule 3). `from_bytes` decodes by ZIP-215, which also takes a
/// `y` of `p` or more and a sign bit on an `x` of 0, where RFC 8032 section 5.1.3 refuses both. So
/// the point is encoded again, and the bytes are canonical when they come back the same. Without
/// that, two receivers could disagree on whether one ticket names a key.
///
/// sluice-core checks the ticket by the same rule. This crate does not depend on it, so the check
/// is written twice, with the same tests.
pub(crate) fn sender_key(bytes: &[u8; 32]) -> Option<VerifyingKey> {
    let key = VerifyingKey::from_bytes(bytes).ok()?;
    let canonical = VerifyingKey::from(key.to_edwards()).as_bytes() == bytes;
    (canonical && !key.is_weak()).then_some(key)
}

/// Strict verification: it refuses an `s` that is not reduced, a non-canonical `R`, and an `R` or
/// a key of small order, so a signature has one spelling and a weak key verifies nothing.
fn verifies(
    key: &VerifyingKey,
    label: Label,
    stream_id: &[u8; 16],
    body: &[u8],
    sig: &[u8; 64],
) -> bool {
    let message = message(label, false, stream_id, body);
    key.verify_strict(&message, &Signature::from_bytes(sig))
        .is_ok()
}
