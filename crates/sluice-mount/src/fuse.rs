//! The FUSE side of a mount: kernel requests answered from the tree and the reader.

use std::{
    ffi::OsStr,
    path::Path,
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

use fuser::{
    BackgroundSession, Config, Errno, FileAttr, FileHandle, FileType, Filesystem, FopenFlags,
    Generation, INodeNo, LockOwner, MountOption, OpenFlags, ReplyAttr, ReplyData, ReplyDirectory,
    ReplyEntry, ReplyOpen, ReplyStatfs, Request,
};
use sluice_core::{Error, engine::Remote, manifest::Kind};

use crate::tree::{Node, Tree};

/// How long the kernel may cache an answer. Nothing in a mount changes, so this is long.
const TTL: Duration = Duration::from_secs(3600);

struct Mount {
    remote: Arc<Remote>,
    runtime: tokio::runtime::Handle,
    tree: Tree,
    uid: u32,
    gid: u32,
}

pub(crate) fn spawn(
    remote: Arc<Remote>,
    runtime: tokio::runtime::Handle,
    mountpoint: &Path,
) -> Result<BackgroundSession, Error> {
    let tree = Tree::new(remote.entries());
    // The files appear owned by whoever owns the mount folder, which needs no unsafe call.
    let (uid, gid) = owner_of(mountpoint)?;
    let mut config = Config::default();
    config.mount_options = vec![
        MountOption::RO,
        MountOption::FSName("sluice".to_string()),
        MountOption::Subtype("sluice".to_string()),
        MountOption::DefaultPermissions,
    ];
    let fs = Mount {
        remote,
        runtime,
        tree,
        uid,
        gid,
    };
    fuser::spawn_mount(fs, mountpoint, &config).map_err(|e| {
        Error::Policy(format!(
            "cannot mount at {}: {e}. Is FUSE installed (fuse3 on Linux, macFUSE on macOS)?",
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
        let found = name
            .to_str()
            .and_then(|name| self.tree.lookup(parent.0, name));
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
