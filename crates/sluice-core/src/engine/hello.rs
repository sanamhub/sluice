//! ALPN `sluice/1` and its `Hello`, as `SPEC.md` section 3 states it. Static content has its own
//! ALPN and connection, so this handler never carries a blob.

use iroh::{
    endpoint::{Connection, RecvStream, SendStream, VarInt},
    protocol::{AcceptError, ProtocolHandler},
};
use tokio::io::AsyncWriteExt;

/// The ALPN of every protocol in `SPEC.md` other than static content.
pub const ALPN: &[u8] = b"sluice/1";

/// The only `proto_version` this release speaks.
pub const PROTO_VERSION: u16 = 1;

/// A live stream is understood, bit 0.
pub const CAP_LIVE: u64 = 1 << 0;
/// Delta hints are understood, bit 1.
pub const CAP_DELTA: u64 = 1 << 1;
/// Small-file packs are understood, bit 2.
pub const CAP_PACKS: u64 = 1 << 2;
/// Manifests of version 1 are understood, bit 3.
pub const CAP_MANIFEST_V1: u64 = 1 << 3;
/// Receipts are understood, bit 4.
pub const CAP_RECEIPTS: u64 = 1 << 4;
/// zstd content encoding is understood, bit 5.
pub const CAP_ZSTD: u64 = 1 << 5;
/// Receipts of version 2, signed with the hybrid Ed25519 and ML-DSA-65 signature, are understood,
/// bit 6. Set beside `RECEIPTS`.
pub const CAP_HYBRID_RECEIPTS: u64 = 1 << 6;

/// The capabilities this release offers. A capability is usable only when both sides set it.
pub const CAPABILITIES: u64 = CAP_LIVE | CAP_PACKS | CAP_MANIFEST_V1;
/// The largest frame this side accepts. The sender must not exceed it.
pub const MAX_FRAME_BYTES: u32 = 16 << 20;

/// The first record on a `sluice/1` control stream.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Hello {
    /// The protocol version, 1 here.
    pub proto_version: u16,
    /// The capability bitset.
    pub capabilities: u64,
    /// The receiver's frame limit in bytes.
    pub max_frame_bytes: u32,
}

impl Hello {
    /// This release's greeting.
    pub const fn ours() -> Self {
        Self {
            proto_version: PROTO_VERSION,
            capabilities: CAPABILITIES,
            max_frame_bytes: MAX_FRAME_BYTES,
        }
    }

    /// This release's greeting with `capability` set as well.
    pub const fn with(self, capability: u64) -> Self {
        Self {
            capabilities: self.capabilities | capability,
            ..self
        }
    }

    /// Whether both sides offered `capability`.
    pub fn both(&self, other: &Self, capability: u64) -> bool {
        self.capabilities & other.capabilities & capability != 0
    }
}

/// The greeting's bytes: the three shortest postcard varints, with nothing before or after them.
pub fn encode(hello: Hello) -> Vec<u8> {
    let mut out = Vec::with_capacity(10);
    for value in [
        u64::from(hello.proto_version),
        hello.capabilities,
        u64::from(hello.max_frame_bytes),
    ] {
        out.extend_from_slice(&varint_bytes(value));
    }
    out
}

/// The shortest LEB128 spelling of one value, which is what a stream carries before a record.
pub(super) fn varint_bytes(mut value: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(10);
    loop {
        let low = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(low);
            return out;
        }
        out.push(low | 0x80);
    }
}

/// Reads the greeting from its bytes and refuses another protocol version, a frame limit of zero,
/// trailing bytes, a varint longer than needed and a varint that overflows.
pub fn decode(bytes: &[u8]) -> Result<Hello, std::io::Error> {
    let bad = |why: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, why.to_string());
    let mut at = 0;
    let version = take_varint(bytes, &mut at).ok_or_else(|| bad("Hello ends early"))?;
    let capabilities = take_varint(bytes, &mut at).ok_or_else(|| bad("Hello ends early"))?;
    let limit = take_varint(bytes, &mut at).ok_or_else(|| bad("Hello ends early"))?;
    if at != bytes.len() {
        return Err(bad("bytes follow the Hello"));
    }
    let proto_version = u16::try_from(version).map_err(|_| bad("proto_version overflows"))?;
    if proto_version != PROTO_VERSION {
        return Err(bad("proto_version is not 1"));
    }
    let max_frame_bytes = u32::try_from(limit).map_err(|_| bad("frame limit overflows"))?;
    if max_frame_bytes == 0 {
        return Err(bad("frame limit is zero"));
    }
    Ok(Hello {
        proto_version,
        capabilities,
        max_frame_bytes,
    })
}

