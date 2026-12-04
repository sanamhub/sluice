//! The mount on Windows, as a Cloud Files sync root: the folder File Explorer shows OneDrive's files
//! in. Every file and folder is made at mount time as a placeholder that holds its size and time
//! and none of its bytes. A read of a range Windows does not hold yet asks [`Provider::fetch_data`],
//! which fetches the 16 KiB blocks under it through [`Remote::read`], verified as everywhere else,
//! and hands them to Windows, which keeps them in the placeholder. Stopping the mount disconnects,
//! removes the registration and deletes what the mount made, so the folder is empty again.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cloud_filter::error::{CResult, CloudErrorKind};
use cloud_filter::filter::{Request, SyncFilter, info, ticket};
use cloud_filter::metadata::Metadata;
use cloud_filter::placeholder_create_info::PlaceholderCreateInfo;
use cloud_filter::root::{
    Connection, HydrationType, PopulationType, SecurityId, Session, SyncRootId, SyncRootIdBuilder,
    SyncRootInfo,
};
use cloud_filter::utility::{FileTime, WriteAt};
use sluice_core::{Error, engine::Remote, manifest::Kind};

use crate::tree::{ROOT, Tree};

/// Windows moves bytes into a placeholder in whole 4 KiB pages, except for the last one of a file.
const PAGE: u64 = 4096;

/// The most bytes one fetch hands to Windows at a time, so progress shows and memory stays small.
const PIECE: u64 = 4 << 20;

/// `FILE_ATTRIBUTE_READONLY`: the mount is read-only, and Explorer shows it.
const READONLY: u32 = 0x1;

/// A running mount. [`Mounted::stop`] undoes everything [`spawn`] did.
pub(crate) struct Mounted {
    connection: Option<Connection<Provider>>,
    id: SyncRootId,
    root: PathBuf,
    made: Vec<String>,
}

/// Registers `mountpoint` as a sync root, makes a placeholder for every entry and connects the
/// provider that fills them.
pub(crate) fn spawn(
    remote: Arc<Remote>,
    runtime: tokio::runtime::Handle,
    mountpoint: &Path,
) -> Result<Mounted, Error> {
    let refused =
        |what: String| Error::Policy(format!("cannot mount at {}: {what}", mountpoint.display()));
    if !cloud_filter::root::is_supported().unwrap_or(false) {
        return Err(refused(
            "this Windows has no Cloud Files support; it needs Windows 10 1709 or later".into(),
        ));
    }
    let root = std::path::absolute(mountpoint).map_err(|e| refused(e.to_string()))?;
    let tree = Tree::new(remote.entries());
    let id = sync_root_id(&root)?;
    // A mount that did not stop cleanly leaves its registration behind; it names this folder only.
    if id.is_registered().unwrap_or(false) {
        let _ = id.unregister();
    }
    let info = SyncRootInfo::default()
        .with_display_name("Sluice")
        .with_icon("%SystemRoot%\\system32\\imageres.dll,-1043")
        .with_version(env!("CARGO_PKG_VERSION"))
        .with_population_type(PopulationType::Full)
        .with_hydration_type(HydrationType::Partial)
        .with_allow_pinning(false)
        .with_path(&root)
        .map_err(|e| refused(e.to_string()))?;
    id.register(info).map_err(|e| refused(e.to_string()))?;

    let mut mounted = Mounted {
        connection: None,
        id,
        root: root.clone(),
        made: Vec::new(),
    };
    // Connected first, so no placeholder is ever there without a provider to fill it: a read in
    // between would fail with "the cloud file provider is not running".
    let placeholders = Tree::new(remote.entries());
    let provider = Provider {
        remote,
        runtime,
        tree,
    };
    match Session::new().connect(&root, provider) {
        Ok(connection) => mounted.connection = Some(connection),
        Err(error) => {
            let _ = mounted.undo();
            return Err(refused(error.to_string()));
        }
    }
    if let Err(error) = make_placeholders(&placeholders, ROOT, &root, &mut mounted.made) {
        let _ = mounted.undo();
        return Err(refused(error));
    }
    Ok(mounted)
}

impl Mounted {
    /// Disconnects, removes the registration and deletes the entries the mount made.
    pub(crate) fn stop(mut self) -> Result<(), Error> {
        self.undo()
    }

