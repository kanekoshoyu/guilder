use guilder_abstraction::{GetMarketData, TestServer};
use guilder_client_binance::BinanceClient;
#[tokio::main]
async fn main() {
    let c = BinanceClient::new("https://testnet.binancefuture.com",
        exchange_collection_binance::SPEC_SHA256).unwrap();
    println!("ping={:?}", c.ping().await);
    println!("server_time={:?}", c.get_server_time().await);
    println!("btcusdt_price={:?}", c.get_price("BTCUSDT".into()).await);
    println!("symbols={:?}", c.get_symbol().await.map(|v| v.len()));
}
