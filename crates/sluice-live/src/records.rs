//! The four records of `SPEC.md` section 6, in their fixed little-endian layouts.
//!
//! Every field has a fixed width and there is no varint, so any byte string of the right length
//! is exactly one record and a record has exactly one spelling. A decoder has nothing to check but
//! the length; what the fields mean is the receiver's to check.
//!
//! Each record has two versions. Version 1 is signed with Ed25519 alone. Version 2 adds the
//! ML-DSA-65 half of the hybrid signature, and its `LogOpen` carries the ML-DSA-65 key. The six
//! lengths differ, so the length says which record and which version a receiver has.

use crate::hybrid::{PQ_KEY_LEN, PQ_SIG_LEN, PqKey, PqSignature};
use crate::{Error, Fault};

/// The record a stream starts with: who signs it, and how big a full segment is.
///
/// # Examples
///
/// ```
/// use sluice_live::LogOpen;
///
/// let open = LogOpen {
///     stream_id: [1; 16],
///     sender_key: [2; 32],
///     segment_bytes: 8 << 20,
///     started: 1_800_000_000_000,
///     pq_key: None,
///     pq_sig: None,
///     sig: [0; 64],
/// };
/// let bytes = open.encode();
/// assert_eq!(bytes.len(), LogOpen::LEN);
/// assert_eq!(LogOpen::decode(&bytes), Ok(open));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogOpen {
    /// The stream the ticket names.
    pub stream_id: [u8; 16],
    /// The Ed25519 public key that signs every record of the stream.
    pub sender_key: [u8; 32],
    /// The size of a full segment.
    pub segment_bytes: u32,
    /// UTC milliseconds when the stream began. Signed, and checked against nothing.
    pub started: u64,
    /// The ML-DSA-65 key of the sender, in version 2. It comes after `sender_key` on the wire.
    pub pq_key: Option<PqKey>,
    /// The ML-DSA-65 half of the signature, in version 2.
    pub pq_sig: Option<PqSignature>,
    /// The sender's Ed25519 signature over the signed bytes, or the Ed25519 half in version 2.
    pub sig: [u8; 64],
}

/// One sealed segment: its place in the chain, its root and its length.
///
/// # Examples
///
/// ```
/// use sluice_live::LogEntry;
///
/// let entry = LogEntry { seq: 0, segment_root: [3; 32], len: 5, prev_entry_hash: [4; 32] };
/// assert_eq!(LogEntry::decode(&entry.encode()), Ok(entry));
/// assert_eq!(entry.hash(), *blake3::hash(&entry.encode()).as_bytes());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogEntry {
    /// The position in the chain, from 0.
    pub seq: u64,
    /// The BLAKE3 root of the segment's bytes.
    pub segment_root: [u8; 32],
    /// The number of bytes in the segment.
    pub len: u32,
    /// The hash of the entry before, or of the `LogOpen` for `seq` 0.
    pub prev_entry_hash: [u8; 32],
}

/// A `LogEntry` and the sender's signature over it.
///
/// # Examples
///
/// ```
/// use sluice_live::{Frame, LogEntry};
///
/// let entry = LogEntry { seq: 7, segment_root: [3; 32], len: 5, prev_entry_hash: [4; 32] };
/// let frame = Frame { entry, pq_sig: None, sig: [9; 64] };
/// let bytes = frame.encode();
/// assert_eq!(bytes[..LogEntry::LEN], entry.encode());
/// assert_eq!(Frame::decode(&bytes), Ok(frame));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Frame {
    /// The entry that is signed.
    pub entry: LogEntry,
    /// The ML-DSA-65 half of the signature, in version 2.
    pub pq_sig: Option<PqSignature>,
    /// The sender's Ed25519 signature over the 76 bytes of `entry`, or the Ed25519 half in
    /// version 2.
    pub sig: [u8; 64],
}

