//! The two lists `sluice pair --list` and `sluice devices list` print.

use sluice_api::proto::ListDevicesRequest;
use sluice_core::paired::Paired;
use sluice_core::{Error, Home};

use super::{answered, grant_name};
use crate::output::{Format, Output};

/// The daemons this device paired with.
pub(super) fn list_paired(output: &Output) -> Result<u8, Error> {
    let home = Home::open(&Home::locate()?)?;
    let daemons = Paired::open(home.path()).list()?;
    match output.format() {
        Format::Human => {
            let mut text = String::new();
            for daemon in &daemons {
                text.push_str(&format!(
                    "{}\t{}\t{}\n",
                    daemon.name,
                    daemon.grant,
                    sluice_core::paired::hex(&daemon.endpoint_id)
                ));
            }
            output.write_stdout(&text)?;
        }
        Format::Json => {
            let daemons: Vec<_> = daemons
                .iter()
                .map(|daemon| {
                    serde_json::json!({
                        "name": daemon.name,
                        "endpoint_id": sluice_core::paired::hex(&daemon.endpoint_id),
                        "grant": daemon.grant.as_str(),
                        "paired_ms": daemon.paired_ms,
                    })
                })
                .collect();
            output.write_stdout(&format!("{}\n", serde_json::json!({ "daemons": daemons })))?;
        }
    }
    Ok(0)
}

/// The devices a running daemon has granted.
pub(super) async fn list_devices(
    client: &mut sluice_api::Client,
    output: &Output,
) -> Result<u8, Error> {
    let devices = client
        .list_devices(ListDevicesRequest {})
        .await
        .map_err(answered)?
        .into_inner()
        .devices;
    match output.format() {
        Format::Human => {
            let mut text = String::new();
            for device in &devices {
                text.push_str(&format!(
                    "{}\t{}\t{}\n",
                    device.label,
                    grant_name(device.grant),
                    device.endpoint_id
                ));
            }
            output.write_stdout(&text)?;
        }
        Format::Json => {
            let devices: Vec<_> = devices
                .iter()
                .map(|device| {
                    serde_json::json!({
                        "endpoint_id": device.endpoint_id,
                        "label": device.label,
                        "grant": grant_name(device.grant),
                        "paired_ms": device.paired_ms,
                    })
                })
                .collect();
            output.write_stdout(&format!("{}\n", serde_json::json!({ "devices": devices })))?;
        }
    }
    Ok(0)
}
