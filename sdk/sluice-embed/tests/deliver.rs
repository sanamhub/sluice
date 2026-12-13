//! A delivery from a client to a daemon it paired with, the way the app pairs and sends: the daemon
//! makes a pairing ticket, the client's home redeems it and keeps the daemon on its list, and
//! `Client::deliver` lands files in the daemon's inbox under the name it asked for.

use std::time::Duration;

use sluice_core::{
    Home,
    device::Grant,
    engine::{self, Delivery, InboxFolder, Listener, PairOutcome, RelayModeChoice},
    paired::{Paired, PairedDaemon},
    ticket::Ticket,
};
use sluice_embed::{Client, ClientConfig, Outcome};

#[test]
fn a_paired_client_delivers_into_the_inbox_and_a_taken_name_gets_a_number() {
    let dir = tempfile::tempdir().unwrap();
    let laptop = dir.path().join("laptop");
    let desktop = dir.path().join("desktop");
    let inbox = dir.path().join("inbox");
    let runtime = tokio::runtime::Runtime::new().unwrap();

    // The desktop listens with an inbox and makes a pairing ticket.
    let listener = runtime.block_on(async {
        let home = Home::open(&desktop).unwrap();
        Listener::bind(
            &home,
            RelayModeChoice::Loopback,
            Some(InboxFolder {
                path: inbox.clone(),
                quota: 1 << 20,
            }),
        )
        .await
        .unwrap()
    });
    let mut reports = listener.deliveries();
    let made = listener
        .pair(Grant::Deliver, None, Some("laptop"), None)
        .unwrap();

    // The laptop redeems it and keeps the desktop on its list, then lets go of its home.
    runtime.block_on(async {
        let home = Home::open(&laptop).unwrap();
        let outcome = engine::redeem(&home, &made.text).await.unwrap();
        assert_eq!(outcome, PairOutcome::Accepted(Grant::Deliver));
        let ticket = Ticket::decode(&made.text).unwrap();
        Paired::open(home.path())
            .add(PairedDaemon {
                name: "desktop".to_string(),
                endpoint_id: *ticket.endpoint_id(),
                addrs: ticket.addrs().to_vec(),
                relay: None,
                grant: Grant::Deliver,
                paired_ms: engine::now_ms(),
            })
            .unwrap();
    });

    let note = dir.path().join("note.txt");
    std::fs::write(&note, b"from the laptop").unwrap();
    let client = Client::new(ClientConfig {
        home: Some(laptop),
        relay: None,
        n0_relays: false,
    })
    .unwrap();

    for landed in ["note", "note 2"] {
        let transfer = client
            .deliver(std::slice::from_ref(&note), "desktop", Some("note"))
            .unwrap();
        assert!(matches!(transfer.wait().unwrap(), Outcome::Sent(_)));
        // The send ends when the desktop has every byte; its receive reports the end just after.
        let ended = runtime.block_on(async {
            loop {
                let report = tokio::time::timeout(Duration::from_secs(30), reports.recv())
                    .await
                    .expect("the delivery never ended")
                    .unwrap();
                if let Delivery::Ended { error, .. } = report {
                    return error;
                }
            }
        });
        assert_eq!(ended, None);
        assert_eq!(
            std::fs::read(inbox.join(landed).join("note.txt")).unwrap(),
            b"from the laptop"
        );
    }

    // A device that is not on the list is refused before anything is prepared.
    assert!(
        client
            .deliver(std::slice::from_ref(&note), "nas", None)
            .is_err()
    );
}
