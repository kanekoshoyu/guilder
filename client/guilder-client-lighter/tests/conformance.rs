use guilder_client_lighter::LighterClient;
#[test]
fn mainnet_and_empty_boot_fail() {
    assert!(LighterClient::new_testnet("https://mainnet.zklighter.elliot.ai", "wss://mainnet.zklighter.elliot.ai/stream").is_err());
    assert!(LighterClient::new_testnet("", "").is_err());
    assert!(LighterClient::new_testnet("https://api.testnet.lighter.xyz", "wss://api.testnet.lighter.xyz/stream").is_ok());
}
