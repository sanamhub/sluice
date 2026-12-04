//! A send or a receive running in the background on the client's runtime.

use std::{path::PathBuf, sync::Mutex, time::Duration};

use sluice_core::{
    Error,
    engine::{Event, StopEnd},
};
use tokio::{
    sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel},
    task::JoinHandle,
};

/// How a transfer ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// A send stopped serving.
    Sent(StopEnd),
    /// A receive wrote everything.
    Received {
        /// The file written, or the output folder for a tree.
        path: PathBuf,
        /// Bytes written.
        bytes: u64,
        /// Files written.
        files: u64,
    },
}

impl Outcome {
    /// The outcome as one JSON object, the form every binding hands to its language.
    pub fn json(&self) -> String {
        let value = match self {
            Self::Sent(end) => serde_json::json!({
                "outcome": "sent",
                "end": match end {
                    StopEnd::Downloaded => "downloaded",
                    StopEnd::Expired => "expired",
                    StopEnd::Interrupted => "interrupted",
                },
            }),
            Self::Received { path, bytes, files } => serde_json::json!({
                "outcome": "received",
                "path": path.display().to_string(),
                "bytes": bytes,
                "files": files,
            }),
        };
        value.to_string()
    }
}

/// A transfer in the background. Read its events with [`Transfer::next_event`], wait for its end
/// with [`Transfer::wait`], or stop it with [`Transfer::cancel`]. Dropping it cancels it.
#[derive(Debug)]
pub struct Transfer {
    ticket: Option<String>,
    events: tokio::sync::Mutex<UnboundedReceiver<Event>>,
    task: Mutex<Option<JoinHandle<Result<Outcome, Error>>>>,
    handle: tokio::runtime::Handle,
}

impl Transfer {
    pub(crate) fn spawn<F, Fut>(
        handle: &tokio::runtime::Handle,
        ticket: Option<String>,
        work: F,
    ) -> Self
    where
        F: FnOnce(UnboundedSender<Event>) -> Fut,
        Fut: std::future::Future<Output = Result<Outcome, Error>> + Send + 'static,
    {
        let (tx, rx) = unbounded_channel();
        let task = handle.spawn(work(tx));
        Self {
            ticket,
            events: tokio::sync::Mutex::new(rx),
            task: Mutex::new(Some(task)),
            handle: handle.clone(),
        }
    }

    /// The ticket of a send, `None` for a receive.
    pub fn ticket(&self) -> Option<&str> {
        self.ticket.as_deref()
    }

    /// The next event, waiting up to `timeout`. `None` is no event in that time, or a transfer
    /// that has ended and has no more.
    pub fn next_event(&self, timeout: Duration) -> Option<Event> {
        self.handle.block_on(async {
            let mut events = self.events.lock().await;
            tokio::time::timeout(timeout, events.recv())
                .await
                .ok()
                .flatten()
        })
    }

    /// The next event without blocking a thread, for a binding with its own async runtime.
    pub async fn next_event_async(&self) -> Option<Event> {
        self.events.lock().await.recv().await
    }

    /// Blocks until the transfer ends.
    pub fn wait(&self) -> Result<Outcome, Error> {
        self.handle.block_on(self.wait_async())
    }

    /// Waits for the transfer to end without blocking a thread.
    pub async fn wait_async(&self) -> Result<Outcome, Error> {
        let task = self.task.lock().unwrap_or_else(|e| e.into_inner()).take();
        let Some(task) = task else {
            return Err(Error::Policy(
                "this transfer was already waited for".to_string(),
            ));
        };
        match task.await {
            Ok(result) => result,
            Err(e) if e.is_cancelled() => Err(Error::Cancelled),
            Err(e) => Err(Error::Bug(format!("the transfer stopped: {e}"))),
        }
    }

    /// Stops the transfer. A receive keeps its partial store, so a later receive resumes it.
    pub fn cancel(&self) {
        if let Some(task) = self.task.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            task.abort();
        }
    }
}

impl Drop for Transfer {
    fn drop(&mut self) {
        self.cancel();
    }
}
