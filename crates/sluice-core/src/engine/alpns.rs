//! Every ALPN `SPEC.md` section 3 names, in the order a listener registers them, and whether this
//! build serves each one. iroh passes the registered names to the endpoint in registration order,
//! and a connection that offers several takes the first one the listener registered and the dialer
//! offered, so this order is the negotiation rule. The `alpn/` vectors check it.

use super::ALPN;

/// Static content, owned by `iroh-blobs`, whose release pins the number.
pub const ALPN_BLOBS: &[u8] = iroh_blobs::ALPN;

/// Pairing a device with a daemon. ADR 0039, `SPEC.md` section 11.2. A daemon whose home has an
/// identity key serves it.
pub const ALPN_PAIR: &[u8] = b"/sluice/pair/1";

/// A paired device hands the daemon a ticket. ADR 0039, `SPEC.md` section 11.3. A daemon serves it
/// only when it was started with an inbox.
pub const ALPN_DELIVER: &[u8] = b"/sluice/deliver/1";

/// Remote control of a daemon. ADR 0039, `SPEC.md` section 11.4. A daemon serves it while a
/// device holds a `control` grant.
pub const ALPN_CONTROL: &[u8] = b"/sluice/control/1";

/// Every ALPN of `SPEC.md` section 3, in registration order, and whether this build serves it.
/// Every one is served; a daemon offers delivery when it has an inbox and control while a device
/// holds a `control` grant, and a connection that offers only a name the daemon does not offer is
/// closed at the handshake.
pub const ALPN_REGISTERED: [(&[u8], bool); 5] = [
    (ALPN_BLOBS, true),
    (ALPN, true),
    (ALPN_PAIR, true),
    (ALPN_DELIVER, true),
    (ALPN_CONTROL, true),
];
