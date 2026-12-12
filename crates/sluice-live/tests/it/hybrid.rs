//! Version 2 of the log: the same rules, with the hybrid signature, the ML-DSA-65 key in the
//! `LogOpen`, and a ticket that names the composite key by its hash. A stream is read in the
//! version its ticket names and no other.

use sluice_live::hybrid::{PqSignature, SigningKey};
use sluice_live::{Error, Fault, Frame, LogClose, LogEntry, LogOpen, Outcome, Receiver, Sender};

use crate::common::{S, STREAM};

/// The identity seed of RFC 8032 section 7.1, TEST 1, which is published.
const SEED: [u8; 32] = [
    0x9d, 0x61, 0xb1, 0x9d, 0xef, 0xfd, 0x5a, 0x60, 0xba, 0x84, 0x4a, 0xf4, 0x92, 0xec, 0x2c, 0xc4,
    0x44, 0x49, 0xc5, 0x69, 0x7b, 0x32, 0x69, 0x19, 0x70, 0x3b, 0xac, 0x03, 0x1c, 0xae, 0x7f, 0x60,
];

struct Stream {
    sender_key: [u8; 32],
    key_hash: [u8; 32],
    open: Vec<u8>,
    frames: Vec<Frame>,
    close: LogClose,
}

/// A version 2 stream of `lens`, closed.
fn stream(lens: &[u32]) -> Stream {
    let key = SigningKey::from_seed(&SEED);
    let (sender_key, key_hash) = (key.ed25519_key(), key.key_hash());
    let mut sender = Sender::new_hybrid(key, STREAM, S, 1_800_000_000_000).expect("in bounds");
    let open = sender.log_open().encode();
    let frames = lens
        .iter()
        .enumerate()
        .map(|(i, &len)| sender.seal([i as u8; 32], len).expect("a valid chain"))
        .collect();
    let close = sender.close([0xf0; 32], 1_800_000_000_001);
    Stream {
        sender_key,
        key_hash,
        open,
        frames,
        close,
    }
}

fn receiver(stream: &Stream) -> Receiver {
    Receiver::new_hybrid(STREAM, stream.sender_key, stream.key_hash, &stream.open)
        .expect("the open is valid")
}

#[test]
fn a_version_2_chain_is_accepted_and_closes() {
    let stream = stream(&[S, S, 10]);
    assert_eq!(stream.open.len(), LogOpen::HYBRID_LEN);
    let mut receiver = receiver(&stream);
    for (seq, frame) in stream.frames.iter().enumerate() {
        let bytes = frame.encode();
        assert_eq!(bytes.len(), Frame::HYBRID_LEN);
        assert!(matches!(
            receiver.frame(&bytes),
            Outcome::Accepted { seq: s, .. } if s == seq as u64
        ));
        assert_eq!(receiver.frame(&bytes), Outcome::Repeat { seq: seq as u64 });
    }
    let close = stream.close.encode();
    assert_eq!(close.len(), LogClose::HYBRID_LEN);
    assert_eq!(
        receiver.close(&close),
        Outcome::Closed {
            final_root: [0xf0; 32],
            total_len: 2 * u64::from(S) + 10
        }
    );
}

#[test]
fn the_ticket_version_decides_the_open() {
    let stream = stream(&[]);
    assert_eq!(
        Receiver::new(STREAM, stream.sender_key, &stream.open),
        Err(Error::Verify(Fault::Length)),
        "a version 1 ticket does not read a version 2 open"
    );
    let v1 = Sender::new(
        ed25519_dalek::SigningKey::from_bytes(&SEED),
        STREAM,
        S,
        1_800_000_000_000,
    )
    .expect("in bounds")
    .log_open()
    .encode();
    assert_eq!(
        Receiver::new_hybrid(STREAM, stream.sender_key, stream.key_hash, &v1),
        Err(Error::Verify(Fault::Length)),
        "a version 2 ticket does not read a version 1 open, so the hybrid cannot be stripped"
    );
}