    fn undo(&mut self) -> Result<(), Error> {
        drop(self.connection.take());
        let unregistered = self.id.unregister();
        let mut failed = None;
        for name in self.made.drain(..) {
            let path = self.root.join(&name);
            let removed = match path.is_dir() {
                true => std::fs::remove_dir_all(&path),
                false => std::fs::remove_file(&path),
            };
            if let Err(error) = removed
                && error.kind() != std::io::ErrorKind::NotFound
            {
                failed.get_or_insert(format!("cannot remove {}: {error}", path.display()));
            }
        }
        if let Err(error) = unregistered {
            failed.get_or_insert(format!("cannot remove the sync root: {error}"));
        }
        match failed {
            Some(message) => Err(Error::Policy(message)),
            None => Ok(()),
        }
    }
}

/// One registration per user and folder, so two mounts in two folders do not meet.
fn sync_root_id(root: &Path) -> Result<SyncRootId, Error> {
    let user = SecurityId::current_user()
        .map_err(|e| Error::Policy(format!("cannot read the current user's id: {e}")))?;
    let folder = blake3::hash(root.as_os_str().as_encoded_bytes()).to_hex();
    Ok(SyncRootIdBuilder::new("Sluice")
        .user_security_id(user)
        .account_name(&folder[..16])
        .build())
}

/// Makes a placeholder for each child of `ino` under `dir`, depth first. A link is left out: making
/// one on Windows needs a privilege most accounts do not have. The names made directly under the
/// mount's root are recorded in `made`, so [`Mounted::stop`] deletes those and nothing else.
fn make_placeholders(
    tree: &Tree,
    ino: u64,
    dir: &Path,
    made: &mut Vec<String>,
) -> Result<(), String> {
    let node = tree
        .node(ino)
        .ok_or("the manifest has a folder with no node")?;
    for (name, child) in &node.children {
        let child = tree
            .node(*child)
            .ok_or("the manifest has an entry with no node")?;
        let written = FileTime::from_unix_time_millis(i64::try_from(child.mtime_ms).unwrap_or(0))
            .unwrap_or(FileTime::NT_TIME_EPOCH);
        let metadata = match child.kind {
            Kind::File => Metadata::file()
                .size(child.size)
                .written(written)
                .created(written)
                .attributes(READONLY),
            Kind::Dir => Metadata::directory().written(written).created(written),
            Kind::Symlink => continue,
        };
        let placeholder = PlaceholderCreateInfo::new(name)
            .metadata(metadata)
            .blob(child.ino.to_le_bytes().to_vec())
            .mark_in_sync();
        // A folder gets every child here, so Windows never asks for its listing.
        let placeholder = match child.kind {
            Kind::Dir => placeholder.has_no_children(),
            _ => placeholder,
        };
        placeholder
            .create(dir)
            .map_err(|e| format!("cannot make {name}: {e}"))?;
        if ino == ROOT {
            made.push(name.clone());
        }
        if child.kind == Kind::Dir {
            make_placeholders(tree, child.ino, &dir.join(name), made)?;
        }
    }
    Ok(())
}

/// Fills placeholders with the bytes Windows asks for.
struct Provider {
    remote: Arc<Remote>,
    runtime: tokio::runtime::Handle,
    tree: Tree,
}

impl SyncFilter for Provider {
    fn fetch_data(
        &self,
        request: Request,
        ticket: ticket::FetchData,
        info: info::FetchData,
    ) -> CResult<()> {
        let ino = <[u8; 8]>::try_from(request.file_blob())
            .map(u64::from_le_bytes)
            .map_err(|_| CloudErrorKind::InvalidRequest)?;
        let node = self.tree.node(ino).ok_or(CloudErrorKind::InvalidRequest)?;
        let index = node.entry.ok_or(CloudErrorKind::InvalidRequest)?;
        let wanted = info.required_file_range();
        let start = wanted.start / PAGE * PAGE;
        let end = wanted
            .end
            .div_ceil(PAGE)
            .saturating_mul(PAGE)
            .min(node.size);
        let mut at = start;
        while at < end {
            let len = (end - at).min(PIECE);
            let bytes = self
                .runtime
                .block_on(self.remote.read(index, at, len))
                .map_err(|_| CloudErrorKind::NetworkUnavailable)?;
            if bytes.is_empty() {
                return Err(CloudErrorKind::Unsuccessful);
            }
            ticket
                .write_at(&bytes, at)
                .map_err(|_| CloudErrorKind::Unsuccessful)?;
            at += bytes.len() as u64;
            let _ = ticket.report_progress(end - start, at - start);
        }
        Ok(())
    }
}