/// Writes the greeting and leaves the stream open for the records that follow it.
pub async fn write_hello(send: &mut SendStream, hello: Hello) -> std::io::Result<()> {
    send.write_all(&encode(hello)).await?;
    send.flush().await
}

/// Reads one greeting one varint at a time, because the three fields say where it ends without a
/// length prefix. A stream that ends before the third varint is an error.
pub async fn read_hello(recv: &mut RecvStream) -> Result<Hello, std::io::Error> {
    let version = read_stream_varint(recv).await?;
    let capabilities = read_stream_varint(recv).await?;
    let limit = read_stream_varint(recv).await?;
    let bad = |why: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, why.to_string());
    let proto_version = u16::try_from(version).map_err(|_| bad("proto_version overflows"))?;
    if proto_version != PROTO_VERSION {
        return Err(bad("proto_version is not 1"));
    }
    let max_frame_bytes = u32::try_from(limit).map_err(|_| bad("frame limit overflows"))?;
    if max_frame_bytes == 0 {
        return Err(bad("frame limit is zero"));
    }
    Ok(Hello {
        proto_version,
        capabilities,
        max_frame_bytes,
    })
}

pub(super) async fn read_stream_varint(recv: &mut RecvStream) -> Result<u64, std::io::Error> {
    let bad = |why: &str| std::io::Error::new(std::io::ErrorKind::InvalidData, why.to_string());
    let mut value = 0u64;
    for count in 1..=10u32 {
        let mut byte = [0u8; 1];
        // The transport error is kept whole rather than as its message: a peer that closed the
        // connection chose a reason, and the reason sits below the read error in the chain.
        recv.read_exact(&mut byte)
            .await
            .map_err(std::io::Error::other)?;
        let bits = u64::from(byte[0] & 0x7f);
        if count == 10 && bits > 1 {
            return Err(bad("a Hello varint is longer than u64"));
        }
        value |= bits << (7 * (count - 1));
        if byte[0] & 0x80 == 0 {
            // The shortest spelling of a value is the only one an encoder may write, and the only
            // one this reads: a longer spelling would give one greeting two byte strings.
            if count > 1 && bits == 0 {
                return Err(bad("a Hello varint is longer than needed"));
            }
            return Ok(value);
        }
    }
    Err(bad("a Hello varint is longer than u64"))
}

fn take_one(bytes: &[u8], at: &mut usize) -> Result<u8, ()> {
    let byte = *bytes.get(*at).ok_or(())?;
    *at += 1;
    Ok(byte)
}

pub(super) fn take_varint(bytes: &[u8], at: &mut usize) -> Option<u64> {
    let mut value = 0u64;
    for count in 1..=10u32 {
        let byte = take_one(bytes, at).ok()?;
        let bits = u64::from(byte & 0x7f);
        if count == 10 && bits > 1 {
            return None;
        }
        value |= bits << (7 * (count - 1));
        if byte & 0x80 == 0 {
            if count > 1 && bits == 0 {
                return None;
            }
            return Some(value);
        }
    }
    None
}
/// The dialer's half of the greeting. It writes `Hello` before it reads the answer, because
/// `open_bi` is lazy: the listener is not told of the stream until the dialer writes to it. A
/// dialer that read first would wait on a stream the listener has not seen.
pub async fn greet(conn: &Connection) -> std::io::Result<Hello> {
    let (mut send, mut recv) = conn.open_bi().await.map_err(std::io::Error::other)?;
    write_hello(&mut send, Hello::ours()).await?;
    let theirs = read_hello(&mut recv).await?;
    send.finish()?;
    Ok(theirs)
}

/// The dialer's half of the greeting, with both streams still open. A live transfer reads the
/// records the listener writes after the greeting on the same stream, so the caller keeps both.
pub async fn greet_stream(conn: &Connection) -> std::io::Result<(Hello, SendStream, RecvStream)> {
    greet_stream_with(conn, Hello::ours()).await
}

/// [`greet_stream`] with the greeting the dialer writes, for a caller that offers a capability the
/// listener does not set by default.
pub async fn greet_stream_with(
    conn: &Connection,
    ours: Hello,
) -> std::io::Result<(Hello, SendStream, RecvStream)> {
    let (mut send, mut recv) = conn.open_bi().await.map_err(std::io::Error::other)?;
    write_hello(&mut send, ours).await?;
    let theirs = read_hello(&mut recv).await?;
    Ok((theirs, send, recv))
}

/// The close code for a `sluice/1` stream that names another protocol version.
const CLOSE_VERSION: u32 = 1;
/// The close code for a live request to a listener that serves no live stream.
const CLOSE_NO_LIVE: u32 = 2;

