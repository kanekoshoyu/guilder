"""AsyncAPI WebSocket generation tests (CONV-RS-5.x).

Synthetic spec only, no network: channel count, per-channel subscribe
helpers, ping, server consts, provenance/pin, WS deps only when a WS
spec is given, and fail-closed (dangling $ref / non-AsyncAPI /
--ws-spec without rust) with no output written.

Run: python3 -m unittest discover -s converter/tests -v
"""

import hashlib
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

CONVERTER_DIR = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(CONVERTER_DIR))

import convert  # noqa: E402
from test_convert import base_spec  # noqa: E402

SHA = "a" * 64
WS_SHA = "b" * 64


def ws_spec():
    return {
        "asyncapi": "3.0.0",
        "info": {"title": "Demo Websocket API", "version": "2.1.0"},
        "servers": {
            "production": {"host": "api.example.xyz", "pathname": "/ws",
                           "protocol": "wss"},
            "development": {"host": "api-testnet.example.xyz",
                            "pathname": "/ws", "protocol": "wss"},
        },
        "channels": {
            "l2Book": {
                "address": "l2Book",
                "messages": {
                    "l2Book.subscribe": {"payload": {
                        "type": "object",
                        "properties": {
                            "method": {"type": "string",
                                       "enum": ["subscribe", "unsubscribe"]},
                            "subscription": {
                                "$ref": "#/components/schemas/Sub_l2Book"},
                        },
                        "required": ["method", "subscription"],
                    }},
                    "l2Book.data": {"payload": {
                        "type": "object",
                        "properties": {
                            "channel": {"type": "string",
                                        "enum": ["l2Book"]},
                            "data": {"$ref": "#/components/schemas/WsBook"},
                        },
                    }},
                },
            },
            # Channel address differs from subscription type: the
            # schema's type enum must win (Hyperliquid userEvents).
            "userEvents": {
                "address": "user",
                "messages": {
                    "userEvents.subscribe": {"payload": {
                        "type": "object",
                        "properties": {
                            "method": {"type": "string",
                                       "enum": ["subscribe", "unsubscribe"]},
                            "subscription": {
                                "$ref": "#/components/schemas/Sub_userEvents"},
                        },
                    }},
                },
            },
            "ping": {
                "address": "ping",
                "messages": {
                    "ping": {"payload": {
                        "type": "object",
                        "properties": {
                            "method": {"type": "string", "enum": ["ping"]},
                        },
                    }},
                    "pong": {"payload": {
                        "type": "object",
                        "properties": {
                            "channel": {"type": "string", "enum": ["pong"]},
                        },
                    }},
                },
            },
        },
        "components": {"schemas": {
            "Sub_l2Book": {
                "type": "object",
                "properties": {
                    "type": {"type": "string", "enum": ["l2Book"]},
                    "coin": {"type": "string"},
                },
                "required": ["type", "coin"],
            },
            "Sub_userEvents": {
                "type": "object",
                "properties": {
                    "type": {"type": "string", "enum": ["userEvents"]},
                    "user": {"type": "string"},
                },
                "required": ["type", "user"],
            },
            "WsBook": {"type": "object"},
        }},
    }


class WsParseTests(unittest.TestCase):
    def test_load_ws_spec_ok(self):
        spec = convert.load_ws_spec(json.dumps(ws_spec()).encode())
        channels = convert.collect_ws_channels(spec)
        self.assertEqual(len(channels), 3)
        by_name = {c.name: c for c in channels}
        self.assertEqual(by_name["l2Book"].subscription_type, "l2Book")
        self.assertEqual(by_name["l2Book"].required_fields, ["type", "coin"])
        # Type enum wins over channel address "user".
        self.assertEqual(by_name["userEvents"].address, "user")
        self.assertEqual(by_name["userEvents"].subscription_type, "userEvents")
        self.assertIsNone(by_name["ping"].subscription_type)
        self.assertEqual(convert.ws_ping_method(spec), "ping")
        servers = dict((name, url) for name, url, _ in convert.ws_servers(spec))
        self.assertEqual(servers["production"], "wss://api.example.xyz/ws")
        self.assertEqual(servers["development"],
                         "wss://api-testnet.example.xyz/ws")

    def test_dangling_ref_fails_closed_named(self):
        spec = ws_spec()
        spec["channels"]["l2Book"]["messages"]["l2Book.data"]["payload"][
            "properties"]["data"] = {"$ref": "#/components/schemas/Missing"}
        with self.assertRaisesRegex(
            convert.SpecError, r"dangling \$ref: #/components/schemas/Missing"
        ):
            convert.load_ws_spec(json.dumps(spec).encode())

    def test_non_asyncapi3_and_no_subscribe_channel_fail_closed(self):
        spec = ws_spec()
        spec["asyncapi"] = "2.6.0"
        with self.assertRaisesRegex(convert.SpecError, "AsyncAPI 3"):
            convert.load_ws_spec(json.dumps(spec).encode())
        spec = ws_spec()
        # URL-stream mode: no subscribe channel is OK when event
        # payloads exist (Binance); fail closed only with neither.
        spec["channels"] = {"empty": {"address": "empty", "messages": {}}}
        with self.assertRaisesRegex(convert.SpecError, "no subscribe channel"):
            convert.load_ws_spec(json.dumps(spec).encode())


