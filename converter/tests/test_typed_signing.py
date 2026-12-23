"""Typed Rust payloads + x-signing generation tests.

Synthetic spec only, no network: discriminated info/exchange-style
bodies become serde model unions (unknown enum/fields preserved),
WS subscriptions/events are typed, and signing is generated only
from a complete structured x-signing descriptor (spec or overlay);
incomplete x-signing generates nothing and is never invented.
"""

import sys
import unittest
from pathlib import Path

CONVERTER_DIR = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(CONVERTER_DIR))

import convert  # noqa: E402
from test_ws_convert import ws_spec  # noqa: E402

SHA = "a" * 64
WS_SHA = "b" * 64

DESCRIPTOR = {
    "scheme": "hyperliquid-eip712-msgpack-phantom-agent",
    "domain": {
        "name": "Exchange",
        "version": "1",
        "chain_id": 1337,
        "verifying_contract": "0x" + "0" * 40,
    },
    "agent": {
        "type": "Agent(string source,bytes32 connectionId)",
        "source_mainnet": "a",
        "source_testnet": "b",
    },
    "action_hash": {"serialization": "msgpack", "hash": "keccak256"},
}


def typed_spec():
    return {
        "openapi": "3.0.0",
        "info": {"title": "Demo API", "version": "1.0.0"},
        "paths": {
            "/info": {"post": {
                "operationId": "getInfo",
                "requestBody": {"required": True, "content": {
                    "application/json": {"schema": {"oneOf": [
                        {"$ref": "#/components/schemas/MetaRequest"},
                        {"$ref": "#/components/schemas/OpenOrdersRequest"},
                    ]}}}},
                "responses": {"200": {"description": "ok", "content": {
                    "application/json": {"schema": {"oneOf": [
                        {"$ref": "#/components/schemas/MetaResponse"},
                        {"$ref": "#/components/schemas/AllMidsResponse"},
                    ]}}}}},
            }},
            "/exchange": {"post": {
                "operationId": "postExchange",
                "requestBody": {"required": True, "content": {
                    "application/json": {"schema": {
                        "$ref": "#/components/schemas/PlaceOrderRequest"}}}},
                "responses": {"200": {"description": "ok"}},
            }},
        },
        "components": {"schemas": {
            "MetaRequest": {
                "type": "object", "required": ["type"],
                "properties": {"type": {"type": "string",
                                        "example": "meta"}}},
            "OpenOrdersRequest": {
                "type": "object", "required": ["type", "user"],
                "properties": {
                    "type": {"type": "string", "example": "openOrders"},
                    "user": {"type": "string"}}},
            "MetaResponse": {
                "type": "object",
                "properties": {"universe": {"type": "array", "items": {
                    "type": "object",
                    "properties": {"name": {"type": "string"}}}}}},
            "AllMidsResponse": {
                "type": "object",
                "properties": {"mids": {"type": "object",
                                        "additionalProperties":
                                            {"type": "string"}}}},
            "PlaceOrderRequest": {
                "type": "object", "required": ["action", "nonce"],
                "properties": {
                    "action": {"type": "object", "properties": {
                        "type": {"type": "string", "enum": ["order"]},
                        "grouping": {"type": "string",
                                     "enum": ["na", "normalTpsl"]}}},
                    "nonce": {"type": "integer", "format": "uint64"}}},
            "InfoRequestType": {
                "type": "string", "enum": ["meta", "openOrders"]},
        }},
    }


