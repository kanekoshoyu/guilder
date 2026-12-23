//! Hand-written smoke test for the generated client (NOT generated).
//!
//! Public read-only `POST /info {"type":"meta"}` against Hyperliquid
//! testnet only. No keys, no signing, no orders, no mainnet.
//!
//! Run: cargo run --example info-meta

use exchange_collection_hyperliquid::{Client, SPEC_SHA256, SPEC_VERSION};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Pinned spec sha256 mismatch must fail closed.
    let wrong_pin = Client::new(
        "https://api.hyperliquid-testnet.xyz",
        Some("0000000000000000000000000000000000000000000000000000000000000000"),
    );
    assert!(wrong_pin.is_err(), "wrong pinned sha256 must fail closed");
    println!("pinned sha256 mismatch fails closed: ok");

    let client = Client::new("https://api.hyperliquid-testnet.xyz", Some(SPEC_SHA256))?;
    println!("spec {SPEC_VERSION} sha256 {SPEC_SHA256}");
    println!("base_url {}", client.base_url());

    let meta = client
        .get_info_or_orders(serde_json::json!({ "type": "meta" }))
        .await?;
    let universe = meta["universe"]
        .as_array()
        .ok_or("meta response has no universe array")?;
    let first: Vec<&str> = universe
        .iter()
        .take(5)
        .filter_map(|coin| coin["name"].as_str())
        .collect();
    println!(
        "POST /info meta ok: {} coins, first: {:?}",
        universe.len(),
        first
    );
    Ok(())
}