class WsGenerateTests(unittest.TestCase):
    def setUp(self):
        self.crate = convert.generate_rust_crate(
            base_spec(), SHA, "exchange-collection-demo", "0.1.0",
            ws_spec=ws_spec(), ws_spec_sha256=WS_SHA)
        self.ws = self.crate["src/ws.rs"]
        self.lib = self.crate["src/lib.rs"]
        self.cargo = self.crate["Cargo.toml"]

    def test_crate_shape_and_ws_deps_only_with_ws_spec(self):
        self.assertEqual(set(self.crate),
                         {"Cargo.toml", "src/lib.rs", "src/models.rs",
                          "src/ws.rs", "src/ws_models.rs"})
        self.assertIn("pub mod ws;", self.lib)
        for dep in ("tokio-tungstenite", "futures-util", "tokio ="):
            self.assertIn(dep, self.cargo)
        rest_only = convert.generate_rust_crate(
            base_spec(), SHA, "exchange-collection-demo", "0.1.0")
        self.assertEqual(set(rest_only),
                         {"Cargo.toml", "src/lib.rs", "src/models.rs"})
        self.assertNotIn("pub mod ws;", rest_only["src/lib.rs"])
        self.assertNotIn("tokio-tungstenite", rest_only["Cargo.toml"])
        self.assertNotIn("futures-util", rest_only["Cargo.toml"])

    def test_provenance_consts_and_pin_fail_closed(self):
        self.assertIn('pub const WS_SPEC_VERSION: &str = "2.1.0";', self.ws)
        self.assertIn(f'pub const WS_SPEC_SHA256: &str = "{WS_SHA}";', self.ws)
        self.assertIn("pub const WS_CHANNEL_COUNT: usize = 3;", self.ws)
        self.assertIn("expected != WS_SPEC_SHA256", self.ws)
        self.assertIn("WsError::EmptyWsUrl", self.ws)  # no default endpoint
        self.assertIn(
            'pub const WS_SERVER_PRODUCTION: &str = '
            '"wss://api.example.xyz/ws";', self.ws)
        self.assertIn("DO NOT EDIT", self.ws)

    def test_channel_helpers_ping_and_raw_passthrough(self):
        self.assertIn("pub async fn subscribe_l2_book(", self.ws)
        self.assertIn("pub async fn unsubscribe_l2_book(", self.ws)
        self.assertIn('"l2Book"', self.ws)
        self.assertIn("pub async fn subscribe_user_events(", self.ws)
        self.assertIn('"userEvents"', self.ws)
        self.assertIn("pub async fn ping(", self.ws)
        self.assertIn("pub async fn next_event(", self.ws)
        self.assertIn("Result<Option<serde_json::Value>, WsError>", self.ws)
        self.assertIn("next_event_raw", self.ws)
        self.assertIn("crate::ws_models::WsEvent", self.ws)
        self.assertIn("subscription: crate::ws_models::SubL2Book", self.ws)
        self.assertIn("HTTPS_PROXY", self.ws)  # CONNECT tunnel support
        # 2 subscribe channels x subscribe/unsubscribe + generic pair.
        self.assertEqual(self.ws.count("pub async fn subscribe_"), 2)
        self.assertEqual(self.ws.count("pub async fn unsubscribe_"), 2)

    def test_deterministic(self):
        again = convert.generate_rust_crate(
            base_spec(), SHA, "exchange-collection-demo", "0.1.0",
            ws_spec=ws_spec(), ws_spec_sha256=WS_SHA)
        self.assertEqual(self.crate, again)


class WsCliTests(unittest.TestCase):
    def run_cli(self, out, ws_text, extra=()):
        with tempfile.TemporaryDirectory() as tmp:
            spec_path = Path(tmp) / "spec.yaml"
            spec_path.write_text(json.dumps(base_spec()))
            ws_path = Path(tmp) / "ws.yaml"
            ws_path.write_text(ws_text)
            return subprocess.run(
                [sys.executable, str(CONVERTER_DIR / "convert.py"),
                 str(spec_path), "--ws-spec", str(ws_path),
                 "--out", str(out), *extra],
                capture_output=True, text=True)

    def test_cli_ws_spec_writes_ws_rs_with_real_sha(self):
        ws_text = json.dumps(ws_spec())
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "out"
            proc = self.run_cli(out, ws_text, extra=(
                "--languages", "rust",
                "--rust-crate", "exchange-collection-demo"))
            self.assertEqual(proc.returncode, 0, proc.stderr)
            self.assertIn("3 ws channels", proc.stdout)
            ws_rs = (out / "rust" / "src" / "ws.rs").read_text()
            sha = hashlib.sha256(ws_text.encode()).hexdigest()
            self.assertIn(sha, ws_rs)
            self.assertIn("subscribe_l2_book", ws_rs)

    def test_cli_dangling_ws_ref_writes_nothing(self):
        spec = ws_spec()
        spec["channels"]["l2Book"]["messages"]["l2Book.subscribe"][
            "payload"]["properties"]["subscription"] = {
                "$ref": "#/components/schemas/Missing"}
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "out"
            proc = self.run_cli(out, json.dumps(spec), extra=(
                "--languages", "rust",
                "--rust-crate", "exchange-collection-demo"))
            self.assertEqual(proc.returncode, 2)
            self.assertIn("dangling $ref", proc.stderr)
            self.assertFalse(out.exists())

    def test_cli_ws_spec_without_rust_target_fails(self):
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "out"
            proc = self.run_cli(out, json.dumps(ws_spec()))
            self.assertNotEqual(proc.returncode, 0)
            self.assertIn("--ws-spec requires the rust target", proc.stderr)
            self.assertFalse(out.exists())


if __name__ == "__main__":
    unittest.main()
