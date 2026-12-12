//! The session layer: endpoints, the provider's access policy, the `sluice/1` greeting and the
//! events a transfer reports. Commands start a runtime; this module only provides futures.

mod alpns;
mod conn;
mod delta;
mod endpoint;
mod events;
mod expiry;
mod fetch;
mod hello;
mod inspect;
mod live;
mod net;
mod object;
mod paired;
mod policy;
mod rate;
mod receipts;
mod recv;
mod recv_range;
mod recv_stdout;
mod remote;
mod select;
mod send;
mod storage;

use std::time::{SystemTime, UNIX_EPOCH};

pub use alpns::{ALPN_BLOBS, ALPN_CONTROL, ALPN_DELIVER, ALPN_PAIR, ALPN_REGISTERED};
pub use delta::{DeltaReport, parse_request as parse_delta_request};
pub use endpoint::{Congestion, N0_WARNING, RelayModeChoice};
pub use events::{Event, PathKind, emit, watch_path};
pub use expiry::{DEFAULT_SECONDS, deadline, parse as parse_expiry};
pub use hello::{
    ALPN, CAP_DELTA, CAP_LIVE, CAP_MANIFEST_V1, CAP_PACKS, CAP_RECEIPTS, CAP_ZSTD, CAPABILITIES,
    Hello, MAX_FRAME_BYTES, PROTO_VERSION, SluiceProtocol, decode as decode_hello,
    encode as encode_hello, greet,
};
pub use inspect::{Offered, OfferedEntry, Offering, inspect, inspect_with};
pub use live::{
    CLOSE_AFTER, LiveLog, LiveSend, prepare_live, prepare_live_with_rate, receive_live,
};
pub use net::{NetworkReport, report as network_report};
#[cfg(windows)]
pub use object::reparse_tag;
pub use object::{
    Facts, ObjectId, Pins, facts, is_link, is_name_surrogate_tag, open_file, open_folder, volume_of,
};
pub use paired::{
    Attached, ControlCloser, ControlDialer, ControlStream, DEFAULT_INBOX_QUOTA, Delivery,
    InboxFolder, Listener, MAX_CONTROL_CONNECTIONS, PairOutcome, PairTicket, deliver_to, redeem,
};
pub use policy::access_modes;
pub use rate::Rate;
pub use receipts::parse_request;
pub use recv::{ReceiptTarget, ReceiveOptions, Received, receive, receive_checked, top_level_rule};
pub use recv_range::receive_range;
pub use recv_stdout::receive_stdout;
pub use remote::Remote;
pub use select::Selection;
pub(crate) use send::Scratch;
#[cfg(test)]
pub(super) use send::prepare_stdin_from as prepare_send_stdin_from;
pub use send::{
    Keep, Outgoing, PathRoot, StopEnd, default_expiry, prepare as prepare_send,
    prepare_paths as prepare_send_paths, prepare_paths_confined as prepare_send_paths_confined,
    prepare_paths_with_rate as prepare_send_paths_with_rate, prepare_stdin as prepare_send_stdin,
    prepare_stdin_with_rate as prepare_send_stdin_with_rate,
    prepare_with_rate as prepare_send_with_rate, root_of_path,
};
pub use storage::sweep_temporary_store;
pub use storage::wait_for_removals;

mod provider;
mod receiver;

pub use provider::{Provider, ServeEnd, Stop};
pub use receiver::Receiver;

/// The QUIC application close code a receiver closes its content connection with once every file
/// has been verified and installed. A one-download sender that sees it stops serving at once,
/// because this is the only claim about the receiver's disk a sender can check: the byte count
/// says what left this machine, not what arrived. SPEC section 3 defines it.
pub const COMPLETE_CLOSE: u32 = 0x534c_0001;

/// The QUIC application close code a side uses when it refuses a connection by rule. A connection
/// whose handshake did not settle on `X25519MLKEM768` is closed with it before any request is
/// served or sent, so a peer learns that the refusal is policy and not a network fault. SPEC
/// section 3 defines it.
pub const POLICY_CLOSE: u32 = 0x534c_0002;

/// The one wall clock a compare reads: UTC milliseconds since the Unix epoch. A ticket's boundary
/// and a sender's deadline are the same instant, so they are read the same way.
pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

#[cfg(test)]
mod tests;
