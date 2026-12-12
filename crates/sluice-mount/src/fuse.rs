//! The FUSE side of a mount: kernel requests answered from the tree and the reader. Linux mounts
//! through fuser's own code and `fusermount3`; macOS mounts through macFUSE's libfuse, opened when
//! the mount starts (see `macfuse`), and fuser serves the descriptor it returns. Everything after
//! the mount is the same code on both.

use std::{
    ffi::OsStr,
    path::Path,
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use fuser::{
    BackgroundSession, Config, Errno, FileAttr, FileHandle, FileType, Filesystem, FopenFlags,
    Generation, INodeNo, LockOwner, OpenFlags, ReplyAttr, ReplyData, ReplyDirectory, ReplyEntry,
    ReplyOpen, ReplyStatfs, ReplyXattr, Request,
};
use sluice_core::{Error, engine::Remote, manifest::Kind};

use crate::tree::{Node, Tree};

/// How long the kernel may cache an answer. Nothing in a mount changes, so this is long.
const TTL: Duration = Duration::from_secs(3600);

/// How long stopping waits for the thread that served the mount, which may be inside a read that
/// waits on the network. Past this the thread is left to end on its own.
const STOP_WAIT: Duration = Duration::from_secs(10);

struct Mount {
    remote: Arc<Remote>,
    runtime: tokio::runtime::Handle,
    tree: Tree,
    uid: u32,
    gid: u32,
}

/// A running mount. [`Mounted::stop`] unmounts it and waits for the thread that served it.
pub(crate) struct Mounted {
    session: BackgroundSession,
    #[cfg(target_os = "macos")]
    mountpoint: std::path::PathBuf,
}

pub(crate) fn spawn(
    remote: Arc<Remote>,
    runtime: tokio::runtime::Handle,
    mountpoint: &Path,
) -> Result<Mounted, Error> {
    let tree = Tree::new(remote.entries());
    // A volume that ignores case cannot show two names that differ only in case.
    #[cfg(target_os = "macos")]
    if let Some((one, other)) = tree.case_clash() {
        return Err(Error::Policy(format!(
            "cannot mount on macOS: {one} and {other} differ only in case, and the volume ignores \
             case. `sluice recv` writes both on a case-sensitive volume"
        )));
    }
    // The files appear owned by whoever owns the mount folder, which needs no unsafe call.
    let (uid, gid) = owner_of(mountpoint)?;
    let fs = Mount {
        remote,
        runtime,
        tree,
        uid,
        gid,
    };
    start(fs, mountpoint)
}

#[cfg(target_os = "linux")]
fn start(fs: Mount, mountpoint: &Path) -> Result<Mounted, Error> {
    use fuser::MountOption;
    let mut config = Config::default();
    config.mount_options = vec![
        MountOption::RO,
        MountOption::FSName("sluice".to_string()),
        MountOption::Subtype("sluice".to_string()),
        MountOption::DefaultPermissions,
    ];
    let session = fuser::spawn_mount(fs, mountpoint, &config).map_err(|e| {
        Error::Policy(format!(
            "cannot mount at {}: {e}. Is FUSE installed (the fuse3 package)?",
            mountpoint.display()
        ))
    })?;
    Ok(Mounted { session })
}

#[cfg(target_os = "macos")]
fn start(fs: Mount, mountpoint: &Path) -> Result<Mounted, Error> {
    let fd = crate::macfuse::mount(mountpoint, &macos_options(mountpoint))?;
    // `from_fd` reads the kernel's INIT request and answers it, so the folder is already mounted
    // when it fails, and is unmounted again.
    let session = fuser::Session::from_fd(fs, fd, fuser::SessionACL::Owner, Config::default())
        .and_then(fuser::Session::spawn)
        .map_err(|e| {
            let _ = unmount(mountpoint);
            Error::Policy(format!("cannot mount at {}: {e}", mountpoint.display()))
        })?;
    Ok(Mounted {
        session,
        mountpoint: mountpoint.to_path_buf(),
    })
}

impl Mounted {
    #[cfg(target_os = "linux")]
    pub(crate) fn stop(self) -> Result<(), Error> {
        // Dropping the session unmounts the folder and joins the thread that served it, which
        // holds the last other reference to the reader. fuser gives up on a connection that is
        // still alive 5 s after the unmount; the wait bounds a read still in flight.
        let session = self.session;
        within(STOP_WAIT, move || {
            drop(session);
            Ok(())
        })
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn stop(self) -> Result<(), Error> {
        // fuser does not unmount a session it did not mount, so it is unmounted here, and dropping
        // such a session leaves its thread running rather than waiting for it. Once the folder is
        // unmounted the kernel ends the connection and the thread returns.
        unmount(&self.mountpoint)?;
        let session = self.session;
        within(STOP_WAIT, move || session.join())
    }
}

/// Runs `work` on a thread of its own and waits for it at most `limit`.
fn within(
    limit: Duration,
    work: impl FnOnce() -> std::io::Result<()> + Send + 'static,
) -> Result<(), Error> {
    let (done, finished) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(work());
    });
    match finished.recv_timeout(limit) {
        Ok(Ok(())) => Ok(()),
        Ok(Err(e)) => Err(Error::Bug(format!("the mount did not stop cleanly: {e}"))),
        Err(_) => Err(Error::Storage(format!(
            "the folder is unmounted, but a read in flight did not end within {} s",
            limit.as_secs()
        ))),
    }
}

