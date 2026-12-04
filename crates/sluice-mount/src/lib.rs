//! A Sluice ticket mounted read-only as a folder. Listing the folder reads only the manifest; reading
//! a file fetches the 16 KiB blocks the read touches, verifies each against the ticket's root, and
//! keeps it for the rest of the mount, so a program can open a 50 GB archive and read its index
//! without the rest of it crossing the network.
//!
//! The mount runs on FUSE on Linux and on the Cloud Files API on Windows, where the files are
//! placeholders that Windows fills as they are read and keeps until the mount stops. macOS (FSKit
//! or macFUSE) is planned.

pub mod tree;

#[cfg(windows)]
mod cloud;
#[cfg(target_os = "linux")]
mod fuse;

use std::path::Path;

use sluice_core::{Error, engine, manifest::Limits};

/// Mounts `ticket` at `mountpoint` and serves it until `stop` resolves, then unmounts and removes
/// the blocks it fetched. The folder must exist and be empty. Must be called from inside a tokio
/// multi-thread runtime.
pub async fn mount(
    ticket: &str,
    mountpoint: &Path,
    store_root: &Path,
    stop: impl std::future::Future<Output = ()>,
) -> Result<(), Error> {
    let (events, _) = tokio::sync::mpsc::unbounded_channel();
    let remote = engine::Remote::open(ticket, store_root, Limits::default(), events).await?;
    let served = serve(&remote, mountpoint, stop).await;
    let closed = engine::Remote::close(remote).await;
    served?;
    closed
}

#[cfg(target_os = "linux")]
async fn serve(
    remote: &std::sync::Arc<engine::Remote>,
    mountpoint: &Path,
    stop: impl std::future::Future<Output = ()>,
) -> Result<(), Error> {
    let session = fuse::spawn(
        remote.clone(),
        tokio::runtime::Handle::current(),
        mountpoint,
    )?;
    stop.await;
    // Dropping the session unmounts the folder and joins the thread that served it, which holds
    // the last other reference to the reader.
    tokio::task::spawn_blocking(move || drop(session))
        .await
        .map_err(|e| Error::Bug(format!("the mount did not stop: {e}")))
}

#[cfg(windows)]
async fn serve(
    remote: &std::sync::Arc<engine::Remote>,
    mountpoint: &Path,
    stop: impl std::future::Future<Output = ()>,
) -> Result<(), Error> {
    let remote = remote.clone();
    let runtime = tokio::runtime::Handle::current();
    let mountpoint = mountpoint.to_path_buf();
    let mounted = tokio::task::spawn_blocking(move || cloud::spawn(remote, runtime, &mountpoint))
        .await
        .map_err(|e| Error::Bug(format!("the mount did not start: {e}")))??;
    stop.await;
    // Disconnecting waits for callbacks in flight, which block on this runtime, so it runs off it.
    tokio::task::spawn_blocking(move || mounted.stop())
        .await
        .map_err(|e| Error::Bug(format!("the mount did not stop: {e}")))?
}

#[cfg(not(any(target_os = "linux", windows)))]
async fn serve(
    _remote: &std::sync::Arc<engine::Remote>,
    _mountpoint: &Path,
    _stop: impl std::future::Future<Output = ()>,
) -> Result<(), Error> {
    Err(Error::Policy(
        "mount runs on Linux and Windows today; the macOS mount is planned. \
         `sluice recv --range` reads part of a file on every system"
            .to_string(),
    ))
}

#[cfg(test)]
mod tests;