#[test]
fn an_open_with_another_pq_key_is_not_the_ticket_s() {
    let stream = stream(&[]);
    let mut key_hash = stream.key_hash;
    key_hash[0] ^= 1;
    assert_eq!(
        Receiver::new_hybrid(STREAM, stream.sender_key, key_hash, &stream.open),
        Err(Error::Verify(Fault::Ticket))
    );
    // Another sender's key and signatures in the open: the open verifies on its own, and the
    // ticket's hash is what refuses it.
    let other = SigningKey::from_seed(&[7; 32]);
    let forged = Sender::new_hybrid(other, STREAM, S, 0)
        .expect("in bounds")
        .log_open();
    let mut swapped = LogOpen::decode(&stream.open).expect("valid");
    swapped.pq_key = forged.pq_key;
    swapped.pq_sig = forged.pq_sig;
    assert_eq!(
        Receiver::new_hybrid(
            STREAM,
            stream.sender_key,
            stream.key_hash,
            &swapped.encode()
        ),
        Err(Error::Verify(Fault::Ticket))
    );
}

#[test]
fn each_half_of_the_signature_is_checked() {
    let stream = stream(&[S]);
    let mut open = LogOpen::decode(&stream.open).expect("valid");
    open.sig[0] ^= 1;
    assert_eq!(
        Receiver::new_hybrid(STREAM, stream.sender_key, stream.key_hash, &open.encode()),
        Err(Error::Verify(Fault::Signature)),
        "the Ed25519 half"
    );
    let mut receiver = receiver(&stream);
    let frame = &stream.frames[0];
    let mut pq_damaged = frame.clone();
    let mut pq = *frame.pq_sig.as_ref().expect("version 2").as_bytes();
    pq[7] ^= 1;
    pq_damaged.pq_sig = Some(PqSignature::new(pq));
    assert_eq!(
        receiver.frame(&pq_damaged.encode()),
        Outcome::Refused(Fault::Signature),
        "the ML-DSA-65 half"
    );
    let mut ed_damaged = frame.clone();
    ed_damaged.sig[3] ^= 1;
    assert_eq!(
        receiver.frame(&ed_damaged.encode()),
        Outcome::Refused(Fault::Signature),
        "the Ed25519 half"
    );
    assert!(matches!(
        receiver.frame(&frame.encode()),
        Outcome::Accepted { seq: 0, .. }
    ));
}

#[test]
fn a_record_of_version_1_is_refused_by_its_length() {
    let stream = stream(&[S]);
    let mut receiver = receiver(&stream);
    let v1 = crate::common::chain(&[S]);
    assert_eq!(
        receiver.frame(&v1[0].encode()),
        Outcome::Refused(Fault::Length)
    );
    assert_eq!(
        receiver.close(&crate::common::close_of(&v1).encode()),
        Outcome::Refused(Fault::Length)
    );
    // And the other way: a version 2 frame to a version 1 receiver.
    let mut v1_receiver = crate::common::receiver();
    assert_eq!(
        v1_receiver.frame(&stream.frames[0].encode()),
        Outcome::Refused(Fault::Length)
    );
}

#[test]
fn a_hybrid_signature_under_a_version_1_label_does_not_verify() {
    let stream = stream(&[]);
    let mut receiver = receiver(&stream);
    let key = SigningKey::from_seed(&SEED);
    let entry = LogEntry {
        seq: 0,
        segment_root: [1; 32],
        len: S,
        prev_entry_hash: LogOpen::decode(&stream.open).expect("valid").hash(),
    };
    let message = |label: &[u8]| {
        let mut out = label.to_vec();
        out.push(0);
        out.extend_from_slice(&STREAM);
        out.extend_from_slice(&entry.encode());
        out
    };
    let signed = |label: &[u8]| {
        let (pq_sig, sig) = key.sign(&message(label));
        Frame {
            entry,
            pq_sig: Some(pq_sig),
            sig,
        }
    };
    assert_eq!(
        receiver.frame(&signed(b"sluice/live/entry/1").encode()),
        Outcome::Refused(Fault::Signature)
    );
    assert!(matches!(
        receiver.frame(&signed(b"sluice/live/entry/2").encode()),
        Outcome::Accepted { seq: 0, .. }
    ));
}

#[test]
fn two_signed_entries_for_one_seq_abort_in_version_2() {
    let stream = stream(&[S]);
    let mut receiver = receiver(&stream);
    assert!(matches!(
        receiver.frame(&stream.frames[0].encode()),
        Outcome::Accepted { .. }
    ));
    // The same sender seals another first segment: a second history.
    let other = self::stream(&[10]);
    assert_eq!(
        receiver.frame(&other.frames[0].encode()),
        Outcome::Aborted {
            seq: 0,
            reason: Fault::Fork
        }
    );
}