/// The options macFUSE mounts with, the same as Linux's where macFUSE has them: read-only, with the
/// kernel checking permissions (`default_permissions`). The volume is named after its folder, and
/// `noappledouble` and `noapplexattr` stop Finder from looking for `._` files and Apple extended
/// attributes, which a read-only mount could never hold.
#[cfg(any(test, target_os = "macos"))]
pub(crate) fn macos_options(mountpoint: &Path) -> Vec<String> {
    vec![
        "ro".to_string(),
        "fsname=sluice".to_string(),
        "default_permissions".to_string(),
        format!("volname={}", volume_name(mountpoint)),
        "noappledouble".to_string(),
        "noapplexattr".to_string(),
    ]
}

/// The folder's name as Finder's volume name. macFUSE's option parser cannot escape a comma or a
/// backslash, so the name keeps ASCII letters and digits, space, `-`, `_` and `.`, and every other
/// character becomes `_`.
#[cfg(any(test, target_os = "macos"))]
fn volume_name(mountpoint: &Path) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.');
    let name: String = mountpoint
        .file_name()
        .map(|n| {
            n.to_string_lossy()
                .chars()
                .map(|c| if safe(c) { c } else { '_' })
                .collect()
        })
        .unwrap_or_default();
    if name.is_empty() {
        "sluice".to_string()
    } else {
        name
    }
}

/// Unmounts a macFUSE folder this user mounted, forcing it when a program still has a file open
/// in it: stopping is what the user asked for, and nothing in the mount can be lost.
#[cfg(target_os = "macos")]
fn unmount(mountpoint: &Path) -> Result<(), Error> {
    use nix::errno::Errno;
    use nix::mount::{MntFlags, unmount};
    unmount(mountpoint, MntFlags::empty())
        .or_else(|e| match e {
            Errno::EBUSY => unmount(mountpoint, MntFlags::MNT_FORCE),
            other => Err(other),
        })
        // Not a mount any more, or no folder at all: someone else unmounted it, which is the goal.
        .or_else(|e| match e {
            Errno::EINVAL | Errno::ENOENT => Ok(()),
            other => Err(other),
        })
        .map_err(|e| {
            Error::Policy(format!(
                "cannot unmount {}: {e}; run `diskutil unmount force {}`",
                mountpoint.display(),
                mountpoint.display()
            ))
        })
}

fn owner_of(path: &Path) -> Result<(u32, u32), Error> {
    use std::os::unix::fs::MetadataExt;
    let meta = std::fs::metadata(path)
        .map_err(|e| Error::Policy(format!("cannot use {} as a mount: {e}", path.display())))?;
    if !meta.is_dir() {
        return Err(Error::Policy(format!("{} is not a folder", path.display())));
    }
    Ok((meta.uid(), meta.gid()))
}

impl Mount {
    fn attr(&self, node: &Node) -> FileAttr {
        let mtime = UNIX_EPOCH + Duration::from_millis(node.mtime_ms);
        let (kind, perm) = match node.kind {
            Kind::Dir => (FileType::Directory, 0o555),
            Kind::Symlink => (FileType::Symlink, 0o777),
            Kind::File => {
                // Read-only: the sender's execute bits stay, the write bits never apply.
                let exec = if node.mode & 0o111 != 0 { 0o111 } else { 0 };
                (FileType::RegularFile, 0o444 | exec)
            }
        };
        FileAttr {
            ino: INodeNo(node.ino),
            size: node.size,
            blocks: node.size.div_ceil(512),
            atime: mtime,
            mtime,
            ctime: mtime,
            crtime: mtime,
            kind,
            perm,
            nlink: if node.kind == Kind::Dir { 2 } else { 1 },
            uid: self.uid,
            gid: self.gid,
            rdev: 0,
            blksize: 16 * 1024,
            flags: 0,
        }
    }
}

fn file_type(kind: Kind) -> FileType {
    match kind {
        Kind::Dir => FileType::Directory,
        Kind::Symlink => FileType::Symlink,
        Kind::File => FileType::RegularFile,
    }
}