/// The `sluice/1` listener. It reads the dialer's greeting, rejects another protocol version,
/// answers with its own, and then writes the records of its live stream when there is one, or the
/// receipt a request asks for.
#[derive(Clone, Debug, Default)]
pub struct SluiceProtocol {
    live: Option<std::sync::Arc<super::live::LiveLog>>,
    receipts: Option<std::sync::Arc<super::receipts::Receipts>>,
    delta: Option<std::sync::Arc<super::delta::Delta>>,
}

impl SluiceProtocol {
    /// A listener that answers a receipt request from an endpoint its policy admitted, and serves
    /// the records of `log` when there is one.
    pub(crate) fn serving(
        live: Option<std::sync::Arc<super::live::LiveLog>>,
        receipts: std::sync::Arc<super::receipts::Receipts>,
        delta: Option<std::sync::Arc<super::delta::Delta>>,
    ) -> Self {
        Self {
            live,
            receipts: Some(receipts),
            delta,
        }
    }
}

impl ProtocolHandler for SluiceProtocol {
    async fn accept(&self, conn: Connection) -> Result<(), AcceptError> {
        let (mut send, mut recv) = conn.accept_bi().await?;
        let theirs = match read_hello(&mut recv).await {
            Ok(hello) => hello,
            Err(cause) => {
                // SPEC section 3 asks for a clear reason, which a generic accept error does not
                // carry to the peer.
                conn.close(
                    VarInt::from_u32(CLOSE_VERSION),
                    cause.to_string().as_bytes(),
                );
                return Err(AcceptError::from_err(cause));
            }
        };
        let mut ours = match &self.receipts {
            Some(receipts) if receipts.enabled() => {
                Hello::ours().with(CAP_RECEIPTS | CAP_HYBRID_RECEIPTS)
            }
            _ => Hello::ours(),
        };
        if self.delta.as_ref().is_some_and(|delta| delta.offering()) {
            ours = ours.with(CAP_DELTA);
        }
        write_hello(&mut send, ours)
            .await
            .map_err(AcceptError::from_err)?;
        if let Some(log) = &self.live {
            if !theirs.both(&Hello::ours(), CAP_LIVE) {
                conn.close(
                    VarInt::from_u32(CLOSE_NO_LIVE),
                    b"the dialer does not offer live content",
                );
                return Ok(());
            }
            // The records are the only thing this stream carries; a failure means the dialer
            // left, and the connection close below is the whole answer.
            let _ = log.write_to(&mut send).await;
        } else if let Some(delta) = &self.delta
            && delta.offering()
            && ours.both(&theirs, CAP_DELTA)
        {
            // One root and one list, and a refusal is nothing written: the stream is finished
            // inside, and the connection close is the whole refusal.
            let _ = delta.serve(&conn, theirs, &mut recv, send).await;
            let _ = conn.closed().await;
            return Ok(());
        } else if let Some(receipts) = &self.receipts
            && ours.both(&theirs, CAP_RECEIPTS)
        {
            // One request and one record, and a refused request is answered with nothing: the
            // stream is finished inside, and the connection close is the whole refusal.
            let hybrid = ours.both(&theirs, CAP_HYBRID_RECEIPTS);
            let _ = super::receipts::serve_request(receipts, &conn, &mut recv, send, hybrid).await;
            let _ = conn.closed().await;
            return Ok(());
        }
        send.finish()?;
        // Returning from `accept` closes the connection, which can discard what was written
        // before the dialer reads it. The handler owns the connection until the dialer is done.
        let _ = conn.closed().await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{CAP_LIVE, CAP_ZSTD, Hello, decode, encode};

    #[test]
    fn greeting_round_trips() {
        let hello = Hello::ours();
        assert_eq!(decode(&encode(hello)).unwrap(), hello);
    }

    #[test]
    fn a_capability_needs_both_sides() {
        let ours = Hello::ours();
        let other = Hello {
            capabilities: CAP_LIVE | CAP_ZSTD,
            ..ours
        };
        assert!(ours.both(&other, CAP_LIVE));
        assert!(!ours.both(&other, CAP_ZSTD));
    }

    #[test]
    fn an_unshortest_varint_and_one_past_64_bits_are_refused() {
        let whole = super::encode(Hello::ours());
        // The version 1 written in three bytes instead of one.
        let mut padded = vec![0x81, 0x80, 0x00];
        padded.extend_from_slice(&whole[1..]);
        assert!(decode(&padded).is_err());
        // A ten-byte varint whose tenth byte carries a bit past 64.
        let mut over = vec![0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x02];
        over.extend_from_slice(&whole[1..]);
        assert!(decode(&over).is_err());
    }
    #[test]
    fn another_version_and_trailing_bytes_are_refused() {
        let mut bytes = encode(Hello::ours());
        bytes[0] = 2;
        assert!(decode(&bytes).is_err());
        let mut bytes = encode(Hello::ours());
        bytes.push(0);
        assert!(decode(&bytes).is_err());
    }
}
