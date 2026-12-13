//! The composite signature against RFC 10073's own vector, and the rule that both halves verify.

use super::{
    LABEL, PQ_KEY_LEN, PQ_SIG_LEN, PqKey, PqSignature, SigningKey, VerifyingKey, composite_message,
    key_hash,
};

/// RFC 10073's test vector for `id-MLDSA65-Ed25519-SHA512`, from the draft's `testvectors.json`:
/// the message, the composite public key, the private key (the ML-DSA-65 seed, then the Ed25519
/// seed) and a signature with an empty context. The keys are published test keys.
const RFC_VECTOR: &str = include_str!("rfc10073-mldsa65-ed25519.txt");

fn field(name: &str) -> Vec<u8> {
    let line = RFC_VECTOR
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix(' '))
        .expect("the vector has the field");
    (0..line.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&line[i..i + 2], 16).expect("hex"))
        .collect()
}

fn split_key(public: &[u8]) -> ([u8; 32], PqKey) {
    let (pq, ed) = public.split_at(PQ_KEY_LEN);
    (
        ed.try_into().expect("32 bytes"),
        PqKey::from_slice(pq).expect("a key"),
    )
}

fn split_sig(sig: &[u8]) -> (PqSignature, [u8; 64]) {
    let (pq, ed) = sig.split_at(PQ_SIG_LEN);
    (
        PqSignature::from_slice(pq).expect("a signature"),
        ed.try_into().expect("64 bytes"),
    )
}

#[test]
fn the_rfc_signature_verifies() {
    let (ed, pq) = split_key(&field("pk"));
    let (pq_sig, ed_sig) = split_sig(&field("s"));
    let key = VerifyingKey::new(&ed, &pq).expect("the RFC's key is valid");
    assert!(key.verifies(&field("m"), &pq_sig, &ed_sig));
    assert!(!key.verifies(b"another message", &pq_sig, &ed_sig));
}

#[test]
fn the_rfc_private_key_gives_its_public_key_and_signs_for_it() {
    let sk = field("sk");
    let (pq_seed, ed_seed) = sk.split_at(32);
    let key = SigningKey::from_seeds(
        ed_seed.try_into().expect("32 bytes"),
        pq_seed.try_into().expect("32 bytes"),
    );
    let (ed, pq) = split_key(&field("pk"));
    assert_eq!(key.ed25519_key(), ed);
    assert_eq!(key.pq_key(), &pq);
    let (pq_sig, ed_sig) = key.sign(&field("m"));
    let verifier = VerifyingKey::new(&ed, &pq).expect("valid");
    assert!(verifier.verifies(&field("m"), &pq_sig, &ed_sig));
    // Ed25519 has one signature per key and message, so the Ed25519 half is the RFC's to the
    // byte: that pins `M'`, the prefix, the label and the SHA-512 of the message. The RFC's
    // ML-DSA-65 half is hedged, made with fresh randomness, so no signer reproduces its bytes; it
    // is checked by verifying, above and in `the_rfc_signature_verifies`, and ours by being
    // deterministic and verifying under the RFC's key.
    let (rfc_pq, rfc_ed) = split_sig(&field("s"));
    assert_eq!(ed_sig, rfc_ed, "the Ed25519 half");
    assert_ne!(pq_sig, rfc_pq, "the RFC's ML-DSA-65 half is hedged");
    assert!(verifier.verifies(&field("m"), &pq_sig, &rfc_ed));
    assert!(verifier.verifies(&field("m"), &rfc_pq, &ed_sig));
}

/// An ML-DSA-65 half that signs `M'` under any context but RFC 10073's label is refused. The
/// RFC's own signature verifying under [`LABEL`] is what shows the label is the context the RFC
/// gives; these show no other context passes in its place.
#[test]
fn an_ml_dsa_half_under_another_context_is_refused() {
    let key = SigningKey::from_seed(&[7; 32]);
    let verifier = VerifyingKey::new(&key.ed25519_key(), key.pq_key()).expect("valid");
    let (good, ed_sig) = key.sign(b"a");
    assert!(verifier.verifies(b"a", &good, &ed_sig));
    let signed = composite_message(b"a");
    for context in [&b""[..], b"sluice/live/entry/1", b"sluice/receipt/1"] {
        assert_ne!(context, LABEL);
        let other = key
            .pq
            .sign_deterministic(&signed, context)
            .expect("a short context");
        let other: [u8; PQ_SIG_LEN] = other.encode().into();
        assert!(
            !verifier.verifies(b"a", &PqSignature::new(other), &ed_sig),
            "context {:?}",
            String::from_utf8_lossy(context)
        );
    }
}

#[test]
fn one_half_alone_does_not_verify() {
    let key = SigningKey::from_seed(&[7; 32]);
    let verifier = VerifyingKey::new(&key.ed25519_key(), key.pq_key()).expect("valid");
    let (pq_a, ed_a) = key.sign(b"a");
    let (pq_b, ed_b) = key.sign(b"b");
    assert!(verifier.verifies(b"a", &pq_a, &ed_a));
    assert!(!verifier.verifies(b"a", &pq_a, &ed_b), "a bad Ed25519 half");
    assert!(!verifier.verifies(b"a", &pq_b, &ed_a), "a bad ML-DSA half");
    let mut flipped = *pq_a.as_bytes();
    flipped[100] ^= 1;
    assert!(!verifier.verifies(b"a", &PqSignature::new(flipped), &ed_a));
}

#[test]
fn a_plain_ed25519_signature_of_the_message_is_not_the_ed25519_half() {
    use ed25519_dalek::Signer;

    let key = SigningKey::from_seed(&[7; 32]);
    let verifier = VerifyingKey::new(&key.ed25519_key(), key.pq_key()).expect("valid");
    let (pq_sig, _) = key.sign(b"a");
    let plain = ed25519_dalek::SigningKey::from_bytes(&[7; 32])
        .sign(b"a")
        .to_bytes();
    assert!(!verifier.verifies(b"a", &pq_sig, &plain));
}

#[test]
fn signing_is_deterministic_and_the_key_follows_the_seed() {
    let key = SigningKey::from_seed(&[7; 32]);
    assert_eq!(key.sign(b"a"), key.sign(b"a"));
    assert_eq!(
        key.pq_key(),
        SigningKey::from_seed(&[7; 32]).pq_key(),
        "one seed, one key"
    );
    assert_ne!(key.pq_key(), SigningKey::from_seed(&[8; 32]).pq_key());
    assert_eq!(
        key.ed25519_key(),
        ed25519_dalek::SigningKey::from_bytes(&[7; 32])
            .verifying_key()
            .to_bytes(),
        "the Ed25519 half is the identity itself"
    );
}

#[test]
fn the_key_hash_covers_both_keys() {
    let key = SigningKey::from_seed(&[7; 32]);
    let other = SigningKey::from_seed(&[8; 32]);
    let hash = key.key_hash();
    assert_ne!(hash, key_hash(&other.ed25519_key(), key.pq_key()));
    assert_ne!(hash, key_hash(&key.ed25519_key(), other.pq_key()));
    let mut composite = key.pq_key().as_bytes().to_vec();
    composite.extend_from_slice(&key.ed25519_key());
    assert_eq!(hash, *blake3::hash(&composite).as_bytes());
}

#[test]
fn a_key_of_small_order_is_refused() {
    let key = SigningKey::from_seed(&[7; 32]);
    assert!(VerifyingKey::new(&[0; 32], key.pq_key()).is_none());
}
