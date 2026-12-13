//! The receipt of `SPEC.md` section 10: a sender's signed statement that it offered content.
//!
//! The signed message holds a commitment to the content's root, not the root itself. A ticket's
//! body is the root, the length and the sender's key, so a receipt that carried the root could be
//! turned into the ticket it describes while the send runs. The commitment is a hash of the root
//! under a context of its own: it names the content to anyone who already knows the root, and
//! nothing to anyone else.
//!
//! A receipt names no stream, so its signed message is the label, a `0x00` byte and the bytes
//! before the signature: the first 80 bytes in version 1, and 2,032 in version 2. A live record's
//! is the label, the byte, a stream id and the body. The labels differ, so no signature is good
//! for both.
//!
//! A receipt has two versions. Version 1 is signed with Ed25519 alone, under `sluice/receipt/1`.
//! Version 2 carries the sender's ML-DSA-65 key and the hybrid Ed25519 and ML-DSA-65 signature of
//! `sluice_live::hybrid`, under `sluice/receipt/2`. A verifier reads both, and a sender writes
//! version 2 to every receiver that asks for it.
//!
//! A receipt is not a secret the way a ticket is, but it does name the sender's key, so the errors
//! here never quote the text they refused, for the same reason a ticket's do not.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use sluice_live::hybrid::{self, PQ_KEY_LEN, PQ_SIG_LEN, PqKey, PqSignature};

use crate::Error;
use crate::ticket::{base32, key};

/// The text a version 1 receipt starts with. A decoder ignores its case.
const PREFIX: &str = "sluicereceipt1";
/// The text a version 2 receipt starts with.
const HYBRID_PREFIX: &str = "sluicereceipt2";
/// The bytes the signature covers in version 1: commitment, total length, sender key and time.
const SIGNED: usize = 80;
/// The bytes of a version 1 receipt, which is also the record section 10 puts it in.
pub(crate) const RECORD_LEN: usize = SIGNED + 64;
/// The bytes of a version 2 receipt: the ML-DSA-65 key among the signed bytes, then both halves of
/// the signature.
pub(crate) const HYBRID_RECORD_LEN: usize = SIGNED + PQ_KEY_LEN + PQ_SIG_LEN + 64;
/// The label the signature covers, which is what keeps it from being good for a live record or a
/// receipt of the other version.
const LABEL: &[u8] = b"sluice/receipt/1";
const HYBRID_LABEL: &[u8] = b"sluice/receipt/2";
/// The context a root is committed under. A commitment made under another context is a different
/// commitment, so an implementation that names the root some other way cannot be mistaken for one
/// that follows section 10.
pub const COMMIT_CONTEXT: &str = "sluice/receipt/commit/1";
/// The longest receipt text, in bytes, that is decoded. A version 2 receipt is 5,405 bytes, which
/// is 8,662 characters of base32 and the prefix. A version 1 receipt is 231.
const MAX_TEXT_BYTES: usize = 8704;

/// `Error::Policy` for a receipt text that breaks a rule. The reason never holds a part of it.
fn refuse(reason: &str) -> Error {
    Error::Policy(format!("receipt {reason}"))
}

/// The commitment a receipt signs for `root`: `BLAKE3` in its key-derivation mode, under
/// [`COMMIT_CONTEXT`], over the 32 bytes of the root.
///
/// # Examples
///
/// ```
/// use sluice_core::receipt::{Receipt, commitment};
///
/// let root = [9; 32];
/// assert_ne!(commitment(&root), root);
/// assert_eq!(commitment(&root), commitment(&root));
/// ```
pub fn commitment(root: &[u8; 32]) -> [u8; 32] {
    blake3::derive_key(COMMIT_CONTEXT, root)
}

/// The ML-DSA-65 key and half of a version 2 receipt.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Hybrid {
    pq_key: PqKey,
    pq_sig: PqSignature,
}

/// A sender's statement that it offered content with this commitment to its root and this length,
/// signed at this time.
///
/// # Examples
///
/// ```
/// use sluice_core::receipt::{Receipt, commitment};
/// use sluice_live::hybrid::SigningKey;
///
/// let key = SigningKey::from_seed(&[7; 32]);
/// let root = [9; 32];
/// let receipt = Receipt::sign_hybrid(&key, commitment(&root), 1024, 1_800_000_000_000);
/// let text = receipt.encode();
/// assert!(text.starts_with("sluicereceipt2"));
/// let read = Receipt::decode(&text)?;
/// assert_eq!(read.total_len(), 1024);
/// assert!(read.is_of(&root));
/// assert_eq!(read.key_hash(), Some(key.key_hash()));
/// assert_eq!(read, receipt);
/// read.verify()?;
///
/// // Version 1, signed with Ed25519 alone, is still read and verified.
/// let old = Receipt::sign(key.ed25519(), commitment(&root), 1024, 1_800_000_000_000);
/// assert!(old.encode().starts_with("sluicereceipt1"));
/// assert_eq!(old.key_hash(), None);
/// Receipt::decode(&old.encode())?.verify()?;
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Receipt {
    commit: [u8; 32],
    total_len: u64,
    sender_key: [u8; 32],
    utc_ms: u64,
    hybrid: Option<Hybrid>,
    sig: [u8; 64],
}

