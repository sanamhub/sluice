//! Which bytes of a blob a request asked for, and whether everything served of it covers the whole
//! blob: the native sender's byte count (`sluice-core`'s `policy/delivery.rs`), which ends a
//! one-time send. Two requests for the same half are one half, and an aborted request counts only
//! the bytes it sent.

use std::ops::{Bound, RangeBounds};

use iroh_blobs::protocol::ChunkRangesSeq;

/// How many separate ranges one blob is accounted in. Past it the blob never counts as delivered,
/// which keeps the tab serving rather than stopping early.
const MAX_SPANS: usize = 4096;
/// The chunk number a request uses for "the last chunk", before it knows the blob's size.
const LAST_CHUNK: u64 = u64::MAX;
/// The size of one `iroh-blobs` chunk, which is what a chunk range counts in.
const CHUNK_BYTES: u64 = 1024;

/// The byte ranges of blob 0 a request asked for, clamped to a blob of `size` bytes. The
/// last-chunk marker is the blob's final chunk.
pub(super) fn requested(ranges: &ChunkRangesSeq, size: u64) -> Vec<(u64, u64)> {
    let mut out = Vec::new();
    for range in ranges[0].iter() {
        let (start, end) = match (range.start_bound(), range.end_bound()) {
            (Bound::Included(chunk), _) if chunk.0 == LAST_CHUNK => {
                (size.saturating_sub(1) / CHUNK_BYTES * CHUNK_BYTES, size)
            }
            (Bound::Included(chunk), Bound::Excluded(end)) => {
                match (offset(chunk.0), offset(end.0)) {
                    (Some(start), Some(end)) => (start, end),
                    _ => continue,
                }
            }
            (Bound::Included(chunk), Bound::Unbounded) => match offset(chunk.0) {
                Some(start) => (start, u64::MAX),
                None => continue,
            },
            (Bound::Included(chunk), Bound::Included(_)) => match offset(chunk.0) {
                Some(start) => (start, start.saturating_add(CHUNK_BYTES)),
                None => continue,
            },
            _ => continue,
        };
        let (start, end) = (start.min(size), end.min(size));
        if start < end {
            out.push((start, end));
        }
    }
    out
}

/// The byte offset of a chunk number, or `None` when it does not fit.
fn offset(chunk: u64) -> Option<u64> {
    chunk.checked_mul(CHUNK_BYTES)
}

/// The first `sent` bytes of `ranges`, which is what a request that stopped got through: a
/// provider writes the ranges in order.
pub(super) fn front(ranges: &[(u64, u64)], sent: u64) -> Vec<(u64, u64)> {
    let mut left = sent;
    let mut out = Vec::new();
    for &(start, end) in ranges {
        if left == 0 {
            break;
        }
        let take = (end - start).min(left);
        out.push((start, start + take));
        left -= take;
    }
    out
}

/// Adds one range to a merged, ascending list of them.
pub(super) fn add(spans: &mut Vec<(u64, u64)>, start: u64, end: u64) {
    if start >= end || spans.len() >= MAX_SPANS {
        return;
    }
    spans.push((start, end));
    spans.sort_unstable();
    let mut merged: Vec<(u64, u64)> = Vec::with_capacity(spans.len());
    for (start, end) in spans.drain(..) {
        match merged.last_mut() {
            Some(last) if start <= last.1 => last.1 = last.1.max(end),
            _ => merged.push((start, end)),
        }
    }
    *spans = merged;
}

/// How many bytes the spans hold.
pub(super) fn covered(spans: &[(u64, u64)]) -> u64 {
    spans.iter().map(|(start, end)| end - start).sum()
}

#[cfg(test)]
mod tests {
    use iroh_blobs::protocol::{ChunkRanges, ChunkRangesExt, ChunkRangesSeq};

    use super::{add, covered, front, requested};

    fn ask(ranges: ChunkRanges, size: u64) -> Vec<(u64, u64)> {
        requested(&ChunkRangesSeq::from_ranges([ranges]), size)
    }

    #[test]
    fn asking_twice_for_the_first_half_is_not_the_whole_blob() {
        let mut spans = Vec::new();
        for _ in 0..2 {
            for (start, end) in ask(ChunkRanges::bytes(..4096), 8192) {
                add(&mut spans, start, end);
            }
        }
        assert_eq!(spans, [(0, 4096)]);
        for (start, end) in ask(ChunkRanges::bytes(4096..), 8192) {
            add(&mut spans, start, end);
        }
        assert_eq!(spans, [(0, 8192)]);
        assert_eq!(covered(&spans), 8192);
    }

    #[test]
    fn the_last_chunk_is_the_tail_of_the_blob() {
        assert_eq!(ask(ChunkRanges::last_chunk(), 5000), [(4096, 5000)]);
    }

    #[test]
    fn a_request_that_stopped_counts_what_it_sent() {
        assert_eq!(front(&[(0, 100), (200, 300)], 150), [(0, 100), (200, 250)]);
    }
}
