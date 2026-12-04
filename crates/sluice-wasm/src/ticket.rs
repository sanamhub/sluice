//! A ticket read in the tab: the parts a fetch needs, from the text a person pastes or a link's
//! fragment, with the same decoder and the same rules as the native build (`sluice-ticket`).

use sluice_ticket::{Body, Format, Ticket};
use wasm_bindgen::prelude::*;

use crate::{Bad, to_js};

/// What a tab needs from a ticket to fetch it.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Parts {
    pub sender: String,
    pub relay: Option<String>,
    pub root: String,
    pub size: u64,
    /// `blob` for one blob, `collection` for a hash sequence: a manifest and its files.
    pub layout: &'static str,
    pub expires_ms: Option<u64>,
}

fn hex(bytes: &[u8; 32]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// The parts of a ticket for content. A live stream and a pairing ticket are refused: a tab follows
/// no stream yet, and holds no grant (ADR 0040 point 2).
pub(crate) fn parts(text: &str) -> Result<Parts, Bad> {
    let ticket = Ticket::decode(text.trim()).map_err(|e| Bad(e.to_string()))?;
    let Body::Static { root, size, format } = ticket.body() else {
        return Err(Bad(
            "this ticket is not for a file or a folder, and a tab receives only those".to_string(),
        ));
    };
    if ticket.is_expired(now_ms()) {
        return Err(Bad("this ticket has expired".to_string()));
    }
    Ok(Parts {
        sender: hex(ticket.endpoint_id()),
        relay: ticket.relay_url().map(str::to_string),
        root: hex(root),
        size: *size,
        layout: match format {
            Format::Raw => "blob",
            Format::HashSequence => "collection",
        },
        expires_ms: ticket.expiry_ms(),
    })
}

#[cfg(target_arch = "wasm32")]
fn now_ms() -> u64 {
    js_sys::Date::now() as u64
}

#[cfg(not(target_arch = "wasm32"))]
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64)
}

/// Reads a ticket's text, or a link with the ticket after `#`, into
/// `{ sender, relay, root, size, layout, expires_ms }` for [`crate::fetch_blob_to`]. A ticket is a
/// secret, and so are these parts: the page keeps them in memory only.
///
/// # Errors
///
/// A ticket the rules of `SPEC.md` section 4 refuse, an expired one, and one that is not for
/// content. No message quotes the ticket.
#[wasm_bindgen]
pub fn read_ticket(text: &str) -> Result<JsValue, JsValue> {
    let text = text.rsplit_once('#').map_or(text, |(_, after)| after);
    let parts = parts(text).map_err(to_js)?;
    let object = js_sys::Object::new();
    let set = |key: &str, value: JsValue| {
        let _ = js_sys::Reflect::set(&object, &JsValue::from_str(key), &value);
    };
    set("sender", parts.sender.into());
    set(
        "relay",
        parts.relay.map_or(JsValue::UNDEFINED, JsValue::from),
    );
    set("root", parts.root.into());
    set("size", JsValue::from_f64(parts.size as f64));
    set("layout", parts.layout.into());
    set(
        "expires_ms",
        parts
            .expires_ms
            .map_or(JsValue::UNDEFINED, |ms| JsValue::from_f64(ms as f64)),
    );
    Ok(object.into())
}

#[cfg(test)]
mod tests {
    use sluice_ticket::{Body, Format, Ticket};

    use super::parts;

    fn ticket(expiry: Option<u64>) -> String {
        // A canonical Ed25519 key, so the ticket passes the key rule.
        let id = ed25519_id();
        Ticket::new(
            id,
            vec![],
            Some("https://relay.example/".to_string()),
            expiry,
            Body::Static {
                root: [7; 32],
                size: 1234,
                format: Format::HashSequence,
            },
        )
        .unwrap()
        .encode()
    }

    fn ed25519_id() -> [u8; 32] {
        // The Ed25519 base point, a valid key of large order.
        let mut id = [0x66u8; 32];
        id[0] = 0x58;
        id
    }

    #[test]
    fn a_ticket_gives_the_parts_a_fetch_needs() {
        let got = parts(&ticket(None)).unwrap();
        assert_eq!(got.root, "07".repeat(32));
        assert_eq!(got.size, 1234);
        assert_eq!(got.relay.as_deref(), Some("https://relay.example/"));
        assert_eq!(got.layout, "collection");
    }

    #[test]
    fn an_expired_ticket_and_text_that_is_not_one_are_refused() {
        assert!(parts(&ticket(Some(1))).is_err());
        let refused = parts("sluice1notaticket").unwrap_err().to_string();
        assert!(!refused.contains("notaticket"), "{refused}");
    }
}
