//! ABS-8: MSP venue hooks — exactly four, nothing else structural.
//!
//! A venue adapter implements [`VenueHooks`] and nothing else structural:
//! reconnect, heartbeat, resync, ordering, dedup and backpressure live in
//! middleware (ABS-7), written once. If a fifth hook seems necessary,
//! that is a middleware / `trading.yaml` gap to report, not a venue invention.
//!
//! Hook order in the lifecycle middleware drives: `connect` -> `auth` ->
//! `subscribe` (per logical stream), with `snapshot` invoked by middleware on
//! resync (gap / reconnect / stale / snapshot-first) to fetch a consistent
//! snapshot for that stream and hand it to middleware through the adapter's own
//! channel. Conversion venue-type -> Guilder logical type is thin adapter
//! glue inside these hooks.

use std::future::Future;

/// The four MSP hooks a venue adapter implements.
///
/// All hooks take `&mut self`: middleware serialises lifecycle transitions, so an
/// adapter never needs interior mutability just to satisfy this trait.
/// Returned futures are `Send` so middleware may drive them on a multi-threaded
/// runtime. Implementors write plain `async fn`s.
pub trait VenueHooks: Send + Sync {
    /// Venue config (BSP): endpoints, environment, budgets, modes.
    /// One config source of truth per venue; secrets/endpoints come from
    /// env, never hardcoded. Missing/invalid required config is a boot
    /// failure in `connect`, never a synthesized default.
    type Config: Send + Sync;

    /// Venue error type, surfaced to middleware unmodified.
    type Error: Send + Sync;

    /// Open transport(s): TLS and endpoint selection from `config`.
    fn connect(
        &mut self,
        config: &Self::Config,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;

    /// Sign/authenticate REST and WS, including listen-key/token refresh
    /// hand-off to middleware timers.
    fn auth(&mut self) -> impl Future<Output = Result<(), Self::Error>> + Send;

    /// Map one logical stream request to venue topic(s)/channel(s),
    /// within the venue subscription budget from config.
    fn subscribe(
        &mut self,
        stream: &str,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;

    /// Fetch a consistent snapshot for `stream` for middleware resync/warmup.
    /// The snapshot itself is handed to middleware through the adapter's channel;
    /// this hook only reports success/failure of the fetch.
    fn snapshot(
        &mut self,
        stream: &str,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Minimal adapter proving the trait is implementable with exactly the
    /// four hooks and that middleware can drive them in lifecycle order.
    #[derive(Default)]
    struct StubVenue {
        calls: Vec<String>,
    }

    impl VenueHooks for StubVenue {
        type Config = String;
        type Error = String;

        async fn connect(&mut self, config: &Self::Config) -> Result<(), Self::Error> {
            if config.is_empty() {
                return Err("missing config: boot fail".to_string());
            }
            self.calls.push(format!("connect:{config}"));
            Ok(())
        }

        async fn auth(&mut self) -> Result<(), Self::Error> {
            self.calls.push("auth".to_string());
            Ok(())
        }

        async fn subscribe(&mut self, stream: &str) -> Result<(), Self::Error> {
            self.calls.push(format!("subscribe:{stream}"));
            Ok(())
        }

        async fn snapshot(&mut self, stream: &str) -> Result<(), Self::Error> {
            self.calls.push(format!("snapshot:{stream}"));
            Ok(())
        }
    }

    /// Tiny block_on so the test needs no runtime dependency.
    fn block_on<F: Future>(fut: F) -> F::Output {
        use std::task::{Context, Poll, Waker};

        let waker = Waker::noop();
        let mut cx = Context::from_waker(waker);
        let mut fut = Box::pin(fut);
        loop {
            match fut.as_mut().poll(&mut cx) {
                Poll::Ready(v) => return v,
                Poll::Pending => std::thread::yield_now(),
            }
        }
    }

    #[test]
    fn lifecycle_drives_exactly_the_four_hooks_in_order() {
        let mut venue = StubVenue::default();
        block_on(async {
            venue.connect(&"testnet".to_string()).await.unwrap();
            venue.auth().await.unwrap();
            venue.subscribe("candles:BTC:60000").await.unwrap();
            venue.snapshot("candles:BTC:60000").await.unwrap();
        });
        assert_eq!(
            venue.calls,
            vec![
                "connect:testnet",
                "auth",
                "subscribe:candles:BTC:60000",
                "snapshot:candles:BTC:60000",
            ]
        );
    }

    #[test]
    fn missing_config_fails_closed() {
        let mut venue = StubVenue::default();
        let err = block_on(venue.connect(&String::new())).unwrap_err();
        assert!(err.contains("boot fail"));
        assert!(venue.calls.is_empty());
    }
}
