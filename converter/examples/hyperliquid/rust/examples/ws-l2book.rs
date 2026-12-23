//! Hand-written smoke test for the generated WebSocket client
//! (NOT generated).
//!
//! Public read-only BTC `l2Book` subscription against Hyperliquid
//! testnet only, via the typed subscription model and typed
//! `WsEvent` union. No keys, no signing, no orders, no mainnet:
//! public channels need no auth to subscribe.
//!
//! Run: cargo run --example ws-l2book

use std::time::Duration;

use exchange_collection_hyperliquid::ws::{
    WsClient, WS_CHANNEL_COUNT, WS_SERVER_DEVELOPMENT, WS_SPEC_SHA256, WS_SPEC_VERSION,
};
use exchange_collection_hyperliquid::ws_models::{SubL2Book, WsEvent};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Pinned WS spec sha256 mismatch must fail closed before connecting.
    let wrong_pin = WsClient::connect(
        WS_SERVER_DEVELOPMENT,
        Some("0000000000000000000000000000000000000000000000000000000000000000"),
    )
    .await;
    assert!(
        wrong_pin.is_err(),
        "wrong pinned ws sha256 must fail closed"
    );
    println!("pinned ws sha256 mismatch fails closed: ok");

    println!("ws spec {WS_SPEC_VERSION} sha256 {WS_SPEC_SHA256} channels {WS_CHANNEL_COUNT}");
    println!("connecting {WS_SERVER_DEVELOPMENT} (testnet, public read-only)");
    let mut client = WsClient::connect(WS_SERVER_DEVELOPMENT, Some(WS_SPEC_SHA256)).await?;
    let subscription = SubL2Book {
        coin: "BTC".to_string(),
        ..Default::default()
    };
    client.subscribe_l2_book(subscription.clone()).await?;
    println!("subscribed l2Book BTC (typed)");

    let mut books = 0;
    while books < 4 {
        let event = tokio::time::timeout(Duration::from_secs(20), client.next_event())
            .await
            .map_err(|_| "timed out waiting for l2Book event")??;
        let Some(event) = event else {
            return Err("server closed connection".into());
        };
        match event {
            WsEvent::SubscriptionResponse(ack) => {
                println!("ack: method={}", ack.data.method);
            }
            WsEvent::L2Book(book) => {
                books += 1;
                let best = |side: usize| {
                    book.data
                        .levels
                        .get(side)
                        .and_then(|levels| levels.first())
                        .map(|level| format!("px={} sz={}", level.px, level.sz))
                        .unwrap_or_else(|| "?".to_string())
                };
                println!(
                    "l2Book #{books} coin={} time={} best_bid[{}] best_ask[{}]",
                    book.data.coin,
                    book.data.time,
                    best(0),
                    best(1),
                );
            }
            other => {
                println!("event: {other:?}");
            }
        }
    }

    client.unsubscribe_l2_book(subscription).await?;
    client.close().await?;
    println!("ws-l2book ok: {books} typed l2Book events");
    Ok(())
}
