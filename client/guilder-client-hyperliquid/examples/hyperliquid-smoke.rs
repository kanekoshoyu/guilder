//! What a user writes: the Hyperliquid client implements the
//! guilder-abstraction traits directly. No shared layer in between.
//! Public read-only, no keys. Run:
//!   cargo run -p guilder-client-hyperliquid --example hyperliquid-smoke

use futures_util::StreamExt;
use guilder_abstraction::SubscribeMarketData;
use guilder_client_hyperliquid::{HyperliquidClient, HyperliquidNetwork};

#[tokio::main]
async fn main() {
    // 1. Build the client directly. Provenance is pinned inside it.
    let client = HyperliquidClient::with_network(HyperliquidNetwork::Testnet);
    client
        .verify_provenance(&client.provenance())
        .expect("provenance pinned to trading.yaml");
    println!("trading.yaml {}", client.provenance().trading_yaml_version);

    // 2. Subscribe through the abstraction trait. No WS code here.
    let mut stream = client.subscribe_l2_snapshot("BTC".to_string());

    // 3. Read events. Reconnect/resync happen inside the HL client.
    let mut count = 0;
    while count < 5 {
        match tokio::time::timeout(std::time::Duration::from_secs(20), stream.next()).await {
            Ok(Some(Ok(book))) => {
                count += 1;
                println!(
                    "#{count} {} bid={} ask={} levels={}/{} seq={}",
                    book.symbol,
                    book.bids.first().map(|l| l.price.to_string()).unwrap_or_default(),
                    book.asks.first().map(|l| l.price.to_string()).unwrap_or_default(),
                    book.bids.len(),
                    book.asks.len(),
                    book.sequence,
                );
            }
            Ok(Some(Err(e))) => println!("stream error: {e}"),
            _ => break,
        }
    }
    println!("done: {count} events");
}
