//! The hybrid signature of version 2 records and receipts: Ed25519 and ML-DSA-65 over one message,
//! both of which have to verify (`SPEC.md` section 6, ADR 0044).
//!
//! The construction is RFC 10073's composite `id-MLDSA65-Ed25519-SHA512`, with an empty context.
//! Sluice's own message, a label, a `0x00` byte and the bytes signed, is `M`, and both halves sign
//! `M' = Prefix || Label || 0x00 || SHA-512(M)`. ML-DSA-65 signs `M'` with the composite label as
//! its FIPS 204 context, and Ed25519 signs `M'` as it is. Following the RFC rather than signing `M`
//! twice binds each half to the pairing, so neither half can be lifted into a signature of
//! another algorithm or another composite.
//!
//! Both halves sign deterministically. ML-DSA's deterministic variant is allowed by FIPS 204, and
//! it gives one signature per key and message, which is what lets `tests/vectors` hold exact bytes.
//!
//! The ML-DSA key comes from the identity seed, so it needs no file of its own and changes exactly
//! when the identity does. Its seed is `BLAKE3` in key-derivation mode over the 32-byte Ed25519
//! seed, under [`SEED_CONTEXT`], which is a different key from any other use of the seed.

use std::fmt;

use ed25519_dalek::{Signer, VerifyingKey as EdKey};
use ml_dsa::{EncodedSignature, EncodedVerifyingKey, ExpandedSigningKey, MlDsa65};
use sha2::{Digest, Sha512};
use zeroize::Zeroizing;

#[cfg(test)]
mod tests;

/// The bytes of an ML-DSA-65 public key.
///
/// # Examples
///
/// ```
/// assert_eq!(sluice_live::hybrid::PQ_KEY_LEN, 1952);
/// ```
pub const PQ_KEY_LEN: usize = 1952;

/// The bytes of an ML-DSA-65 signature.
///
/// # Examples
///
/// ```
/// assert_eq!(sluice_live::hybrid::PQ_SIG_LEN, 3309);
/// ```
pub const PQ_SIG_LEN: usize = 3309;

/// The context the ML-DSA seed is derived from the identity seed under.
pub const SEED_CONTEXT: &str = "sluice/identity/ml-dsa-65/1";

/// RFC 10073's prefix, the same for every composite.
const PREFIX: &[u8] = b"CompositeAlgorithmSignatures2025";
/// RFC 10073's label for ML-DSA-65 with Ed25519 and a SHA-512 pre-hash. It is also the context
/// of the ML-DSA half.
const LABEL: &[u8] = b"COMPSIG-MLDSA65-Ed25519-SHA512";

/// An ML-DSA-65 public key, as FIPS 204 encodes it. Boxed: 1,952 bytes is too much to copy around.
#[derive(Clone, PartialEq, Eq)]
pub struct PqKey(Box<[u8; PQ_KEY_LEN]>);

/// An ML-DSA-65 signature, as FIPS 204 encodes it.
#[derive(Clone, PartialEq, Eq)]
pub struct PqSignature(Box<[u8; PQ_SIG_LEN]>);

macro_rules! bytes_type {
    ($name:ident, $len:ident, $what:literal) => {
        impl $name {
            #[doc = concat!("The ", $what, " in `bytes`.")]
            ///
            /// # Examples
            ///
            /// ```
            #[doc = concat!("use sluice_live::hybrid::{", stringify!($name), ", ", stringify!($len), "};")]
            ///
            #[doc = concat!("let value = ", stringify!($name), "::new([7; ", stringify!($len), "]);")]
            /// assert_eq!(value.as_bytes()[0], 7);
            /// ```
            pub fn new(bytes: [u8; $len]) -> Self {
                Self(Box::new(bytes))
            }

            /// The bytes, for a slice that is known to be the right length. `None` otherwise.
            ///
            /// # Examples
            ///
            /// ```
            #[doc = concat!("use sluice_live::hybrid::{", stringify!($name), ", ", stringify!($len), "};")]
            ///
            #[doc = concat!("assert!(", stringify!($name), "::from_slice(&[0; ", stringify!($len), "]).is_some());")]
            #[doc = concat!("assert!(", stringify!($name), "::from_slice(&[0; 3]).is_none());")]
            /// ```
            pub fn from_slice(bytes: &[u8]) -> Option<Self> {
                let bytes: [u8; $len] = bytes.try_into().ok()?;
                Some(Self::new(bytes))
            }

            #[doc = concat!("The bytes of the ", $what, ".")]
            pub fn as_bytes(&self) -> &[u8; $len] {
                &self.0
            }
        }

        /// The first eight bytes and the length: a log line has no use for the rest.
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!(stringify!($name), "({:02x?}.., {} bytes)"), &self.0[..8], $len)
            }
        }
    };
}

