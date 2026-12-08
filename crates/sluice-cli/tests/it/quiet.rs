//! `--quiet` leaves out the lines that only say how far a transfer got, and nothing else: the
//! ticket still goes to stdout and the received file is still written.

use crate::common::{data, recv_in, start, wait_for_sender};

#[test]
fn a_quiet_receive_writes_the_file_and_no_progress_or_summary_line() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    let file = dir.path().join("quiet.bin");
    let body = data(256 * 1024, 4);
    std::fs::write(&file, &body).unwrap();

    let (mut sender, ticket) = start(&home, &file, "1h");
    let result = recv_in(&out, &home, &ticket, &["--quiet"]);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{stderr}");
    assert_eq!(std::fs::read(out.join("quiet.bin")).unwrap(), body);
    for chatter in ["receiving", "verified", "done,", "wrote", "% "] {
        assert!(!stderr.contains(chatter), "{chatter:?} on stderr: {stderr}");
    }
    assert!(
        result.stdout.is_empty(),
        "a receive into a folder prints nothing on stdout"
    );
    wait_for_sender(&mut sender);
}

/// Without `--quiet` the same receive says what it wrote, so the test above is not passing only
/// because a receive says nothing anyway.
#[test]
fn a_receive_without_quiet_says_what_it_wrote() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let out = dir.path().join("out");
    std::fs::create_dir(&out).unwrap();
    let file = dir.path().join("loud.bin");
    std::fs::write(&file, data(64 * 1024, 6)).unwrap();

    let (mut sender, ticket) = start(&home, &file, "1h");
    let result = recv_in(&out, &home, &ticket, &[]);
    let stderr = String::from_utf8_lossy(&result.stderr);
    assert!(result.status.success(), "{stderr}");
    assert!(stderr.contains("wrote"), "{stderr}");
    wait_for_sender(&mut sender);
}
