//! A receive that fetches one transfer from two senders at once.

use super::*;

fn with_mirror(out: &Path, mirror: &str) -> super::ReceiveOptions {
    let mut options = options(out);
    options.mirrors = vec![crate::ticket::Ticket::decode(mirror).unwrap()];
    options
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_large_file_arrives_from_two_senders_and_both_serve_it() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("disk.img");
    let body: Vec<u8> = (0..(12 << 20)).map(|i: u32| (i % 251) as u8).collect();
    fs::write(&source, &body).unwrap();
    let (first, text) = prepared_paths_in(&dir, "a", std::slice::from_ref(&source)).await;
    let (second, mirror) = prepared_paths_in(&dir, "b", std::slice::from_ref(&source)).await;
    let (first_tx, _first_rx) = tokio::sync::mpsc::unbounded_channel();
    let (second_tx, mut second_rx) = tokio::sync::mpsc::unbounded_channel();
    let one = tokio::spawn(async move { first.serve(Keep::UntilStopped, &first_tx).await });
    let two = tokio::spawn(async move { second.serve(Keep::UntilStopped, &second_tx).await });

    let out = dir.path().join("received");
    let received = super::receive(&text, &with_mirror(&out, &mirror), &no_events())
        .await
        .unwrap();
    assert_eq!(fs::read(out.join("disk.img")).unwrap(), body);
    assert_eq!(received.bytes, body.len() as u64);
    let mut mirror_served = false;
    while let Ok(event) = second_rx.try_recv() {
        mirror_served |= matches!(event, Event::ReceiverStarted { .. });
    }
    assert!(mirror_served, "the mirror never served a request");
    one.abort();
    two.abort();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_mirror_of_other_content_is_refused_before_anything_is_fetched() {
    let dir = tempfile::tempdir().unwrap();
    let (first, text) = prepared(&dir, b"the content the ticket names").await;
    let other = dir.path().join("other.txt");
    fs::write(&other, b"something else entirely").unwrap();
    let (_second, mirror) = prepared_paths_in(&dir, "b", &[other]).await;
    drop(first);
    let out = dir.path().join("received");
    let err = super::receive(&text, &with_mirror(&out, &mirror), &no_events())
        .await
        .unwrap_err();
    assert!(
        matches!(err, Error::Policy(ref m) if m.contains("different content")),
        "{err}"
    );
    assert!(!out.exists());
}
