//! The Windows mount against a real send: a range read through the folder is the sender's bytes,
//! and stopping the mount leaves the folder empty and unregistered.
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{Read, Seek, SeekFrom};
use std::time::{Duration, Instant};

use sluice_embed::{Client, ClientConfig, SendConfig};

/// Bytes no two offsets of which repeat in a short pattern, so a read from the wrong offset fails.
fn noise(len: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_7f4a_7c15_u64;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as u8
        })
        .collect()
}

#[test]
fn a_range_read_through_the_mount_is_the_senders_and_stopping_empties_the_folder() {
    // Windows refuses a sync root under AppData\Local\Temp, so the test works under the target.
    let dir = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
    let sent = dir.path().join("sent");
    std::fs::create_dir_all(sent.join("inner")).unwrap();
    let big = noise(6 << 20);
    std::fs::write(sent.join("big.bin"), &big).unwrap();
    std::fs::write(sent.join("inner").join("note.txt"), b"a note").unwrap();

    let client = Client::new(ClientConfig {
        home: Some(dir.path().join("home")),
        ..ClientConfig::default()
    })
    .unwrap();
    let send = client
        .send(
            std::slice::from_ref(&sent),
            &SendConfig {
                keep: Some(0),
                expires_in: None,
            },
        )
        .unwrap();
    let ticket = send.ticket().unwrap().to_string();

    let mountpoint = dir.path().join("mnt");
    std::fs::create_dir(&mountpoint).unwrap();
    std::fs::create_dir(dir.path().join("store")).unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let mounted = runtime.spawn({
        let mountpoint = mountpoint.clone();
        let store = dir.path().join("store");
        async move {
            sluice_mount::mount(&ticket, &mountpoint, &store, async {
                let _ = stopped.await;
            })
            .await
        }
    });

    let file = mountpoint.join("sent").join("big.bin");
    let start = Instant::now();
    while !file.exists() {
        if mounted.is_finished() {
            panic!("the mount ended: {:?}", runtime.block_on(mounted));
        }
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "the file never appeared"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(std::fs::metadata(&file).unwrap().len(), big.len() as u64);
    let mut handle = std::fs::File::open(&file).unwrap();
    handle.seek(SeekFrom::Start(3_000_001)).unwrap();
    let mut part = vec![0; 100_000];
    handle.read_exact(&mut part).unwrap();
    assert_eq!(part, big[3_000_001..3_100_001]);
    drop(handle);
    let note = std::fs::read(mountpoint.join("sent").join("inner").join("note.txt")).unwrap();
    assert_eq!(note, b"a note");

    stop.send(()).unwrap();
    runtime.block_on(mounted).unwrap().unwrap();
    assert_eq!(std::fs::read_dir(&mountpoint).unwrap().count(), 0);
    send.cancel();
}
