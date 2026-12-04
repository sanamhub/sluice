//! `sluice mount <ticket> <dir>`: a ticket shown as a read-only folder until Ctrl+C. Reading a file
//! fetches and verifies only the blocks the read touches.

use std::path::PathBuf;

use clap::Args;
use sluice_core::{Error, Home};

use crate::{output::Output, recv::ticket_text};

#[derive(Args)]
pub struct MountArgs {
    /// The ticket to mount, or `-` to read it from standard input
    #[arg(value_name = "TICKET")]
    pub ticket: String,
    /// An empty folder to show the ticket's files in
    #[arg(value_name = "DIR")]
    pub dir: PathBuf,
}

pub fn run(args: &MountArgs, output: &Output) -> Result<u8, Error> {
    let text = ticket_text(&args.ticket)?;
    let dir = std::path::absolute(&args.dir)
        .map_err(|e| Error::Policy(format!("cannot resolve {}: {e}", args.dir.display())))?;
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| Error::Storage(format!("cannot start the mount runtime: {e}")))?;
    runtime.block_on(async {
        let store_root = Home::temporary_store()?;
        output.write_stderr(&format!(
            "mounting at {}; press Ctrl+C to unmount\n",
            dir.display()
        ));
        sluice_mount::mount(&text, &dir, &store_root, async {
            let _ = tokio::signal::ctrl_c().await;
        })
        .await
    })?;
    Ok(0)
}
