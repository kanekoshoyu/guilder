"""Proof on the generated Hyperliquid Rust crate (CONV-RS-4.1/5.4).

Checks provenance and one async method per operationId in
converter/examples/hyperliquid/rust/. The spec models 3 operations
(POST /info, /exchange, /core); /info request types are
body-discriminated, not separate operations. The AsyncAPI WS spec
models 30 channels (27 subscribe + subscriptionResponse/post/ping).
No network here; the live read-only /info and l2Book proofs are run
separately (CONV-RS-4.3/5.4).
"""

import unittest
from pathlib import Path

RUST_EXAMPLE = (Path(__file__).resolve().parent.parent
                / "examples" / "hyperliquid" / "rust")

# Hyperliquid asset spec at generation time:
# ~/workspace/exchange-collection-collector/asset/hyperliquid_rest_openapi.yaml
EXPECTED_OPERATIONS = 3
EXPECTED_SPEC_VERSION = "1.1.0"
EXPECTED_SPEC_SHA256 = (
    "0df8bd8fb8f84deca98b736594d6756b452712dcf13ed9d3a3c64c6411ed2bbc"
)

# Hyperliquid WS asset spec at generation time:
# ~/workspace/exchange-collection-collector/asset/hyperliquid_ws_asyncapi.yaml
EXPECTED_WS_CHANNELS = 30
EXPECTED_WS_SUBSCRIBE_CHANNELS = 27
EXPECTED_WS_SPEC_VERSION = "2.1.0"
EXPECTED_WS_SPEC_SHA256 = (
    "937b5e01e233772768bbb706e43e4ad82f44d15a8595a41adc4eee12139e8bef"
)


class HyperliquidExampleTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.lib = (RUST_EXAMPLE / "src" / "lib.rs").read_text()
        cls.ws = (RUST_EXAMPLE / "src" / "ws.rs").read_text()
        cls.cargo = (RUST_EXAMPLE / "Cargo.toml").read_text()
        cls.models = (RUST_EXAMPLE / "src" / "models.rs").read_text()
        cls.ws_models = (RUST_EXAMPLE / "src" / "ws_models.rs").read_text()
        cls.signing = (RUST_EXAMPLE / "src" / "signing.rs").read_text()

    def test_crate_identity(self):
        self.assertIn('name = "exchange-collection-hyperliquid"', self.cargo)
        self.assertIn('version = "0.1.1"', self.cargo)
        self.assertIn("DO NOT EDIT", self.cargo)
        self.assertIn("DO NOT EDIT", self.lib)

    def test_provenance(self):
        self.assertIn(
            f'pub const SPEC_VERSION: &str = "{EXPECTED_SPEC_VERSION}";',
            self.lib)
        self.assertIn(
            f'pub const SPEC_SHA256: &str = "{EXPECTED_SPEC_SHA256}";',
            self.lib)
        self.assertIn(
            f"pub const OPERATION_COUNT: usize = {EXPECTED_OPERATIONS};",
            self.lib)

    def test_one_async_method_per_operation(self):
        # 3 operation methods + request_raw passthrough; the shared
        # request() helper is not pub.
        self.assertEqual(self.lib.count("pub async fn "),
                         EXPECTED_OPERATIONS + 1)
        self.assertIn("pub async fn request_raw(", self.lib)
        for method in ("get_info_or_orders", "post_exchange",
                       "post_core_action"):
            self.assertIn(f"pub async fn {method}(", self.lib)
        for path in ('"/info"', '"/exchange"', '"/core"'):
            self.assertIn(path, self.lib)

    def test_no_mainnet_default_typed_payloads_and_signing(self):
        self.assertNotIn("api.hyperliquid.xyz", self.lib)
        self.assertIn("Error::EmptyBaseUrl", self.lib)
        self.assertIn("pub type AuthHeaderHook", self.lib)
        # Typed discriminated info/exchange payloads, not raw Value.
        self.assertIn("body: models::GetInfoOrOrdersRequest", self.lib)
        self.assertIn("body: models::PostExchangeRequest", self.lib)
        self.assertIn("pub enum GetInfoOrOrdersRequest {", self.models)
        self.assertIn("MetaRequest(MetaRequest)", self.models)
        self.assertIn("Unknown(serde_json::Value)", self.models)
        self.assertIn("Unknown(String)", self.models)  # unknown enums
        # Signing generated from the x-signing overlay descriptor
        # (upstream spec x-signing stub is incomplete; see README).
        self.assertIn("pub mod signing;", self.lib)
        self.assertIn("pub fn sign_l1_action", self.signing)
        for dep in ("k256", "rmp-serde", "sha3", "serde ="):
            self.assertIn(dep, self.cargo)
        # Typed WS subscription + event union.
        self.assertIn("subscription: crate::ws_models::SubL2Book", self.ws)
        self.assertIn("pub enum WsEvent {", self.ws_models)
        self.assertIn("L2Book(L2BookEvent)", self.ws_models)

    def test_ws_module_provenance_and_helpers(self):
        self.assertIn("pub mod ws;", self.lib)
        self.assertIn("DO NOT EDIT", self.ws)
        self.assertIn(
            f'pub const WS_SPEC_VERSION: &str = '
            f'"{EXPECTED_WS_SPEC_VERSION}";', self.ws)
        self.assertIn(
            f'pub const WS_SPEC_SHA256: &str = '
            f'"{EXPECTED_WS_SPEC_SHA256}";', self.ws)
        self.assertIn(
            f"pub const WS_CHANNEL_COUNT: usize = {EXPECTED_WS_CHANNELS};",
            self.ws)
        self.assertEqual(self.ws.count("pub async fn subscribe_"),
                         EXPECTED_WS_SUBSCRIBE_CHANNELS)
        self.assertEqual(self.ws.count("pub async fn unsubscribe_"),
                         EXPECTED_WS_SUBSCRIBE_CHANNELS)
        self.assertIn("pub async fn subscribe_l2_book(", self.ws)
        self.assertIn("pub async fn ping(", self.ws)
        self.assertIn("pub async fn next_event(", self.ws)
        # Server consts are explicit choices, never a connect default.
        self.assertIn(
            'pub const WS_SERVER_DEVELOPMENT: &str = '
            '"wss://api.hyperliquid-testnet.xyz/ws";', self.ws)
        self.assertIn("WsError::EmptyWsUrl", self.ws)
        self.assertIn("tokio-tungstenite", self.cargo)
        self.assertIn("futures-util", self.cargo)


if __name__ == "__main__":
    unittest.main()
