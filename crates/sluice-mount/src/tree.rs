//! The folder tree a mount shows, built once from a ticket's manifest. Inode 1 is the root, and every
//! other node is numbered in manifest order. A folder the manifest only implies, by listing a path
//! under it, is made here, so every path the manifest names can be walked to.

use std::collections::BTreeMap;

use sluice_core::manifest::{Entry, Kind};

/// The inode of the mount's root.
pub const ROOT: u64 = 1;

/// One file, folder or link in the mount.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Node {
    /// The inode number.
    pub ino: u64,
    /// The parent folder's inode; the root is its own parent.
    pub parent: u64,
    /// File, folder or link.
    pub kind: Kind,
    /// Bytes, zero for a folder or a link.
    pub size: u64,
    /// Modification time in UTC milliseconds.
    pub mtime_ms: u64,
    /// Permission bits, `0` when the sender recorded none.
    pub mode: u32,
    /// The manifest entry this node reads, `None` for the root and implied folders.
    pub entry: Option<usize>,
    /// Where a link points.
    pub link: Option<String>,
    /// A folder's children by name.
    pub children: BTreeMap<String, u64>,
}

/// Every node of a mount, indexed by inode.
#[derive(Clone, Debug)]
pub struct Tree {
    nodes: Vec<Node>,
}

impl Tree {
    /// Builds the tree of `entries`. Entries are trusted to have passed the manifest's checks, so a
    /// path never escapes the root and never names a file twice.
    pub fn new(entries: &[Entry]) -> Self {
        let mut tree = Self {
            nodes: vec![Node {
                ino: ROOT,
                parent: ROOT,
                kind: Kind::Dir,
                size: 0,
                mtime_ms: 0,
                mode: 0o755,
                entry: None,
                link: None,
                children: BTreeMap::new(),
            }],
        };
        for (index, entry) in entries.iter().enumerate() {
            let names: Vec<&str> = entry.path.as_str().split('/').collect();
            let Some((last, folders)) = names.split_last() else {
                continue;
            };
            let mut parent = ROOT;
            for name in folders {
                parent = tree.child_or_folder(parent, name, entry.mtime_ms);
            }
            let ino = match tree.node(parent).and_then(|p| p.children.get(*last)) {
                Some(&ino) => ino,
                None => tree.push(parent, last, Kind::Dir, 0),
            };
            let node = &mut tree.nodes[(ino - 1) as usize];
            node.kind = entry.kind;
            node.size = entry.size;
            node.mtime_ms = entry.mtime_ms;
            node.mode = entry.mode;
            node.entry = Some(index);
            node.link = entry.link_target.as_ref().map(|l| l.as_str().to_string());
        }
        // The root has no entry of its own; it shows the newest time in the transfer.
        tree.nodes[0].mtime_ms = entries.iter().map(|e| e.mtime_ms).max().unwrap_or(0);
        tree
    }

    fn child_or_folder(&mut self, parent: u64, name: &str, mtime_ms: u64) -> u64 {
        if let Some(&ino) = self.node(parent).and_then(|p| p.children.get(name)) {
            return ino;
        }
        self.push(parent, name, Kind::Dir, mtime_ms)
    }

    fn push(&mut self, parent: u64, name: &str, kind: Kind, mtime_ms: u64) -> u64 {
        let ino = self.nodes.len() as u64 + 1;
        self.nodes.push(Node {
            ino,
            parent,
            kind,
            size: 0,
            mtime_ms,
            mode: 0o755,
            entry: None,
            link: None,
            children: BTreeMap::new(),
        });
        self.nodes[(parent - 1) as usize]
            .children
            .insert(name.to_string(), ino);
        ino
    }

    /// The node with inode `ino`.
    pub fn node(&self, ino: u64) -> Option<&Node> {
        ino.checked_sub(1).and_then(|i| self.nodes.get(i as usize))
    }

    /// The child of folder `parent` called `name`.
    pub fn lookup(&self, parent: u64, name: &str) -> Option<&Node> {
        self.node(parent)
            .and_then(|p| p.children.get(name))
            .and_then(|&ino| self.node(ino))
    }

    /// The child of folder `parent` whose name equals `name` ignoring case, for a volume that tells
    /// macOS it ignores case. When several children match, the first by name is taken.
    pub fn lookup_ignoring_case(&self, parent: u64, name: &str) -> Option<&Node> {
        let wanted = name.to_lowercase();
        self.node(parent)?
            .children
            .iter()
            .find(|(child, _)| child.to_lowercase() == wanted)
            .and_then(|(_, &ino)| self.node(ino))
    }

    /// Two paths in one folder whose names differ only in case, if there are any, for a volume that
    /// cannot show both.
    pub fn case_clash(&self) -> Option<(String, String)> {
        let mut folders = vec![(ROOT, String::new())];
        while let Some((ino, prefix)) = folders.pop() {
            let node = self.node(ino)?;
            let mut seen: BTreeMap<String, &str> = BTreeMap::new();
            for (name, &child) in &node.children {
                if let Some(first) = seen.insert(name.to_lowercase(), name) {
                    return Some((format!("{prefix}{first}"), format!("{prefix}{name}")));
                }
                if self.node(child).is_some_and(|c| c.kind == Kind::Dir) {
                    folders.push((child, format!("{prefix}{name}/")));
                }
            }
        }
        None
    }

    /// How many nodes the tree has, the root included.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Whether the tree is only its root.
    pub fn is_empty(&self) -> bool {
        self.nodes.len() == 1
    }

    /// The sum of every file's size, for the volume's reported size.
    pub fn bytes(&self) -> u64 {
        self.nodes
            .iter()
            .filter(|n| n.kind == Kind::File)
            .map(|n| n.size)
            .sum()
    }
}