class TypedPayloadTests(unittest.TestCase):
    def setUp(self):
        self.crate = convert.generate_rust_crate(
            typed_spec(), SHA, "exchange-collection-demo", "0.1.0",
            ws_spec=ws_spec(), ws_spec_sha256=WS_SHA)
        self.lib = self.crate["src/lib.rs"]
        self.models = self.crate["src/models.rs"]
        self.ws = self.crate["src/ws.rs"]
        self.ws_models = self.crate["src/ws_models.rs"]

    def test_typed_bodies_and_responses_not_raw_value(self):
        self.assertIn("body: models::GetInfoRequest", self.lib)
        self.assertIn("Result<models::GetInfoResponse, Error>", self.lib)
        self.assertIn("body: models::PlaceOrderRequest", self.lib)
        self.assertIn("pub mod models;", self.lib)
        self.assertIn("pub mod ws_models;", self.lib)

    def test_discriminated_union_with_unknown_fallback(self):
        self.assertIn("pub enum GetInfoRequest {", self.models)
        self.assertIn("MetaRequest(MetaRequest)", self.models)
        self.assertIn("OpenOrdersRequest(OpenOrdersRequest)", self.models)
        self.assertIn("Unknown(serde_json::Value)", self.models)
        # Discriminator example scoring dispatches meta vs openOrders.
        self.assertIn('Some("meta") => score += 100', self.models)
        self.assertIn('Some("openOrders") => score += 100', self.models)

    def test_unknown_enum_preserved_no_flatten_extra(self):
        self.assertIn("pub enum InfoRequestType {", self.models)
        self.assertIn("Known(InfoRequestTypeKnown)", self.models)
        self.assertIn("Unknown(String)", self.models)
        self.assertIn("#[serde(untagged)]", self.models)
        self.assertNotIn("pub extra: BTreeMap<String, serde_json::Value>",
                      self.models)
        # No flatten extra: buffers hot structs, breaks MsgPack.
        self.assertNotIn("#[serde(flatten", self.models)
        self.assertIn("pub fn to_msgpack", self.models)
        self.assertIn("pub fn from_msgpack", self.models)

    def test_typed_ws_subscription_and_event(self):
        self.assertIn("subscription: crate::ws_models::SubL2Book", self.ws)
        self.assertIn("crate::ws_models::WsEvent", self.ws)
        self.assertIn("pub enum WsEvent {", self.ws_models)
        self.assertIn("L2Book(L2BookEvent)", self.ws_models)
        self.assertIn("pub struct SubL2Book {", self.ws_models)
        # Raw escape hatches remain.
        self.assertIn("next_event_raw", self.ws)
        # Channel-first fast path, no score dispatch for WsEvent.
        self.assertIn("WsEvent::from_json_str", self.ws)
        self.assertIn("pub fn from_json_str", self.ws_models)
        self.assertIn("pub fn from_msgpack_slice", self.ws_models)
        self.assertNotIn("score_ws_event", self.ws_models)


class SigningTests(unittest.TestCase):
    def test_no_descriptor_no_signing_module(self):
        crate = convert.generate_rust_crate(
            typed_spec(), SHA, "exchange-collection-demo", "0.1.0")
        self.assertNotIn("src/signing.rs", crate)
        self.assertNotIn("k256", crate["Cargo.toml"])

    def test_incomplete_spec_x_signing_generates_nothing(self):
        # Hyperliquid's current upstream stub shape: SLH-DSA only,
        # scheme null. Must not invent /exchange signing from it.
        spec = typed_spec()
        spec["info"]["x-signing"] = {
            "transport": "wallet-body-signing",
            "algorithms": ["SLH-DSA"],
            "mechanism": "wallet-body-signing",
            "scheme": None,
        }
        crate = convert.generate_rust_crate(
            spec, SHA, "exchange-collection-demo", "0.1.0")
        self.assertNotIn("src/signing.rs", crate)

    def test_complete_spec_x_signing_generates_module(self):
        spec = typed_spec()
        spec["info"]["x-signing"] = DESCRIPTOR
        crate = convert.generate_rust_crate(
            spec, SHA, "exchange-collection-demo", "0.1.0")
        self.assertIn("src/signing.rs", crate)
        self.assertIn("pub mod signing;", crate["src/lib.rs"])
        for dep in ("k256", "rmp-serde", "sha3"):
            self.assertIn(dep, crate["Cargo.toml"])
        signing = crate["src/signing.rs"]
        self.assertIn("hyperliquid-eip712-msgpack-phantom-agent", signing)
        self.assertIn("pub fn sign_l1_action", signing)
        self.assertIn("pub fn eip712_digest", signing)
        self.assertIn("rmp_serde::to_vec_named", signing)
        self.assertIn('Network::Testnet => "b"', signing)

    def test_overlay_descriptor_and_fail_closed_validation(self):
        crate = convert.generate_rust_crate(
            typed_spec(), SHA, "exchange-collection-demo", "0.1.0",
            signing_descriptor=DESCRIPTOR)
        self.assertIn("src/signing.rs", crate)
        bad = dict(DESCRIPTOR, scheme="something-else")
        with self.assertRaisesRegex(convert.SpecError, "unsupported"):
            convert.generate_rust_crate(
                typed_spec(), SHA, "exchange-collection-demo", "0.1.0",
                signing_descriptor=bad)
        incomplete = {"scheme": DESCRIPTOR["scheme"]}
        with self.assertRaisesRegex(convert.SpecError, "incomplete"):
            convert.load_signing_descriptor(
                __import__("json").dumps(incomplete).encode())


if __name__ == "__main__":
    unittest.main()
