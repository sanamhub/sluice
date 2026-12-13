//! The field codec the records share: a writer that puts fields end to end, and a reader that
//! takes them back from a record whose length was checked.

use crate::hybrid::{PQ_KEY_LEN, PQ_SIG_LEN, PqKey, PqSignature};
use crate::{Error, Fault};

/// Writes fields end to end.
pub(super) struct Writer {
    pub(super) out: Vec<u8>,
}

impl Writer {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            out: Vec::with_capacity(capacity),
        }
    }

    pub(super) fn put(mut self, field: &[u8]) -> Self {
        self.out.extend_from_slice(field);
        self
    }

    /// The ML-DSA-65 half, when there is one, then the Ed25519 signature: the order RFC 10073
    /// writes a composite signature in.
    pub(super) fn signatures(self, pq_sig: Option<&PqSignature>, sig: &[u8; 64]) -> Self {
        match pq_sig {
            Some(pq_sig) => self.put(pq_sig.as_bytes()),
            None => self,
        }
        .put(sig)
    }

    pub(super) fn done(self, len: usize) -> Vec<u8> {
        debug_assert_eq!(self.out.len(), len, "the fields fill the record");
        self.out
    }
}

/// Reads fields end to end from a record whose length was checked.
pub(super) struct Reader<'a> {
    pub(super) rest: &'a [u8],
}

impl Reader<'_> {
    pub(super) fn take<const N: usize>(&mut self) -> [u8; N] {
        let (field, rest) = self.rest.split_at(N);
        self.rest = rest;
        field.try_into().expect("split_at gave N bytes")
    }

    pub(super) fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take())
    }

    pub(super) fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.take())
    }

    pub(super) fn pq_key(&mut self) -> PqKey {
        PqKey::new(self.take::<PQ_KEY_LEN>())
    }

    /// The ML-DSA-65 half of a version 2 signature, and `None` in version 1.
    pub(super) fn pq_sig(&mut self, hybrid: bool) -> Option<PqSignature> {
        hybrid.then(|| PqSignature::new(self.take::<PQ_SIG_LEN>()))
    }
}

/// Whether `bytes` is version 1 (`false`) or version 2 (`true`) of a record whose two lengths are
/// `len` and `hybrid_len`. Any other length breaks rule 1.
pub(super) fn version(
    bytes: &[u8],
    len: usize,
    hybrid_len: usize,
) -> Result<(Reader<'_>, bool), Error> {
    let hybrid = match bytes.len() {
        n if n == len => false,
        n if n == hybrid_len => true,
        _ => return Err(Error::Verify(Fault::Length)),
    };
    Ok((Reader { rest: bytes }, hybrid))
}