impl Filesystem for Mount {
    fn lookup(&self, _req: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEntry) {
        let found = name.to_str().and_then(|name| {
            // On macOS fuser asks for a volume that ignores case (`FUSE_CASE_INSENSITIVE`, in the
            // flags its INIT reply requests), so there a name that differs only in case finds the
            // entry. An exact match always wins, and the mount refuses names that clash.
            self.tree.lookup(parent.0, name).or_else(|| {
                if cfg!(target_os = "macos") {
                    self.tree.lookup_ignoring_case(parent.0, name)
                } else {
                    None
                }
            })
        });
        match found {
            Some(node) => reply.entry(&TTL, &self.attr(node), Generation(0)),
            None => reply.error(Errno::ENOENT),
        }
    }

    fn getattr(&self, _req: &Request, ino: INodeNo, _fh: Option<FileHandle>, reply: ReplyAttr) {
        match self.tree.node(ino.0) {
            Some(node) => reply.attr(&TTL, &self.attr(node)),
            None => reply.error(Errno::ENOENT),
        }
    }

    fn readlink(&self, _req: &Request, ino: INodeNo, reply: ReplyData) {
        match self.tree.node(ino.0).and_then(|n| n.link.as_deref()) {
            Some(target) => reply.data(target.as_bytes()),
            None => reply.error(Errno::EINVAL),
        }
    }

    fn open(
        &self,
        _req: &Request,
        ino: INodeNo,
        _flags: OpenFlags,
        _kill_suid_gid: bool,
        reply: ReplyOpen,
    ) {
        match self.tree.node(ino.0) {
            Some(node) if node.kind == Kind::Dir => reply.error(Errno::EISDIR),
            // The content never changes, so the kernel may keep what it read across opens.
            Some(_) => reply.opened(FileHandle(0), FopenFlags::FOPEN_KEEP_CACHE),
            None => reply.error(Errno::ENOENT),
        }
    }

    fn read(
        &self,
        _req: &Request,
        ino: INodeNo,
        _fh: FileHandle,
        offset: u64,
        size: u32,
        _flags: OpenFlags,
        _lock_owner: Option<LockOwner>,
        reply: ReplyData,
    ) {
        let Some(index) = self.tree.node(ino.0).and_then(|n| n.entry) else {
            reply.error(Errno::ENOENT);
            return;
        };
        let read = self
            .runtime
            .block_on(self.remote.read(index, offset, u64::from(size)));
        match read {
            Ok(bytes) => reply.data(&bytes),
            Err(_) => reply.error(Errno::EIO),
        }
    }

    fn readdir(
        &self,
        _req: &Request,
        ino: INodeNo,
        _fh: FileHandle,
        offset: u64,
        mut reply: ReplyDirectory,
    ) {
        let Some(node) = self.tree.node(ino.0) else {
            reply.error(Errno::ENOENT);
            return;
        };
        if node.kind != Kind::Dir {
            reply.error(Errno::ENOTDIR);
            return;
        }
        let fixed = [
            (node.ino, FileType::Directory, ".".to_string()),
            (node.parent, FileType::Directory, "..".to_string()),
        ];
        let children = node.children.iter().filter_map(|(name, &child)| {
            self.tree
                .node(child)
                .map(|c| (child, file_type(c.kind), name.clone()))
        });
        for (i, (child, kind, name)) in fixed
            .into_iter()
            .chain(children)
            .enumerate()
            .skip(offset as usize)
        {
            if reply.add(INodeNo(child), i as u64 + 1, kind, name) {
                break;
            }
        }
        reply.ok();
    }

    // A manifest carries no extended attributes, so every file has none. Answering here, rather than
    // leaving fuser's "not implemented", keeps `ls -l@`, `xattr` and Finder from reading the mount as
    // broken. Writing one is refused by the kernel, because the mount is read-only.
    fn getxattr(
        &self,
        _req: &Request,
        _ino: INodeNo,
        _name: &OsStr,
        _size: u32,
        reply: ReplyXattr,
    ) {
        #[cfg(target_os = "macos")]
        reply.error(Errno::ENOATTR);
        #[cfg(target_os = "linux")]
        reply.error(Errno::ENODATA);
    }

    fn listxattr(&self, _req: &Request, _ino: INodeNo, size: u32, reply: ReplyXattr) {
        if size == 0 {
            reply.size(0);
        } else {
            reply.data(&[]);
        }
    }

    fn statfs(&self, _req: &Request, _ino: INodeNo, reply: ReplyStatfs) {
        let blocks = self.tree.bytes().div_ceil(16 * 1024);
        reply.statfs(
            blocks,
            0,
            0,
            self.tree.len() as u64,
            0,
            16 * 1024,
            255,
            16 * 1024,
        );
    }
}
