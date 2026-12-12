//! The idle limit of a remote control connection: one with no call in flight for
//! [`IDLE_LIMIT`] is closed, so a device that connected and went quiet gives its place back.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::{Duration, Instant};

use http_body_util::BodyExt;
use sluice_core::engine::ControlCloser;
use tonic::body::Body;
use tonic::codegen::http;
use tonic::server::NamedService;
use tower::Service;

use super::Peer;

/// How long a control connection may have no call in flight before it is closed.
pub(crate) const IDLE_LIMIT: Duration = Duration::from_secs(5 * 60);

/// How often a connection's idle time is looked at.
const IDLE_CHECK: Duration = Duration::from_secs(15);

/// The calls one connection has in flight, and when the last one ended.
pub(crate) struct Activity {
    in_flight: AtomicUsize,
    since: Mutex<Instant>,
}

impl Activity {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            in_flight: AtomicUsize::new(0),
            since: Mutex::new(Instant::now()),
        })
    }

    /// Counts one call until the returned value drops.
    fn begin(self: &Arc<Self>) -> Call {
        self.in_flight.fetch_add(1, Ordering::SeqCst);
        Call(Arc::clone(self))
    }

    /// Whether no call has been in flight for `limit`.
    pub(crate) fn idle_for(&self, limit: Duration) -> bool {
        self.in_flight.load(Ordering::SeqCst) == 0 && self.since().elapsed() >= limit
    }

    fn since(&self) -> std::sync::MutexGuard<'_, Instant> {
        self.since.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// One call in flight. It ends when the answer's body has been sent or dropped, which for a watch
/// is when the watch ends.
struct Call(Arc<Activity>);

impl Drop for Call {
    fn drop(&mut self) {
        *self.0.since() = Instant::now();
        self.0.in_flight.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Closes the connection once it has been idle for [`IDLE_LIMIT`]. The task ends with the
/// connection: when nothing but this task holds the activity any more.
pub(crate) fn watch(activity: Arc<Activity>, closer: ControlCloser) {
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(IDLE_CHECK).await;
            if Arc::strong_count(&activity) == 1 {
                return;
            }
            if activity.idle_for(IDLE_LIMIT) {
                closer.close(b"idle");
                return;
            }
        }
    });
}

/// The control service with each call counted against its connection.
#[derive(Clone)]
pub(crate) struct Counted<S>(pub(crate) S);

impl<S: NamedService> NamedService for Counted<S> {
    const NAME: &'static str = S::NAME;
}

impl<S, B> Service<http::Request<Body>> for Counted<S>
where
    S: Service<http::Request<Body>, Response = http::Response<B>>,
    S::Future: Send + 'static,
    B: tonic::codegen::Body<Data = tonic::codegen::Bytes> + Send + 'static,
    B::Error: Into<tonic::codegen::StdError>,
{
    type Response = http::Response<Body>;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.0.poll_ready(cx)
    }

    fn call(&mut self, request: http::Request<Body>) -> Self::Future {
        let call = request
            .extensions()
            .get::<Peer>()
            .map(|peer| peer.activity.begin());
        let answer = self.0.call(request);
        Box::pin(async move {
            let response = answer.await?;
            Ok(match call {
                // The body holds the call, so a streamed answer counts until it ends.
                Some(call) => response.map(|body| {
                    Body::new(body.map_frame(move |frame| {
                        let _held = &call;
                        frame
                    }))
                }),
                None => response.map(Body::new),
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connection_is_idle_only_with_no_call_in_flight() {
        let activity = Activity::new();
        assert!(activity.idle_for(Duration::ZERO));
        let call = activity.begin();
        assert!(!activity.idle_for(Duration::ZERO), "a call is in flight");
        drop(call);
        assert!(activity.idle_for(Duration::ZERO));
        assert!(!activity.idle_for(IDLE_LIMIT), "the call just ended");
    }
}