/// The record a stream ends with: the whole file's root and length, and the last entry.
///
/// # Examples
///
/// ```
/// use sluice_live::LogClose;
///
/// let close = LogClose {
///     final_root: [5; 32],
///     total_len: 12,
///     closed: 1_800_000_000_001,
///     last_entry_hash: [6; 32],
///     pq_sig: None,
///     sig: [0; 64],
/// };
/// assert_eq!(LogClose::decode(&close.encode()), Ok(close));
/// ```
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogClose {
    /// The BLAKE3 root of the whole file, which the caller checks.
    pub final_root: [u8; 32],
    /// The length of the whole file, the sum of every entry's `len`.
    pub total_len: u64,
    /// UTC milliseconds when the stream ended. Signed, and checked against nothing.
    pub closed: u64,
    /// The hash of the last entry, or of the `LogOpen` when there is none.
    pub last_entry_hash: [u8; 32],
    /// The ML-DSA-65 half of the signature, in version 2.
    pub pq_sig: Option<PqSignature>,
    /// The sender's Ed25519 signature over the first 80 bytes, or the Ed25519 half in version 2.
    pub sig: [u8; 64],
}

/// Writes fields end to end.
struct Writer {
    out: Vec<u8>,
}

impl Writer {
    fn new(capacity: usize) -> Self {
        Self {
            out: Vec::with_capacity(capacity),
        }
    }

    fn put(mut self, field: &[u8]) -> Self {
        self.out.extend_from_slice(field);
        self
    }

    /// The ML-DSA-65 half, when there is one, then the Ed25519 signature: the order RFC 10073
    /// writes a composite signature in.
    fn signatures(self, pq_sig: Option<&PqSignature>, sig: &[u8; 64]) -> Self {
        match pq_sig {
            Some(pq_sig) => self.put(pq_sig.as_bytes()),
            None => self,
        }
        .put(sig)
    }

    fn done(self, len: usize) -> Vec<u8> {
        debug_assert_eq!(self.out.len(), len, "the fields fill the record");
        self.out
    }
}

/// Reads fields end to end from a record whose length was checked.
struct Reader<'a> {
    rest: &'a [u8],
}

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> [u8; N] {
        let (field, rest) = self.rest.split_at(N);
        self.rest = rest;
        field.try_into().expect("split_at gave N bytes")
    }

    fn u32(&mut self) -> u32 {
        u32::from_le_bytes(self.take())
    }

    fn u64(&mut self) -> u64 {
        u64::from_le_bytes(self.take())
    }

    fn pq_key(&mut self) -> PqKey {
        PqKey::new(self.take::<PQ_KEY_LEN>())
    }

    /// The ML-DSA-65 half of a version 2 signature, and `None` in version 1.
    fn pq_sig(&mut self, hybrid: bool) -> Option<PqSignature> {
        hybrid.then(|| PqSignature::new(self.take::<PQ_SIG_LEN>()))
    }
}

/// Whether `bytes` is version 1 (`false`) or version 2 (`true`) of a record whose two lengths are
/// `len` and `hybrid_len`. Any other length breaks rule 1.
fn version(bytes: &[u8], len: usize, hybrid_len: usize) -> Result<(Reader<'_>, bool), Error> {
    let hybrid = match bytes.len() {
        n if n == len => false,
        n if n == hybrid_len => true,
        _ => return Err(Error::Verify(Fault::Length)),
    };
    Ok((Reader { rest: bytes }, hybrid))
}

impl LogOpen {
    /// The length of the encoding in version 1.
    ///
    /// # Examples
    ///
    /// ```
    /// assert_eq!(sluice_live::LogOpen::LEN, 124);
    /// ```
    pub const LEN: usize = 124;
    /// The length of the encoding in version 2: the ML-DSA-65 key among the signed bytes, then
    /// both halves of the signature.
    ///
    /// # Examples
    ///
    /// ```
    /// assert_eq!(sluice_live::LogOpen::HYBRID_LEN, 5385);
    /// ```
    pub const HYBRID_LEN: usize = 60 + PQ_KEY_LEN + PQ_SIG_LEN + 64;

