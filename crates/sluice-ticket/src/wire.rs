//! The ticket's bytes, field by field, as the table in `SPEC.md` section 4 gives them.
//!
//! Each field goes through `postcard` on its own, and the fields are laid end to end. That is the
//! encoding of one flat struct, and it keeps the body free of a tag of its own: `kind` selects it.
//! It also lets the reader check an address count before it allocates anything for it.

use std::net::SocketAddr;

use serde::{Serialize, de::DeserializeOwned};

use super::{Body, Format, Ticket, VERSION, key, refuse, relay};
use crate::Error;
use crate::Grant;

/// The shortest address: a tag byte, 4 address bytes and a one-byte port.
const SHORTEST_ADDR: usize = 6;

/// The bytes of a ticket, always in their shortest form.
pub(super) fn write(ticket: &Ticket) -> Vec<u8> {
    let mut out = Vec::with_capacity(128);
    put(&mut out, &VERSION);
    put(&mut out, &kind_byte(&ticket.body));
    put(&mut out, &ticket.endpoint_id);
    put(&mut out, &(ticket.addrs.len() as u64));
    for addr in &ticket.addrs {
        put(&mut out, addr);
    }
    put(&mut out, &ticket.relay_url);
    put(&mut out, &ticket.expiry);
    match &ticket.body {
        Body::Static { root, size, format } => {
            put(&mut out, root);
            put(&mut out, size);
            put(&mut out, &(*format as u8));
        }
        Body::Live {
            stream_id,
            sender_key,
            key_hash,
        } => {
            put(&mut out, stream_id);
            put(&mut out, sender_key);
            if let Some(key_hash) = key_hash {
                put(&mut out, key_hash);
            }
        }
        Body::Pairing { secret, grant } => {
            put(&mut out, secret);
            put(&mut out, &grant.wire());
        }
    }
    out
}

fn put<T: Serialize>(out: &mut Vec<u8>, value: &T) {
    // Postcard fails to a `Vec` only for a type whose `Serialize` returns an error, or for a
    // sequence of unknown length. These are integers, byte arrays, strings and addresses, all of
    // known size, so a failure here is a bug. Skipping the field would write a corrupt ticket
    // with no sign of it, so this stops instead.
    let bytes = postcard::to_allocvec(value).expect("postcard encodes a ticket field into a Vec");
    out.extend_from_slice(&bytes);
}

fn kind_byte(body: &Body) -> u8 {
    match body {
        Body::Static { .. } => 0,
        Body::Live { key_hash: None, .. } => 1,
        Body::Pairing { .. } => 2,
        Body::Live {
            key_hash: Some(_), ..
        } => 3,
    }
}

/// A ticket from its bytes, or the first rule it breaks. Whatever it returns would write back to
/// exactly these bytes, so a byte string has one ticket and a ticket has one byte string.
pub(super) fn read(bytes: &[u8]) -> Result<Ticket, Error> {
    // The layout can change with the version, so nothing else is read before this byte is known.
    let version = *bytes.first().ok_or_else(|| refuse("is empty"))?;
    if version != VERSION {
        return Err(refuse(&format!("version {version} is not supported")));
    }
    let mut reader = Reader { rest: bytes };
    let _version: u8 = reader.take()?;
    let kind: u8 = reader.take()?;
    if kind > 3 {
        return Err(refuse("kind is not 0, 1, 2 or 3"));
    }
    let endpoint_id = reader.take()?;
    let addrs = reader.addrs()?;
    let relay_url: Option<String> = reader.take()?;
    let expiry: Option<u64> = reader.take()?;
    let body = match kind {
        0 => reader.static_body()?,
        1 => reader.live_body(false)?,
        2 => reader.pairing_body()?,
        _ => reader.live_body(true)?,
    };
    if matches!(&body, Body::Pairing { .. }) && expiry.is_none() {
        // Rule 3: the field is required for a Pairing body, so its absence is a decoding rule and
        // not the clock's.
        return Err(refuse(
            "is a pairing ticket with no expiry, which rule 3 requires",
        ));
    }
    if !reader.rest.is_empty() {
        return Err(refuse("has bytes after the body"));
    }
    if relay_url.as_deref() == Some("") {
        return Err(refuse("has an empty relay_url, which absence already says"));
    }
    if let Some(fault) = relay_url.as_deref().and_then(|r| relay::check(r).err()) {
        return Err(refuse(fault.describe()));
    }
    let ticket = Ticket {
        endpoint_id,
        addrs,
        relay_url,
        expiry,
        body,
    };
    if write(&ticket) != bytes {
        // Postcard accepts a varint with a zero byte too many. Two spellings of one ticket would
        // be two capabilities to anyone who keeps a list of the ones it has refused.
        return Err(refuse("is not in its shortest byte form"));
    }
    key::check(&ticket.endpoint_id, &ticket.body)?;
    Ok(ticket)
}

struct Reader<'a> {
    rest: &'a [u8],
}

impl Reader<'_> {
    fn take<T: DeserializeOwned>(&mut self) -> Result<T, Error> {
        let (value, rest) = postcard::take_from_bytes(self.rest)
            .map_err(|e| refuse(&format!("is cut short or malformed: {e}")))?;
        self.rest = rest;
        Ok(value)
    }

    /// The address list. The count comes from a stranger, so it is checked against the bytes
    /// that are left before it sizes a vector.
    fn addrs(&mut self) -> Result<Vec<SocketAddr>, Error> {
        let count: u64 = self.take()?;
        if count > (self.rest.len() / SHORTEST_ADDR) as u64 {
            return Err(refuse("lists more addresses than it has bytes for"));
        }
        (0..count).map(|_| self.take()).collect()
    }

    fn static_body(&mut self) -> Result<Body, Error> {
        let root = self.take()?;
        let size = self.take()?;
        let format = match self.take::<u8>()? {
            0 => Format::Raw,
            1 => Format::HashSequence,
            _ => return Err(refuse("format is not 0 or 1")),
        };
        Ok(Body::Static { root, size, format })
    }

    /// A Live body, with the hash of the composite key for `kind` 3.
    fn live_body(&mut self, hybrid: bool) -> Result<Body, Error> {
        let stream_id = self.take()?;
        let sender_key = self.take()?;
        let key_hash = if hybrid { Some(self.take()?) } else { None };
        Ok(Body::Live {
            stream_id,
            sender_key,
            key_hash,
        })
    }

    fn pairing_body(&mut self) -> Result<Body, Error> {
        let secret = self.take()?;
        let grant =
            Grant::from_wire(self.take::<u8>()?).ok_or_else(|| refuse("grant is not 0 or 1"))?;
        Ok(Body::Pairing { secret, grant })
    }
}
