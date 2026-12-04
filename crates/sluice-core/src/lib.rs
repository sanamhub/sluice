//! The Sluice session layer: jobs, the transfer queue, tickets, the store and the data path.

pub mod device;
pub mod engine;
mod error;
mod home;
pub mod manifest;
pub mod paired;
pub mod queue;
pub mod range;
pub mod receipt;
pub mod reclaim;
/// The ticket, from `sluice-ticket`, which has no IO so the browser build shares it.
pub use sluice_ticket as ticket;

pub use error::{Error, ErrorKind, plain};
pub use home::{Home, Identity, doctor};