    /// The bytes of the record, in the version its fields give.
    ///
    /// # Examples
    ///
    /// See [`LogOpen`].
    pub fn encode(&self) -> Vec<u8> {
        let len = if self.pq_sig.is_some() {
            Self::HYBRID_LEN
        } else {
            Self::LEN
        };
        Writer::new(len)
            .put(&self.signed())
            .signatures(self.pq_sig.as_ref(), &self.sig)
            .done(len)
    }

    /// The record in `bytes`, of either version.
    ///
    /// # Errors
    ///
    /// [`Error::Verify`] with [`Fault::Length`] unless `bytes` is 124 or 5,385 bytes long.
    ///
    /// # Examples
    ///
    /// See [`LogOpen`].
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let (mut r, hybrid) = version(bytes, Self::LEN, Self::HYBRID_LEN)?;
        let stream_id = r.take();
        let sender_key = r.take();
        let pq_key = hybrid.then(|| r.pq_key());
        Ok(Self {
            stream_id,
            sender_key,
            pq_key,
            segment_bytes: r.u32(),
            started: r.u64(),
            pq_sig: r.pq_sig(hybrid),
            sig: r.take(),
        })
    }

    /// The BLAKE3 hash of the signed bytes: the `prev_entry_hash` of `seq` 0, and the
    /// `last_entry_hash` of a stream with no entry. In version 1 they are the first 60 bytes.
    ///
    /// # Examples
    ///
    /// ```
    /// use sluice_live::LogOpen;
    ///
    /// let open = LogOpen::decode(&[0; LogOpen::LEN])?;
    /// assert_eq!(open.hash(), *blake3::hash(&[0; 60]).as_bytes());
    /// # Ok::<(), sluice_live::Error>(())
    /// ```
    pub fn hash(&self) -> [u8; 32] {
        *blake3::hash(&self.signed()).as_bytes()
    }

    /// Everything before the signature: 60 bytes in version 1, and 2,012 with the ML-DSA-65 key.
    pub(crate) fn signed(&self) -> Vec<u8> {
        let writer = Writer::new(60 + PQ_KEY_LEN)
            .put(&self.stream_id)
            .put(&self.sender_key);
        match &self.pq_key {
            Some(pq_key) => writer.put(pq_key.as_bytes()),
            None => writer,
        }
        .put(&self.segment_bytes.to_le_bytes())
        .put(&self.started.to_le_bytes())
        .out
    }
}

impl LogEntry {
    /// The length of the encoding.
    ///
    /// # Examples
    ///
    /// ```
    /// assert_eq!(sluice_live::LogEntry::LEN, 76);
    /// ```
    pub const LEN: usize = 76;

    /// The 76 bytes of the entry, which its signature covers.
    ///
    /// # Examples
    ///
    /// See [`LogEntry`].
    pub fn encode(&self) -> [u8; Self::LEN] {
        let mut out = [0; Self::LEN];
        out[..8].copy_from_slice(&self.seq.to_le_bytes());
        out[8..40].copy_from_slice(&self.segment_root);
        out[40..44].copy_from_slice(&self.len.to_le_bytes());
        out[44..].copy_from_slice(&self.prev_entry_hash);
        out
    }

    /// The entry in `bytes`.
    ///
    /// # Errors
    ///
    /// [`Error::Verify`] with [`Fault::Length`] unless `bytes` is 76 bytes long.
    ///
    /// # Examples
    ///
    /// See [`LogEntry`].
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        if bytes.len() != Self::LEN {
            return Err(Error::Verify(Fault::Length));
        }
        let mut r = Reader { rest: bytes };
        Ok(Self {
            seq: r.u64(),
            segment_root: r.take(),
            len: r.u32(),
            prev_entry_hash: r.take(),
        })
    }

    /// The BLAKE3 hash of the 76 bytes, which the next entry names as its `prev_entry_hash`.
    ///
    /// # Examples
    ///
    /// See [`LogEntry`].
    pub fn hash(&self) -> [u8; 32] {
        *blake3::hash(&self.encode()).as_bytes()
    }
}

