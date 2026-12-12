//! The daemon a command calls: the local one over its socket or pipe, or with `--remote NAME` a
//! daemon this device paired with a `control` grant, over iroh (ADR 0039, `SPEC.md` section 11.4).

use sluice_api::{Client, Remote};
use sluice_core::device::Grant;
use sluice_core::paired::Paired;
use sluice_core::{Error, Home};

use crate::daemon::refused;

/// A client of one daemon, and for a remote one the endpoint its connection runs on.
pub(crate) struct Target {
    pub(crate) client: Client,
    remote: Option<Remote>,
}

impl Target {
    /// Connects to the local daemon, or to the paired daemon this device calls `remote`.
    pub(crate) async fn connect(remote: Option<&str>) -> Result<Self, Error> {
        let Some(name) = remote else {
            let client = sluice_api::connect(&Home::locate()?)
                .await
                .map_err(refused)?;
            return Ok(Self {
                client,
                remote: None,
            });
        };
        let home = Home::open(&Home::locate()?)?;
        let daemon = Paired::open(home.path()).find(name)?;
        if !daemon.grant.includes(Grant::Control) {
            return Err(Error::Policy(format!(
                "{} granted this device {} only, and remote control needs a control grant; its \
                 owner makes one with `sluice pair --grant control`",
                daemon.name, daemon.grant
            )));
        }
        let remote = Remote::bind(&home, daemon).await.map_err(refused)?;
        let client = remote.client().await.map_err(refused)?;
        Ok(Self {
            client,
            remote: Some(remote),
        })
    }

    /// Ends the connection, and for a remote daemon closes this device's endpoint.
    pub(crate) async fn close(self) {
        drop(self.client);
        if let Some(remote) = self.remote {
            remote.close().await;
        }
    }
}
