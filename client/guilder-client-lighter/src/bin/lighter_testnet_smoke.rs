use guilder_abstraction::GetMarketData;
use guilder_client_lighter::LighterClient;
#[tokio::main]
async fn main() {
    let c = LighterClient::from_env().expect("testnet env");
    let syms = c.get_symbol().await.expect("get_symbol");
    println!("symbols={} first={:?}", syms.len(), syms.first());
    if let Some(s) = syms.first() {
        println!("price {s} = {}", c.get_price(s.clone()).await.expect("price"));
    }
    let (frames, offset) = c.ws_order_book_smoke(c.market_id("BTC").await.expect("market_id"), 3).await.expect("ws");
    println!("ws frames={frames} last_offset={offset}");
}
