use iroh_blobs::Hash;

use super::{Ledger, Phase};

/// The send is done once every blob is served and the connection that took them closed, and a
/// done send refuses every request.
#[test]
fn a_send_is_done_after_every_blob_and_the_close() {
    let (a, b) = (Hash::new(b"a"), Hash::new(b"b"));
    let mut ledger = Ledger::new(&[(a, 100), (b, 50)]);
    assert_eq!(ledger.status().phase, Phase::Waiting);
    assert!(ledger.may_all(1, &[a]));
    assert!(!ledger.may_all(1, &[Hash::new(b"other")]));
    assert_eq!(ledger.status().phase, Phase::Sending);
    assert!(!ledger.sent(1, 1, a, &[(0, 100)], 60, false));
    assert_eq!(ledger.status().sent, 60);
    assert!(!ledger.sent(1, 1, a, &[(0, 100)], u64::MAX, true));
    assert!(
        ledger.sent(1, 2, b, &[(0, 50)], u64::MAX, true),
        "the grace starts"
    );
    assert_eq!(ledger.status().sent, 150);
    assert_ne!(ledger.status().phase, Phase::Done);
    assert!(ledger.closed(1));
    assert_eq!(ledger.status().phase, Phase::Done);
    assert!(!ledger.may_all(2, &[a]));
}

/// Two requests for the same half are one half, and a stopped request counts what it sent.
#[test]
fn half_a_blob_twice_is_not_the_blob() {
    let a = Hash::new(b"a");
    let mut ledger = Ledger::new(&[(a, 100)]);
    ledger.sent(1, 1, a, &[(0, 50)], u64::MAX, true);
    ledger.sent(2, 1, a, &[(0, 50)], u64::MAX, true);
    ledger.sent(3, 1, a, &[(0, 100)], 30, true);
    assert_eq!(ledger.status().sent, 50);
    assert!(!ledger.closed(1));
    assert_ne!(ledger.status().phase, Phase::Done);
}
