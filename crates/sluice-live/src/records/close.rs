//! The encoding of a `LogClose`, in both versions.

use super::LogClose;
use super::fields::{Writer, version};
use crate::Error;
use crate::hybrid::PQ_SIG_LEN;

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
    /// [`Error::Verify`] with [`Fault::Length`](crate::Fault::Length) unless `bytes` is 144 or 3,453 bytes long.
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
