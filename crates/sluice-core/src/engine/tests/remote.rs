//! Reading the files of a ticket in place, a range at a time.

use super::*;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_range_of_a_blob_and_of_a_packed_file_reads_back_exactly() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("set");
    fs::create_dir_all(&source).unwrap();
    let big: Vec<u8> = (0..(3 << 20)).map(|i: u32| (i % 241) as u8).collect();
    fs::write(source.join("big.bin"), &big).unwrap();
    fs::write(source.join("note.txt"), b"a small file inside a pack").unwrap();
    let (outgoing, text) = prepared_paths(&dir, &[source]).await;
    let (serve_tx, _serve_rx) = tokio::sync::mpsc::unbounded_channel();
    let serve = tokio::spawn(async move { outgoing.serve(Keep::UntilStopped, &serve_tx).await });

    let store_root = dir.path().join("cache");
    fs::create_dir_all(&store_root).unwrap();
    let remote = crate::engine::Remote::open(
        &text,
        &store_root,
        crate::manifest::Limits::default(),
        no_events(),
    )
    .await
    .unwrap();
    let index = |name: &str| {
        remote
            .entries()
            .iter()
            .position(|e| e.path.as_str().ends_with(name))
            .unwrap()
    };
    let middle = remote
        .read(index("big.bin"), 1_000_000, 70_000)
        .await
        .unwrap();
    assert_eq!(middle, big[1_000_000..1_070_000]);
    let again = remote.read(index("big.bin"), 1_010_000, 10).await.unwrap();
    assert_eq!(again, big[1_010_000..1_010_010]);
    let tail = remote
        .read(index("big.bin"), big.len() as u64 - 5, 100)
        .await
        .unwrap();
    assert_eq!(tail, big[big.len() - 5..]);
    assert!(
        remote
            .read(index("big.bin"), big.len() as u64, 10)
            .await
            .unwrap()
            .is_empty()
    );
    let note = remote.read(index("note.txt"), 2, 5).await.unwrap();
    assert_eq!(note, b"small");
    let folder = remote
        .entries()
        .iter()
        .position(|e| e.kind == crate::manifest::Kind::Dir);
    if let Some(folder) = folder {
        assert!(remote.read(folder, 0, 1).await.is_err());
    }
    crate::engine::Remote::close(remote).await.unwrap();
    assert_eq!(fs::read_dir(&store_root).unwrap().count(), 0);
    serve.abort();
}
