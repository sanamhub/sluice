//! A ticket opened for reading in place: the manifest is fetched and checked once, and then any
//! byte range of any file can be read. Only the 16 KiB blocks a read touches are fetched, each is
//! verified against the root before it is returned, and a block is fetched once for the life of the
//! [`Remote`]. A mount and the language bindings read through this; a receive does not.

use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex},
};

use iroh::endpoint::Connection;
use iroh_blobs::{
    Hash,
    protocol::{ChunkRanges, ChunkRangesExt},
};
use tokio::{
    io::{AsyncReadExt, AsyncSeekExt},
    sync::mpsc::UnboundedSender,
};

use super::{
    Event, Receiver, fetch,
    recv::{fetch_manifest, refuse_expired, relay_of},
    storage,
};
use crate::{
    Error,
    manifest::{Entry, Kind, Limits, Loc, Manifest},
    ticket::Ticket,
};

/// An open ticket whose files can be read in place.
pub struct Remote {
    receiver: Receiver,
    ticket: Ticket,
    conn: Mutex<Connection>,
    store: storage::Store,
    tmp: Option<storage::Temp>,
    manifest: Manifest,
    /// The blocks of each blob already verified into the store.
    held: Mutex<HashMap<[u8; 32], ChunkRanges>>,
    events: UnboundedSender<Event>,
}

impl std::fmt::Debug for Remote {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Remote")
            .field("entries", &self.manifest.entries().len())
            .finish_non_exhaustive()
    }
}

impl Remote {
    /// Opens `text`, a static ticket of a file or folder, and reads its manifest. The blocks it
    /// fetches go into a private temporary store under `store_root`, removed by [`Remote::close`].
    pub async fn open(
        text: &str,
        store_root: &Path,
        limits: Limits,
        events: UnboundedSender<Event>,
    ) -> Result<Arc<Self>, Error> {
        let ticket = Ticket::decode(text)?;
        refuse_expired(&ticket)?;
        let receiver = Receiver::open(relay_of(&ticket), super::Congestion::Cubic).await?;
        let opened = async {
            let tmp = storage::temp_dir(store_root)?;
            let store = storage::Store::open(&tmp.path().join("store"), storage::Collector::Off)
                .await
                .map_err(|e| {
                    Error::Storage(format!(
                        "cannot open a temporary store: {}",
                        crate::plain(&e)
                    ))
                })?;
            let conn = receiver.connect(&ticket, events.clone()).await?;
            let manifest = fetch_manifest(&conn, &ticket, &store, limits, &events).await?;
            Ok::<_, Error>((tmp, store, conn, manifest))
        }
        .await;
        let (tmp, store, conn, manifest) = match opened {
            Ok(parts) => parts,
            Err(e) => {
                let _ = receiver.shutdown().await;
                return Err(e);
            }
        };
        Ok(Arc::new(Self {
            receiver,
            ticket,
            conn: Mutex::new(conn),
            store,
            tmp: Some(tmp),
            manifest,
            held: Mutex::new(HashMap::new()),
            events,
        }))
    }

    /// Every entry the ticket lists, in manifest order. An index into this slice names an entry for
    /// [`Remote::read`].
    pub fn entries(&self) -> &[Entry] {
        self.manifest.entries()
    }

    /// Reads up to `len` bytes at `offset` of the file at `index`. A read past the end returns
    /// fewer bytes, and a read at or past the end returns none.
    pub async fn read(&self, index: usize, offset: u64, len: u64) -> Result<Vec<u8>, Error> {
        let entry = self
            .entries()
            .get(index)
            .ok_or_else(|| Error::Policy(format!("the ticket lists no entry {index}")))?;
        if entry.kind != Kind::File {
            return Err(Error::Policy(format!(
                "{} is not a file",
                crate::manifest::path::shown(entry.path.as_str())
            )));
        }
        let len = len.min(entry.size.saturating_sub(offset));
        if len == 0 {
            return Ok(Vec::new());
        }
        let (root, base) = match entry.loc {
            Loc::Blob { root } => (root, 0),
            Loc::Packed {
                pack_index, offset, ..
            } => {
                let pack = self
                    .manifest
                    .packs()
                    .get(pack_index as usize)
                    .ok_or_else(|| {
                        Error::Policy("an entry names a pack that is not listed".into())
                    })?;
                (pack.root, offset)
            }
            Loc::None => return Ok(Vec::new()),
        };
        let start = base.saturating_add(offset);
        self.ensure(root, start..start.saturating_add(len)).await?;
        let mut reader = self.store.blobs().reader(Hash::from(root));
        reader
            .seek(std::io::SeekFrom::Start(start))
            .await
            .map_err(|e| Error::Storage(format!("cannot read the store: {e}")))?;
        let mut out = Vec::with_capacity(len as usize);
        reader
            .take(len)
            .read_to_end(&mut out)
            .await
            .map_err(|e| Error::Storage(format!("cannot read the store: {e}")))?;
        if out.len() as u64 != len {
            return Err(Error::Verify(format!(
                "the store gave {} bytes where {len} were asked for",
                out.len()
            )));
        }
        Ok(out)
    }

    /// Fetches the blocks of `range` that are not yet held, reconnecting once if the connection
    /// dropped.
    async fn ensure(&self, root: [u8; 32], range: std::ops::Range<u64>) -> Result<(), Error> {
        let wanted = ChunkRanges::bytes(range);
        let missing = {
            let held = self.held.lock().unwrap_or_else(|e| e.into_inner());
            match held.get(&root) {
                Some(have) => wanted.clone() - have.clone(),
                None => wanted.clone(),
            }
        };
        if missing.is_empty() {
            return Ok(());
        }
        let conn = self.conn.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let hash = Hash::from(root);
        match fetch::fetch_range(&self.store, &conn, hash, missing.clone(), None).await {
            Ok(()) => {}
            Err(Error::Network(_)) => {
                let next = self
                    .receiver
                    .connect(&self.ticket, self.events.clone())
                    .await?;
                *self.conn.lock().unwrap_or_else(|e| e.into_inner()) = next.clone();
                fetch::fetch_range(&self.store, &next, hash, missing, None).await?;
            }
            Err(e) => return Err(e),
        }
        let mut held = self.held.lock().unwrap_or_else(|e| e.into_inner());
        let have = held.entry(root).or_default();
        *have = have.clone() | wanted;
        Ok(())
    }

    /// Closes the connection and the store and removes the temporary folder. A read still running
    /// elsewhere keeps the ticket open, and this says so.
    pub async fn close(this: Arc<Self>) -> Result<(), Error> {
        let mut this = Arc::try_unwrap(this)
            .map_err(|_| Error::Policy("the ticket is still being read".to_string()))?;
        this.close_inner().await
    }

    async fn close_inner(&mut self) -> Result<(), Error> {
        let endpoint = self.receiver.shutdown().await;
        let closed = self.store.close_in_place().await;
        if let Some(tmp) = self.tmp.take() {
            tmp.remove_now().await;
        }
        closed?;
        endpoint
    }
}