impl Receipt {
    /// Signs a version 1 statement, with Ed25519 alone, that content with this commitment and this
    /// many bytes was offered at `utc_ms` (UTC milliseconds since the Unix epoch) by `key`'s
    /// endpoint. A sender writes it only to a receiver that does not ask for version 2.
    pub fn sign(key: &SigningKey, commit: [u8; 32], total_len: u64, utc_ms: u64) -> Self {
        let mut receipt = Self {
            commit,
            total_len,
            sender_key: key.verifying_key().to_bytes(),
            utc_ms,
            hybrid: None,
            sig: [0; 64],
        };
        receipt.sig = key.sign(&message(LABEL, &receipt.signed())).to_bytes();
        receipt
    }

    /// [`Receipt::sign`] for version 2: the receipt carries `key`'s ML-DSA-65 key and is signed
    /// with the hybrid Ed25519 and ML-DSA-65 signature.
    pub fn sign_hybrid(
        key: &hybrid::SigningKey,
        commit: [u8; 32],
        total_len: u64,
        utc_ms: u64,
    ) -> Self {
        let mut receipt = Self {
            commit,
            total_len,
            sender_key: key.ed25519_key(),
            utc_ms,
            hybrid: Some(Hybrid {
                pq_key: key.pq_key().clone(),
                pq_sig: PqSignature::new([0; PQ_SIG_LEN]),
            }),
            sig: [0; 64],
        };
        let (pq_sig, sig) = key.sign(&message(HYBRID_LABEL, &receipt.signed()));
        if let Some(hybrid) = &mut receipt.hybrid {
            hybrid.pq_sig = pq_sig;
        }
        receipt.sig = sig;
        receipt
    }

    /// The commitment to the root of the content the receipt names.
    pub fn commit(&self) -> &[u8; 32] {
        &self.commit
    }

    /// Whether the receipt is about content whose root is `root`. The commitment is recomputed
    /// here, so a receipt whose commit is the root itself is not one this answers.
    pub fn is_of(&self, root: &[u8; 32]) -> bool {
        self.commit == commitment(root)
    }

    /// The length in bytes of the content the receipt names.
    pub fn total_len(&self) -> u64 {
        self.total_len
    }

    /// The endpoint id that signed it, which is the Ed25519 half of the key in version 2.
    pub fn sender_key(&self) -> &[u8; 32] {
        &self.sender_key
    }

    /// For version 2, the hash of the sender's composite key: BLAKE3 over the ML-DSA-65 key and
    /// then `sender_key`. Two version 2 receipts with one hash were signed by one identity, and a
    /// reader who has the hash from the sender can check a receipt against it. `None` in version 1.
    pub fn key_hash(&self) -> Option<[u8; 32]> {
        self.hybrid
            .as_ref()
            .map(|hybrid| hybrid::key_hash(&self.sender_key, &hybrid.pq_key))
    }

    /// When it was signed, in UTC milliseconds since the Unix epoch.
    pub fn utc_ms(&self) -> u64 {
        self.utc_ms
    }

    /// The text form: the prefix of its version, then its bytes in the ticket's base32, lower case.
    ///
    /// One receipt has one text, so this is the form to compare, to store and to write to a file.
    pub fn encode(&self) -> String {
        let prefix = if self.hybrid.is_some() {
            HYBRID_PREFIX
        } else {
            PREFIX
        };
        format!("{prefix}{}", base32::encode(&self.to_bytes()))
    }

    /// Reads a receipt from text a receiver was given. One line ending, `\n` or `\r\n`, is allowed
    /// and nothing else is forgiven: a prefix of neither version, a character outside the base32
    /// alphabet, a length other than the 144 bytes of version 1 or the 5,405 of version 2 for its
    /// prefix, unused bits that are not zero, a `\r` without a `\n`, or text over 8,704 bytes all
    /// fail with [`Error::Policy`], and the message names the rule and never the text.
    pub fn decode(text: &str) -> Result<Self, Error> {
        if text.len() > MAX_TEXT_BYTES {
            return Err(refuse(&format!(
                "is {} bytes of text, and a receipt is at most {MAX_TEXT_BYTES}",
                text.len()
            )));
        }
        let body = match text.strip_suffix('\n') {
            Some(before) => before.strip_suffix('\r').unwrap_or(before),
            None if text.ends_with('\r') => {
                return Err(refuse("ends with a `\\r` that no `\\n` follows"));
            }
            None => text,
        };
        let Some(head) = body.get(..PREFIX.len()) else {
            return Err(refuse("does not start with its prefix"));
        };
        let len = if head.eq_ignore_ascii_case(PREFIX) {
            RECORD_LEN
        } else if head.eq_ignore_ascii_case(HYBRID_PREFIX) {
            HYBRID_RECORD_LEN
        } else {
            return Err(refuse("does not start with its prefix"));
        };
        let bytes =
            base32::decode_bytes(&body[PREFIX.len()..]).map_err(|reason| refuse(&reason))?;
        if bytes.len() != len {
            return Err(refuse(&format!(
                "is {} bytes long, and a receipt of its version is {len}",
                bytes.len()
            )));
        }
        Self::from_bytes(&bytes)
    }

