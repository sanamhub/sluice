//! The transfers the window lists: what each one is, how far it has got and the one action it has
//! now. Nothing here touches the window or the engine, so the tests drive it with plain events.

use std::path::PathBuf;
use std::time::Instant;

use sluice_core::engine::{Event, PathKind, StopEnd};

use crate::format::size;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Waiting,
    Moving,
    Done,
    Failed,
    Cancelled,
}

impl Phase {
    fn name(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Moving => "moving",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
        }
    }
}

/// How a transfer ended, as the engine reports it.
#[derive(Clone, Debug)]
pub enum End {
    Received(PathBuf),
    Sent(StopEnd),
    Failed { cancelled: bool, message: String },
}

/// What a failed receive needs to start again: a receive resumes from what it already holds.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Retry {
    pub ticket: String,
    pub out: Option<PathBuf>,
    pub name: String,
    pub size: u64,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub id: u64,
    pub sending: bool,
    pub name: String,
    pub bytes: u64,
    pub total: u64,
    pub phase: Phase,
    pub route: Option<PathKind>,
    pub note: String,
    /// Where a finished receive landed, for Show in folder.
    pub path: Option<PathBuf>,
    pub retry: Option<Retry>,
    started: Instant,
    /// When the first byte moved, for the rate.
    moving_since: Option<Instant>,
    seconds: f64,
}

impl Row {
    /// How full the row is, 0 to 1.
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    pub fn level(&self) -> f32 {
        if self.phase == Phase::Done {
            return 1.0;
        }
        if self.total == 0 {
            return 0.0;
        }
        (self.bytes as f64 / self.total as f64).clamp(0.0, 1.0) as f32
    }

    /// The line under the name.
    pub fn status(&self) -> String {
        if self.phase == Phase::Done && !self.sending {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let seconds = self.seconds.round().max(1.0) as u64;
            return format!("{}, {} in {seconds} s", self.note, size(self.total));
        }
        if self.phase == Phase::Moving && self.total > 0 {
            let mut parts = vec![format!("{} of {}", size(self.bytes), size(self.total))];
            if let Some(rate) = self.rate() {
                parts.push(format!("{}/s", size(rate)));
            }
            match self.route {
                Some(PathKind::Direct) => parts.push("direct connection".to_string()),
                Some(PathKind::Relayed) => parts.push("through a relay".to_string()),
                None => {}
            }
            return parts.join(", ");
        }
        self.note.clone()
    }

    /// Bytes a second since the first byte moved, once a second has passed.
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    fn rate(&self) -> Option<u64> {
        let elapsed = self.moving_since?.elapsed().as_secs_f64();
        (elapsed >= 1.0 && self.bytes > 0).then(|| (self.bytes as f64 / elapsed) as u64)
    }

    pub fn phase_name(&self) -> &'static str {
        self.phase.name()
    }

    pub fn can_stop(&self) -> bool {
        matches!(self.phase, Phase::Waiting | Phase::Moving)
    }

    pub fn can_reveal(&self) -> bool {
        self.phase == Phase::Done && self.path.is_some()
    }

    pub fn can_retry(&self) -> bool {
        self.phase == Phase::Failed && self.retry.is_some()
    }
}

/// Every row, newest first, and the last sentence for a screen reader.
#[derive(Default)]
pub struct Rows {
    pub rows: Vec<Row>,
    /// A transfer's start and end, never its progress.
    pub spoken: String,
}

impl Rows {
    /// Adds a row at the top.
    pub fn track(&mut self, id: u64, sending: bool, name: &str, total: u64, note: Option<String>) {
        let note = note.unwrap_or_else(|| {
            if sending {
                "Waiting for the receiver to connect".to_string()
            } else {
                "Connecting to the sender".to_string()
            }
        });
        self.rows.insert(
            0,
            Row {
                id,
                sending,
                name: name.to_string(),
                bytes: 0,
                total,
                phase: if sending {
                    Phase::Waiting
                } else {
                    Phase::Moving
                },
                route: None,
                note,
                path: None,
                retry: None,
                started: Instant::now(),
                moving_since: None,
                seconds: 0.0,
            },
        );
    }

