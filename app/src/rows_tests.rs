//! The transfer list's state, driven by the events the engine sends.

use std::path::PathBuf;

use sluice_core::engine::{Event, PathKind, StopEnd};

use super::{End, Phase, Retry, Rows};

#[test]
fn a_send_waits_then_moves_then_is_sent() {
    let mut rows = Rows::default();
    rows.track(1, true, "report.pdf", 0, None);
    assert_eq!(rows.rows[0].phase, Phase::Waiting);
    assert_eq!(rows.rows[0].status(), "Waiting for the receiver to connect");
    assert!(rows.rows[0].can_stop());

    rows.apply(
        1,
        &Event::ReceiverStarted {
            endpoint: "ab".into(),
            relayed: false,
        },
    );
    rows.apply(
        1,
        &Event::Connected {
            path: PathKind::Direct,
            relay: None,
        },
    );
    rows.apply(
        1,
        &Event::Progress {
            bytes: 500_000,
            total: 1_000_000,
        },
    );
    let row = &rows.rows[0];
    assert_eq!(row.phase, Phase::Moving);
    assert!((row.level() - 0.5).abs() < f32::EPSILON);
    assert_eq!(row.status(), "500 KB of 1.0 MB, direct connection");

    rows.end(1, End::Sent(StopEnd::Downloaded));
    let row = &rows.rows[0];
    assert_eq!((row.phase, row.note.as_str()), (Phase::Done, "Sent"));
    assert!(!row.can_stop() && !row.can_reveal());
    assert_eq!(rows.spoken, "Sending report.pdf: Sent");
}

#[test]
fn a_receive_that_lands_can_be_shown_in_its_folder() {
    let mut rows = Rows::default();
    rows.track(2, false, "photos", 3_000_000, None);
    rows.apply(
        2,
        &Event::Connected {
            path: PathKind::Relayed,
            relay: None,
        },
    );
    assert_eq!(rows.rows[0].note, "Receiving");
    rows.end(2, End::Received(PathBuf::from("/in/photos")));
    let row = &rows.rows[0];
    assert!(row.can_reveal());
    assert!((row.level() - 1.0).abs() < f32::EPSILON);
    assert!(
        row.status()
            .starts_with("Received and verified, 3.0 MB in ")
    );
}

#[test]
fn a_stopped_transfer_is_not_a_failure_and_a_failed_receive_can_retry() {
    let mut rows = Rows::default();
    rows.track(3, true, "a", 0, None);
    rows.end(
        3,
        End::Failed {
            cancelled: true,
            message: "cancelled".into(),
        },
    );
    assert_eq!(rows.rows[0].phase, Phase::Cancelled);
    assert_eq!(rows.rows[0].note, "Stopped");

    rows.track(4, false, "b", 10, None);
    rows.set_retry(
        4,
        Retry {
            ticket: "sluice1x".into(),
            out: None,
            name: "b".into(),
            size: 10,
        },
    );
    rows.end(
        4,
        End::Failed {
            cancelled: false,
            message: "the sender went away".into(),
        },
    );
    assert!(rows.rows[0].can_retry());
    assert_eq!(rows.rows[0].status(), "the sender went away");
}

#[test]
fn a_retry_takes_the_failed_rows_place() {
    let mut rows = Rows::default();
    rows.track(1, false, "old", 0, None);
    rows.track(2, true, "other", 0, None);
    rows.track(3, false, "new", 0, None);
    rows.replace(1, 3);
    let ids: Vec<u64> = rows.rows.iter().map(|r| r.id).collect();
    assert_eq!(ids, [2, 3]);
}

#[test]
fn an_end_is_said_once_and_progress_is_never_said() {
    let mut rows = Rows::default();
    rows.track(5, false, "x", 10, None);
    rows.say_started(5);
    assert_eq!(rows.spoken, "Receiving x: started");
    rows.apply(
        5,
        &Event::Progress {
            bytes: 5,
            total: 10,
        },
    );
    assert_eq!(rows.spoken, "Receiving x: started");
    rows.end(5, End::Received(PathBuf::from("x")));
    rows.end(5, End::Received(PathBuf::from("x")));
    assert_eq!(rows.spoken, "Receiving x: Received and verified");
}

#[test]
fn an_event_for_an_unknown_row_changes_nothing() {
    let mut rows = Rows::default();
    assert!(!rows.apply(9, &Event::Progress { bytes: 1, total: 2 }));
}
