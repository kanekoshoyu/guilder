//! Hand-written smoke test for the generated WebSocket client
//! (NOT generated).
//!
//! Public read-only BTC `l2Book` subscription against Hyperliquid
//! testnet only. No keys, no signing, no orders, no mainnet: public
//! channels need no auth to subscribe.
//!
//! Run: cargo run --example ws-l2book

use std::time::Duration;

use exchange_collection_hyperliquid::ws::{
    WsClient, WS_CHANNEL_COUNT, WS_SERVER_DEVELOPMENT, WS_SPEC_SHA256, WS_SPEC_VERSION,
};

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
    client
        .subscribe_l2_book(serde_json::json!({ "coin": "BTC" }))
        .await?;
    println!("subscribed l2Book BTC");

    let mut books = 0;
    while books < 4 {
        let event = tokio::time::timeout(Duration::from_secs(20), client.next_event())
            .await
            .map_err(|_| "timed out waiting for l2Book event")??;
        let Some(event) = event else {
            return Err("server closed connection".into());
        };
        match event["channel"].as_str() {
            Some("subscriptionResponse") => {
                println!("ack: {}", truncate(&event.to_string(), 200));
            }
            Some("l2Book") => {
                books += 1;
                let data = &event["data"];
                let levels = data["levels"].as_array();
                let best = |side: usize| {
                    levels
                        .and_then(|levels| levels.get(side))
                        .and_then(|side| side.as_array())
                        .and_then(|side| side.first())
                        .map(|level| {
                            format!(
                                "px={} sz={}",
                                level["px"].as_str().unwrap_or("?"),
                                level["sz"].as_str().unwrap_or("?")
                            )
                        })
                        .unwrap_or_else(|| "?".to_string())
                };
                println!(
                    "l2Book #{books} coin={} time={} best_bid[{}] best_ask[{}]",
                    data["coin"].as_str().unwrap_or("?"),
                    data["time"],
                    best(0),
                    best(1),
                );
            }
            other => {
                println!(
                    "event channel={other:?}: {}",
                    truncate(&event.to_string(), 200)
                );
            }
        }
    }

    client
        .unsubscribe_l2_book(serde_json::json!({ "coin": "BTC" }))
        .await?;
    client.close().await?;
    println!("ws-l2book ok: {books} l2Book events");
    Ok(())
}

fn truncate(text: &str, max: usize) -> String {
    if text.len() <= max {
        text.to_string()
    } else {
        format!("{}...", &text[..max])
    }
}