    pub fn find(&self, id: u64) -> Option<&Row> {
        self.rows.iter().find(|row| row.id == id)
    }

    fn find_mut(&mut self, id: u64) -> Option<&mut Row> {
        self.rows.iter_mut().find(|row| row.id == id)
    }

    pub fn index(&self, id: u64) -> Option<usize> {
        self.rows.iter().position(|row| row.id == id)
    }

    /// Lets a failed receive start again.
    pub fn set_retry(&mut self, id: u64, retry: Retry) {
        if let Some(row) = self.find_mut(id) {
            row.retry = Some(retry);
        }
    }

    /// Applies one engine event. Returns whether the row changed.
    pub fn apply(&mut self, id: u64, event: &Event) -> bool {
        let Some(row) = self.find_mut(id) else {
            return false;
        };
        row.seconds = row.started.elapsed().as_secs_f64();
        match event {
            Event::Started { name, bytes, .. } => {
                if let Some(name) = name {
                    row.name.clone_from(name);
                }
                if *bytes > 0 {
                    row.total = *bytes;
                }
            }
            Event::Planned { bytes, .. } if *bytes > 0 => row.total = *bytes,
            Event::Connected { path, .. } | Event::PathChanged { path, .. } => {
                row.route = Some(*path);
                if !row.sending {
                    row.note = "Receiving".to_string();
                }
            }
            Event::ReceiverStarted { .. } => {
                row.phase = Phase::Moving;
                row.note = "Sending".to_string();
            }
            Event::Progress { bytes, total } => {
                row.phase = Phase::Moving;
                row.moving_since.get_or_insert_with(Instant::now);
                row.bytes = *bytes;
                if *total > 0 {
                    row.total = *total;
                }
            }
            Event::Retrying { seconds, .. } => {
                row.note = format!("The connection dropped; trying again in {seconds} s");
            }
            Event::Warning { message } => row.note.clone_from(message),
            Event::Done { bytes, .. } => {
                row.bytes = if row.total > 0 { row.total } else { *bytes };
            }
            _ => return false,
        }
        true
    }

    /// Ends a row once, and says so.
    pub fn end(&mut self, id: u64, end: End) {
        let Some(row) = self.find_mut(id) else {
            return;
        };
        let (phase, note) = match end {
            End::Received(path) => {
                row.path = Some(path);
                (Phase::Done, "Received and verified".to_string())
            }
            End::Sent(StopEnd::Expired) => (Phase::Done, "The ticket expired".to_string()),
            End::Sent(_) => (Phase::Done, "Sent".to_string()),
            End::Failed {
                cancelled: true, ..
            } => (Phase::Cancelled, "Stopped".to_string()),
            End::Failed { message, .. } => (Phase::Failed, message),
        };
        if row.phase == phase {
            return;
        }
        row.phase = phase;
        row.seconds = row.started.elapsed().as_secs_f64();
        if phase == Phase::Done && row.total > 0 {
            row.bytes = row.total;
        }
        row.note = note;
        let verb = if row.sending { "Sending" } else { "Receiving" };
        self.spoken = format!("{verb} {}: {}", row.name, row.note);
    }

    /// Puts the row `new` where the row `old` was: a retry takes its failed attempt's place.
    pub fn replace(&mut self, old: u64, new: u64) {
        let (Some(at), Some(fresh)) = (self.index(old), self.index(new)) else {
            return;
        };
        let moved = self.rows.remove(fresh);
        let at = if fresh < at { at - 1 } else { at };
        self.rows[at] = moved;
    }

    /// Says a start once.
    pub fn say_started(&mut self, id: u64) {
        if let Some(row) = self.find(id) {
            let verb = if row.sending { "Sending" } else { "Receiving" };
            self.spoken = format!("{verb} {}: started", row.name);
        }
    }
}

#[cfg(test)]
#[path = "rows_tests.rs"]
mod tests;