impl Frame {
    /// The length of the encoding in version 1.
    ///
    /// # Examples
    ///
    /// ```
    /// assert_eq!(sluice_live::Frame::LEN, 140);
    /// ```
    pub const LEN: usize = 140;
    /// The length of the encoding in version 2.
    ///
    /// # Examples
    ///
    /// ```
    /// assert_eq!(sluice_live::Frame::HYBRID_LEN, 3449);
    /// ```
    pub const HYBRID_LEN: usize = LogEntry::LEN + PQ_SIG_LEN + 64;

    /// The bytes of the frame: the entry, then the signature.
    ///
    /// # Examples
    ///
    /// See [`Frame`].
    pub fn encode(&self) -> Vec<u8> {
        let len = if self.pq_sig.is_some() {
            Self::HYBRID_LEN
        } else {
            Self::LEN
        };
        Writer::new(len)
            .put(&self.entry.encode())
            .signatures(self.pq_sig.as_ref(), &self.sig)
            .done(len)
    }

    /// The frame in `bytes`, of either version.
    ///
    /// # Errors
    ///
    /// [`Error::Verify`] with [`Fault::Length`] unless `bytes` is 140 or 3,449 bytes long.
    ///
    /// # Examples
    ///
    /// See [`Frame`].
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let (mut r, hybrid) = version(bytes, Self::LEN, Self::HYBRID_LEN)?;
        let entry: [u8; LogEntry::LEN] = r.take();
        Ok(Self {
            entry: LogEntry::decode(&entry)?,
            pq_sig: r.pq_sig(hybrid),
            sig: r.take(),
        })
    }
}

impl LogClose {
    /// The length of the encoding in version 1.
    ///
    /// # Examples
    ///
    /// ```
    /// assert_eq!(sluice_live::LogClose::LEN, 144);
    /// ```
    pub const LEN: usize = 144;
    /// The length of the encoding in version 2.
    ///
    /// # Examples
    ///
    /// ```
    /// assert_eq!(sluice_live::LogClose::HYBRID_LEN, 3453);
    /// ```
    pub const HYBRID_LEN: usize = Self::SIGNED + PQ_SIG_LEN + 64;
    const SIGNED: usize = 80;

    /// The bytes of the record, in the version its fields give.
    ///
    /// # Examples
    ///
    /// See [`LogClose`].
    pub fn encode(&self) -> Vec<u8> {
        let len = if self.pq_sig.is_some() {
            Self::HYBRID_LEN
        } else {
            Self::LEN
        };
        Writer::new(len)
            .put(&self.signed())
            .signatures(self.pq_sig.as_ref(), &self.sig)
            .done(len)
    }

    /// The record in `bytes`, of either version.
    ///
    /// # Errors
    ///
    /// [`Error::Verify`] with [`Fault::Length`] unless `bytes` is 144 or 3,453 bytes long.
    ///
    /// # Examples
    ///
    /// See [`LogClose`].
    pub fn decode(bytes: &[u8]) -> Result<Self, Error> {
        let (mut r, hybrid) = version(bytes, Self::LEN, Self::HYBRID_LEN)?;
        Ok(Self {
            final_root: r.take(),
            total_len: r.u64(),
            closed: r.u64(),
            last_entry_hash: r.take(),
            pq_sig: r.pq_sig(hybrid),
            sig: r.take(),
        })
    }

    pub(crate) fn signed(&self) -> Vec<u8> {
        Writer::new(Self::SIGNED)
            .put(&self.final_root)
            .put(&self.total_len.to_le_bytes())
            .put(&self.closed.to_le_bytes())
            .put(&self.last_entry_hash)
            .done(Self::SIGNED)
    }
}