bytes_type!(PqKey, PQ_KEY_LEN, "ML-DSA-65 public key");
bytes_type!(PqSignature, PQ_SIG_LEN, "ML-DSA-65 signature");

/// The hash a ticket names a hybrid sender by: BLAKE3 over RFC 10073's encoding of the composite
/// public key, the ML-DSA-65 key and then the Ed25519 key.
///
/// # Examples
///
/// ```
/// use sluice_live::hybrid::SigningKey;
///
/// let key = SigningKey::from_seed(&[7; 32]);
/// let hash = sluice_live::hybrid::key_hash(&key.ed25519_key(), key.pq_key());
/// assert_eq!(hash, key.key_hash());
/// ```
pub fn key_hash(ed25519_key: &[u8; 32], pq_key: &PqKey) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(pq_key.as_bytes());
    hasher.update(ed25519_key);
    *hasher.finalize().as_bytes()
}

/// The message both halves sign: RFC 10073's `M'` for `message`, with an empty context.
fn composite_message(message: &[u8]) -> Vec<u8> {
    let digest = Sha512::digest(message);
    let mut out = Vec::with_capacity(PREFIX.len() + LABEL.len() + 1 + digest.len());
    out.extend_from_slice(PREFIX);
    out.extend_from_slice(LABEL);
    // The length of the context, which is empty.
    out.push(0);
    out.extend_from_slice(&digest);
    out
}

/// The sender's two keys, from one identity seed.
///
/// # Examples
///
/// ```
/// use sluice_live::hybrid::{SigningKey, VerifyingKey};
///
/// let key = SigningKey::from_seed(&[7; 32]);
/// let (pq_sig, ed_sig) = key.sign(b"a message");
/// let verifier = VerifyingKey::new(&key.ed25519_key(), key.pq_key()).expect("a valid key");
/// assert!(verifier.verifies(b"a message", &pq_sig, &ed_sig));
/// assert!(!verifier.verifies(b"another message", &pq_sig, &ed_sig));
/// ```
pub struct SigningKey {
    ed: ed25519_dalek::SigningKey,
    pq: ExpandedSigningKey<MlDsa65>,
    pq_key: PqKey,
}

impl SigningKey {
    /// Both keys of the identity whose Ed25519 seed is `seed`. The ML-DSA-65 key is FIPS 204's
    /// `KeyGen_internal` of a seed derived from it under [`SEED_CONTEXT`].
    ///
    /// # Examples
    ///
    /// See [`SigningKey`].
    pub fn from_seed(seed: &[u8; 32]) -> Self {
        // Wiped when it drops, like the keys themselves.
        let pq_seed = Zeroizing::new(blake3::derive_key(SEED_CONTEXT, seed));
        Self::from_seeds(seed, &pq_seed)
    }

    /// The keys of RFC 10073's private key, an Ed25519 seed and an ML-DSA-65 seed. Both seeds are
    /// read in place, through references, so no copy of either is left on the stack.
    fn from_seeds(ed_seed: &[u8; 32], pq_seed: &[u8; 32]) -> Self {
        let ed = ed25519_dalek::SigningKey::from_bytes(ed_seed);
        let pq = ExpandedSigningKey::<MlDsa65>::from_seed(ml_dsa::Seed::cast_from_core(pq_seed));
        let encoded: [u8; PQ_KEY_LEN] = pq.verifying_key().encode().into();
        Self {
            ed,
            pq,
            pq_key: PqKey::new(encoded),
        }
    }

    /// The Ed25519 key, which is the identity's own: a version 1 record or receipt is signed
    /// with it alone.
    pub fn ed25519(&self) -> &ed25519_dalek::SigningKey {
        &self.ed
    }