    /// Reads a receipt from the bytes of a record, for a receiver that has them already: 144 bytes
    /// for version 1, and 5,405 for version 2.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, Error> {
        let hybrid = match bytes.len() {
            RECORD_LEN => false,
            HYBRID_RECORD_LEN => true,
            other => {
                return Err(refuse(&format!(
                    "record is {other} bytes long, and a receipt is {RECORD_LEN} or \
                     {HYBRID_RECORD_LEN}"
                )));
            }
        };
        let field = |from: usize, to: usize| &bytes[from..to];
        let array =
            |from: usize| -> [u8; 32] { field(from, from + 32).try_into().expect("32 bytes") };
        let number = |from: usize| -> u64 {
            u64::from_le_bytes(field(from, from + 8).try_into().expect("8 bytes"))
        };
        // The ML-DSA-65 key sits after the sender key, so the time moves along with it.
        let key_end = if hybrid { 72 + PQ_KEY_LEN } else { 72 };
        let signed_end = key_end + 8;
        let hybrid = hybrid.then(|| Hybrid {
            pq_key: PqKey::from_slice(field(72, key_end)).expect("the length was checked"),
            pq_sig: PqSignature::from_slice(field(signed_end, signed_end + PQ_SIG_LEN))
                .expect("the length was checked"),
        });
        Ok(Self {
            commit: array(0),
            total_len: number(32),
            sender_key: array(40),
            utc_ms: number(key_end),
            hybrid,
            sig: bytes[bytes.len() - 64..].try_into().expect("64 bytes"),
        })
    }

    /// Checks the signature strictly under the key the receipt names, both halves of it in version
    /// 2, and that the Ed25519 key is one a ticket may name: in its one encoding and not of small
    /// order, the rule of section 4.
    ///
    /// This is what makes a receipt worth keeping. It says nothing about whether the content was
    /// received or is still held: only the sender's offer is signed.
    pub fn verify(&self) -> Result<(), Error> {
        if !key::is_valid(&self.sender_key) {
            return Err(Error::Verify(
                "the receipt's sender_key is not a canonical Ed25519 key of large order"
                    .to_string(),
            ));
        }
        let verified = match &self.hybrid {
            None => VerifyingKey::from_bytes(&self.sender_key).is_ok_and(|key| {
                key.verify_strict(
                    &message(LABEL, &self.signed()),
                    &Signature::from_bytes(&self.sig),
                )
                .is_ok()
            }),
            Some(hybrid) => hybrid::VerifyingKey::new(&self.sender_key, &hybrid.pq_key)
                .is_some_and(|key| {
                    key.verifies(
                        &message(HYBRID_LABEL, &self.signed()),
                        &hybrid.pq_sig,
                        &self.sig,
                    )
                }),
        };
        if verified {
            Ok(())
        } else {
            Err(Error::Verify(
                "the receipt's signature does not verify under the key it names".to_string(),
            ))
        }
    }

    /// The bytes, in the order of `SPEC.md` section 10: the signed bytes, then the ML-DSA-65 half
    /// in version 2, then the Ed25519 signature.
    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        let mut out = self.signed();
        if let Some(hybrid) = &self.hybrid {
            out.extend_from_slice(hybrid.pq_sig.as_bytes());
        }
        out.extend_from_slice(&self.sig);
        out
    }

    /// The part the signature covers: the commitment, the length, the sender key, the ML-DSA-65
    /// key in version 2, and the time.
    fn signed(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(SIGNED + PQ_KEY_LEN);
        out.extend_from_slice(&self.commit);
        out.extend_from_slice(&self.total_len.to_le_bytes());
        out.extend_from_slice(&self.sender_key);
        if let Some(hybrid) = &self.hybrid {
            out.extend_from_slice(hybrid.pq_key.as_bytes());
        }
        out.extend_from_slice(&self.utc_ms.to_le_bytes());
        out
    }
}

/// The message a receipt's signature covers: the label, one `0x00` byte, and the signed bytes.
fn message(label: &[u8], signed: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(label.len() + 1 + signed.len());
    out.extend_from_slice(label);
    out.push(0);
    out.extend_from_slice(signed);
    out
}

#[cfg(test)]
mod tests;
