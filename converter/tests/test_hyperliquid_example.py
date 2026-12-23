"""Proof on the generated Hyperliquid Rust crate (CONV-RS-4.1).

Checks provenance and one async method per operationId in
converter/examples/hyperliquid/rust/. The spec models 3 operations
(POST /info, /exchange, /core); /info request types are
body-discriminated, not separate operations. No network here; the
live read-only /info proof is run separately (CONV-RS-4.3).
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


class HyperliquidExampleTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.lib = (RUST_EXAMPLE / "src" / "lib.rs").read_text()
        cls.cargo = (RUST_EXAMPLE / "Cargo.toml").read_text()

    def test_crate_identity(self):
        self.assertIn('name = "exchange-collection-hyperliquid"', self.cargo)
        self.assertIn('version = "0.1.0"', self.cargo)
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
        # 3 operation methods; the shared request() helper is not pub.
        self.assertEqual(self.lib.count("pub async fn "),
                         EXPECTED_OPERATIONS)
        for method in ("get_info_or_orders", "post_exchange",
                       "post_core_action"):
            self.assertIn(f"pub async fn {method}(", self.lib)
        for path in ('"/info"', '"/exchange"', '"/core"'):
            self.assertIn(path, self.lib)

    def test_no_mainnet_default_no_signing_generated(self):
        self.assertNotIn("api.hyperliquid.xyz", self.lib)
        self.assertIn("Error::EmptyBaseUrl", self.lib)
        self.assertIn("pub type AuthHeaderHook", self.lib)


if __name__ == "__main__":
    unittest.main()
