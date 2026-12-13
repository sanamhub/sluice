//! What a receiver says about one record, and where its stream stands.

use crate::Fault;

/// What the receiver made of one record.
///
/// # Examples
///
/// ```
/// use sluice_live::{Fault, Outcome};
///
/// let refused = Outcome::Refused(Fault::Signature);
/// assert_ne!(refused, Outcome::Repeat { seq: 0 });
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The entry is the next link of the chain. Its segment can be fetched and kept.
    Accepted {
        /// The entry's place in the chain.
        seq: u64,
        /// The root its segment is fetched and verified by.
        segment_root: [u8; 32],
        /// The length of the segment.
        len: u32,
    },
    /// The frame repeats an accepted entry and was dropped.
    Repeat {
        /// The entry it repeats.
        seq: u64,
    },
    /// The record was refused and changed nothing. Another provider can give the right one.
    Refused(Fault),
    /// The stream is closed. The caller hashes the file it assembled and compares the hash with
    /// `final_root`, which this crate has no bytes to do.
    Closed {
        /// The BLAKE3 root of the whole file.
        final_root: [u8; 32],
        /// The length of the whole file, which the entries add up to.
        total_len: u64,
    },
    /// The sender broke the chain. Only the segments of entries before `seq` are kept.
    Aborted {
        /// The first entry that is not kept.
        seq: u64,
        /// The rule the sender broke.
        reason: Fault,
    },
}

/// Where the stream stands.
///
/// # Examples
///
/// See [`Receiver`](crate::Receiver).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    /// Entries are still arriving.
    Open {
        /// The `seq` of the next entry, which is the number of entries accepted.
        next_seq: u64,
    },
    /// A `LogClose` was accepted.
    Closed {
        /// The BLAKE3 root of the whole file.
        final_root: [u8; 32],
        /// The length of the whole file.
        total_len: u64,
    },
    /// The stream was aborted.
    Aborted {
        /// The first entry that is not kept.
        seq: u64,
        /// The rule the sender broke.
        reason: Fault,
    },
}
