"""Proof on the generated Lighter example (CONV-GP-4.1).

Imports converter/examples/lighter/python/client.py, checks the
operation count and provenance, and exercises methods against a mocked
transport. No network, no credentials, no mainnet (CONV-GP-4.2).
"""

import importlib.util
import inspect
import unittest
from pathlib import Path

EXAMPLE = (Path(__file__).resolve().parent.parent
           / "examples" / "lighter" / "python" / "client.py")
GO_EXAMPLE = (Path(__file__).resolve().parent.parent
              / "examples" / "lighter" / "go" / "client.go")

# Lighter asset spec at generation time:
# ~/workspace/exchange-collection-collector/asset/lighter_rest_openapi.yaml
EXPECTED_OPERATIONS = 95
EXPECTED_SPEC_VERSION = "1.0.0"
EXPECTED_SPEC_SHA256 = (
    "db81978662013fc22547e0d544b5225964c319ec7c3b2fa57eb75e89c4e8aa98"
)


def load_example():
    spec = importlib.util.spec_from_file_location("lighter_client", EXAMPLE)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class LighterExampleTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.module = load_example()

    def test_provenance(self):
        self.assertEqual(self.module.SPEC_VERSION, EXPECTED_SPEC_VERSION)
        self.assertEqual(self.module.SPEC_SHA256, EXPECTED_SPEC_SHA256)
        self.assertEqual(self.module.CONVERTER_VERSION, "0.2.0")
        self.assertEqual(self.module.OPERATION_COUNT, EXPECTED_OPERATIONS)

    def test_one_method_per_operation(self):
        methods = [name for name, member in
                   inspect.getmembers(self.module.Client, inspect.isfunction)
                   if not name.startswith("_")]
        self.assertEqual(len(methods), EXPECTED_OPERATIONS)
        for expected in ("status", "account", "order_books", "send_tx",
                         "funding_rates", "deposit_history"):
            self.assertIn(expected, methods)

    def test_go_example_same_operation_count(self):
        go = GO_EXAMPLE.read_text()
        # One method per operation, plus the shared do() helper.
        self.assertEqual(go.count("func (c *Client) "),
                         EXPECTED_OPERATIONS + 1)
        self.assertIn(f'OperationCount   = {EXPECTED_OPERATIONS}', go)
        self.assertIn(EXPECTED_SPEC_SHA256, go)

    def test_mocked_transport_status_and_account(self):
        calls = []

        def transport(method, url, headers, body, timeout):
            calls.append((method, url, headers, body))
            return 200, {}, b'{"code": 200}'

        client = self.module.Client(
            "https://api.testnet.lighter.xyz",
            expected_spec_sha256=EXPECTED_SPEC_SHA256,
            transport=transport,
        )
        self.assertEqual(client.status(), {"code": 200})
        self.assertEqual(calls[0][0], "GET")
        self.assertEqual(calls[0][1], "https://api.testnet.lighter.xyz/")

        client.account(by="index", value="1")
        self.assertEqual(
            calls[1][1],
            "https://api.testnet.lighter.xyz/api/v1/account?by=index&value=1",
        )

    def test_pinned_sha_mismatch_fails_closed(self):
        with self.assertRaisesRegex(ValueError, "sha256 mismatch"):
            self.module.Client("https://api.testnet.lighter.xyz",
                               expected_spec_sha256="0" * 64)


if __name__ == "__main__":
    unittest.main()
