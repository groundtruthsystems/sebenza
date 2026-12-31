//! Following the service's events for as long as somebody wants them.

use super::OpencodeClient;
use serde_json::Value;
use std::future::Future;
use std::sync::Arc;
use std::time::Instant;

/// What the event loop reports to.
pub(crate) trait EventSink: Send + Sync + 'static {
    /// Whether anything needs events now. While false, no connection is held.
    fn wanted(&self) -> bool;
    /// Connected: read the current state, because earlier events were missed.
    fn connected(&self) -> impl Future<Output = ()> + Send;
    fn event(&self, event: Value) -> impl Future<Output = ()> + Send;
    /// Called every [`super::OpencodeOptions::poll`] while connected, between events.
    fn tick(&self) -> impl Future<Output = ()> + Send {
        async {}
    }
    /// There is no connection, so nothing is known.
    fn lost(&self);
}

/// Hold one event connection while `sink` wants it, reconnecting with a rising delay.
/// `service.json` is read again for every attempt: a restarted service changes its port.
pub(crate) async fn follow<S: EventSink>(client: Arc<OpencodeClient>, sink: Arc<S>) {
    let o = &client.options;
    let mut delay = o.retry_min;
    loop {
        if !sink.wanted() {
            delay = o.retry_min;
            tokio::time::sleep(o.poll).await;
            continue;
        }
        let since = Instant::now();
        if let Ok(mut stream) = client.events().await {
            sink.connected().await;
            let mut poll = tokio::time::interval(o.poll);
            loop {
                tokio::select! {
                    event = stream.next() => match event {
                        Some(event) => sink.event(event).await,
                        None => break,
                    },
                    _ = poll.tick() => {
                        if !sink.wanted() {
                            break;
                        }
                        sink.tick().await;
                    }
                }
            }
        }
        sink.lost();
        // A stream that fails at once would otherwise reconnect without pause.
        if since.elapsed() >= o.retry_max {
            delay = o.retry_min;
        }
        tokio::time::sleep(delay).await;
        delay = (delay * 2).min(o.retry_max);
    }
}