    /// The Ed25519 public key, which is the endpoint id of the identity.
    pub fn ed25519_key(&self) -> [u8; 32] {
        self.ed.verifying_key().to_bytes()
    }

    /// The ML-DSA-65 public key.
    pub fn pq_key(&self) -> &PqKey {
        &self.pq_key
    }

    /// [`key_hash`] of this key.
    pub fn key_hash(&self) -> [u8; 32] {
        key_hash(&self.ed25519_key(), &self.pq_key)
    }

    /// The two halves of the composite signature of `message`: the ML-DSA-65 one, then the
    /// Ed25519 one, the order RFC 10073 writes them in.
    ///
    /// # Panics
    ///
    /// Never for a key this type holds. `ml-dsa` refuses to sign in two cases. One is a context
    /// over 255 bytes, and the context is the fixed 30-byte label. The other is rejection sampling
    /// that finds no signature in its 13,107 tries: each try succeeds with a probability of about
    /// 1 in 5.1 for ML-DSA-65 (FIPS 204, table 1), so all of them fail with a probability below
    /// 2^-4000. A `SigningKey` is only ever made from a seed, so its expanded key is well formed.
    ///
    /// # Examples
    ///
    /// See [`SigningKey`].
    pub fn sign(&self, message: &[u8]) -> (PqSignature, [u8; 64]) {
        let signed = composite_message(message);
        let pq = self
            .pq
            .sign_deterministic(&signed, LABEL)
            .expect("ML-DSA-65 signs with a 30-byte context, and rejection sampling ends");
        let pq: [u8; PQ_SIG_LEN] = pq.encode().into();
        (PqSignature::new(pq), self.ed.sign(&signed).to_bytes())
    }
}

/// Neither key goes into `Debug`.
impl fmt::Debug for SigningKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SigningKey").finish_non_exhaustive()
    }
}

/// The composite public key, decoded once, for a verifier that checks many signatures under it.
#[derive(Clone, PartialEq)]
pub struct VerifyingKey {
    ed: EdKey,
    pq: ml_dsa::VerifyingKey<MlDsa65>,
}

impl VerifyingKey {
    /// The verifier for `ed25519_key` and `pq_key`, or `None` when the Ed25519 key breaks rule 8
    /// of `SPEC.md` section 4: not in its one encoding, or of small order. Every 1,952 bytes decode
    /// to an ML-DSA-65 key, so that half has nothing to refuse.
    ///
    /// # Examples
    ///
    /// See [`SigningKey`].
    pub fn new(ed25519_key: &[u8; 32], pq_key: &PqKey) -> Option<Self> {
        let ed = crate::sig::sender_key(ed25519_key)?;
        let encoded = EncodedVerifyingKey::<MlDsa65>::from(*pq_key.as_bytes());
        Some(Self {
            ed,
            pq: ml_dsa::VerifyingKey::decode(&encoded),
        })
    }

    /// Whether both halves verify over `message`: ML-DSA-65 with the composite label as its
    /// context, and Ed25519 strictly, as `SPEC.md` section 6 asks of every Ed25519 signature. One
    /// half alone is not enough.
    ///
    /// # Examples
    ///
    /// See [`SigningKey`].
    pub fn verifies(&self, message: &[u8], pq_sig: &PqSignature, ed_sig: &[u8; 64]) -> bool {
        let signed = composite_message(message);
        let encoded = EncodedSignature::<MlDsa65>::from(*pq_sig.as_bytes());
        // A signature whose hint is malformed or whose `z` is out of range has no decoding, and
        // FIPS 204 has it fail.
        let pq_ok = ml_dsa::Signature::decode(&encoded)
            .is_some_and(|sig| self.pq.verify_with_context(&signed, LABEL, &sig));
        let ed_ok = self
            .ed
            .verify_strict(&signed, &ed25519_dalek::Signature::from_bytes(ed_sig))
            .is_ok();
        pq_ok && ed_ok
    }
}

/// The keys are public, but a log line has no use for 1,984 bytes of them.
impl fmt::Debug for VerifyingKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VerifyingKey")
            .field("ed25519", &self.ed.to_bytes())
            .finish_non_exhaustive()
    }
}
