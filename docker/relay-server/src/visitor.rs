//! What one source IP may take from an open relay (ADR 0040 point 3): how many connections it
//! holds at once, and how many bytes its connections move in a window. iroh-relay's own limit is a
//! rate per client endpoint; a tab makes a new endpoint for every transfer, so a visitor is also
//! counted by the address it comes from.
//!
//! The accept loop admits a connection here before anything reads it, and a connection with a byte
//! budget is carried through [`carry`], which counts every byte in both directions and closes the
//! connection once its IP has spent the window's budget. An IP that has spent it is refused until
//! the window ends.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

/// The limits of `[visitor]`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VisitorLimits {
    /// Connections one IP holds at once.
    pub connections_per_ip: u32,
    /// Bytes one IP's connections move in a window, both directions together.
    pub bytes_per_ip: u64,
    /// How long a window lasts, from the first connection of an IP that has none counted.
    pub window: Duration,
}

/// What one IP has used.
#[derive(Debug)]
struct Visitor {
    open: u32,
    used: u64,
    since: Instant,
}

/// Every visitor the relay counts, shared by the accept loop and the connections.
#[derive(Debug)]
pub struct Visitors {
    limits: VisitorLimits,
    seen: Mutex<HashMap<IpAddr, Visitor>>,
}

/// One admitted connection. Dropping it gives the place back.
#[derive(Debug)]
pub struct Admitted {
    visitors: Arc<Visitors>,
    ip: IpAddr,
}

impl Drop for Admitted {
    fn drop(&mut self) {
        if let Some(visitor) = self.visitors.lock().get_mut(&self.ip) {
            visitor.open = visitor.open.saturating_sub(1);
        }
    }
}

impl Visitors {
    /// Visitors counted against `limits`.
    pub fn new(limits: VisitorLimits) -> Arc<Self> {
        Arc::new(Self {
            limits,
            seen: Mutex::new(HashMap::new()),
        })
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<IpAddr, Visitor>> {
        // A panic while the map was held leaves counts that are still counts.
        self.seen
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Admits a connection from `ip`, or `None` when the IP holds its connections already or has
    /// spent the window's bytes.
    pub fn admit(self: &Arc<Self>, ip: IpAddr) -> Option<Admitted> {
        let now = Instant::now();
        let mut seen = self.lock();
        // An IP with nothing open and a window that has ended is forgotten, so the map holds only
        // the visitors of the last window.
        let window = self.limits.window;
        seen.retain(|_, visitor| visitor.open > 0 || now.duration_since(visitor.since) < window);
        let visitor = seen.entry(ip).or_insert(Visitor {
            open: 0,
            used: 0,
            since: now,
        });
        if now.duration_since(visitor.since) >= window {
            visitor.used = 0;
            visitor.since = now;
        }
        if visitor.open >= self.limits.connections_per_ip
            || visitor.used >= self.limits.bytes_per_ip
        {
            return None;
        }
        visitor.open += 1;
        Some(Admitted {
            visitors: Arc::clone(self),
            ip,
        })
    }

    /// Counts `bytes` for `ip`, and says whether they are within the window's budget. Bytes over
    /// it are not carried.
    fn spend(&self, ip: IpAddr, bytes: u64) -> bool {
        let now = Instant::now();
        let mut seen = self.lock();
        let Some(visitor) = seen.get_mut(&ip) else {
            return false;
        };
        if now.duration_since(visitor.since) >= self.limits.window {
            visitor.used = 0;
            visitor.since = now;
        }
        if visitor.used.saturating_add(bytes) > self.limits.bytes_per_ip {
            visitor.used = self.limits.bytes_per_ip;
            return false;
        }
        visitor.used += bytes;
        true
    }
}

/// Carries bytes both ways between the visitor's connection and the relay's side of it until
/// either end closes, or the visitor's IP spends its budget, which closes both.
pub async fn carry<A, B>(outside: A, inside: B, admitted: &Admitted)
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    let (from_outside, to_outside) = tokio::io::split(outside);
    let (from_inside, to_inside) = tokio::io::split(inside);
    // `try_join` stops the other direction when one is over budget; a direction that ends at EOF
    // waits for the other.
    let _ = tokio::try_join!(
        pump(from_outside, to_inside, admitted),
        pump(from_inside, to_outside, admitted),
    );
}

/// One direction of [`carry`].
async fn pump<R, W>(mut from: R, mut to: W, admitted: &Admitted) -> Result<(), ()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut buffer = vec![0u8; 16 * 1024];
    loop {
        let read = from.read(&mut buffer).await.map_err(|_| ())?;
        if read == 0 {
            let _ = to.shutdown().await;
            return Ok(());
        }
        if !admitted.visitors.spend(admitted.ip, read as u64) {
            return Err(());
        }
        to.write_all(&buffer[..read]).await.map_err(|_| ())?;
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::net::{IpAddr, Ipv4Addr};
    use std::time::Duration;

    use super::{VisitorLimits, Visitors};

    const ONE: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));
    const TWO: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 2));

    fn visitors(window: Duration) -> std::sync::Arc<Visitors> {
        Visitors::new(VisitorLimits {
            connections_per_ip: 2,
            bytes_per_ip: 100,
            window,
        })
    }

    /// An IP holds at most its connections at once, gets a place back when one closes, and does
    /// not take another IP's places.
    #[test]
    fn an_ip_holds_its_connections_and_no_more() {
        let visitors = visitors(Duration::from_secs(60));
        let first = visitors.admit(ONE).unwrap();
        let _second = visitors.admit(ONE).unwrap();
        assert!(visitors.admit(ONE).is_none());
        assert!(visitors.admit(TWO).is_some());
        drop(first);
        assert!(visitors.admit(ONE).is_some());
    }

    /// Bytes over the budget are refused, and so is the IP's next connection, until the window
    /// ends.
    #[test]
    fn an_ip_that_spent_its_bytes_waits_for_the_window() {
        let visitors = visitors(Duration::from_millis(200));
        let admitted = visitors.admit(ONE).unwrap();
        assert!(visitors.spend(ONE, 60));
        assert!(!visitors.spend(ONE, 41));
        drop(admitted);
        assert!(visitors.admit(ONE).is_none());
        assert!(visitors.admit(TWO).is_some());
        std::thread::sleep(Duration::from_millis(250));
        let again = visitors.admit(ONE).unwrap();
        assert!(visitors.spend(again.ip, 100));
    }
}
