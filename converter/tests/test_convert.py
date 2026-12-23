"""Converter tests: validation fail-closed, determinism, generated
Python behaviour with mocked transport, generated Go shape.

Run: python3 -m unittest discover -s converter/tests -v
(or pytest converter/tests)
"""

import hashlib
import json
import subprocess
import sys
import tempfile
import types
import unittest
from pathlib import Path

CONVERTER_DIR = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(CONVERTER_DIR))

import convert  # noqa: E402


def base_spec():
    return {
        "openapi": "3.0.0",
        "info": {"title": "Demo API", "version": "2.1.0"},
        "paths": {
            "/things/{thing_id}": {
                "get": {
                    "operationId": "getThing",
                    "parameters": [
                        {"name": "thing_id", "in": "path", "required": True,
                         "schema": {"type": "string"}},
                        {"name": "verbose", "in": "query", "required": False,
                         "schema": {"type": "boolean"}},
                        {"name": "tag", "in": "query", "required": False,
                         "schema": {"type": "array",
                                    "items": {"type": "string"}}},
                        {"name": "from", "in": "query", "required": False,
                         "schema": {"type": "integer", "format": "int64"}},
                        {"name": "authorization", "in": "header",
                         "required": False, "schema": {"type": "string"}},
                    ],
                    "responses": {"200": {"description": "ok"}},
                },
                "post": {
                    "operationId": "update-thing",
                    "parameters": [
                        {"name": "thing_id", "in": "path", "required": True,
                         "schema": {"type": "string"}},
                    ],
                    "requestBody": {"required": True,
                                    "content": {"application/json": {}}},
                    "responses": {"200": {"description": "ok"}},
                },
            },
            "/status": {
                "get": {"operationId": "status",
                        "responses": {"200": {"description": "ok"}}}
            },
        },
        "components": {"schemas": {"Thing": {"type": "object"}}},
    }


SHA = "a" * 64


def load_generated_python(spec=None, sha=SHA):
    source = convert.generate_python(spec or base_spec(), sha)
    module = types.ModuleType("generated_client")
    exec(compile(source, "generated_client.py", "exec"), module.__dict__)
    return module, source


class ValidationTests(unittest.TestCase):
    def test_missing_operation_id_fails_closed(self):
        spec = base_spec()
        del spec["paths"]["/status"]["get"]["operationId"]
        with self.assertRaisesRegex(convert.SpecError, "missing operationId"):
            convert.generate_python(spec, SHA)

    def test_duplicate_operation_id_fails_closed(self):
        spec = base_spec()
        spec["paths"]["/status"]["get"]["operationId"] = "getThing"
        with self.assertRaisesRegex(convert.SpecError, "duplicate operationId"):
            convert.generate_go(spec, SHA)

    def test_dangling_ref_named_in_error(self):
        spec = base_spec()
        spec["paths"]["/status"]["get"]["responses"]["200"] = {
            "description": "ok",
            "content": {"application/json": {
                "schema": {"$ref": "#/components/schemas/Missing"}}},
        }
        raw = json.dumps(spec).encode()  # JSON is valid YAML
        with self.assertRaisesRegex(
            convert.SpecError, r"dangling \$ref: #/components/schemas/Missing"
        ):
            convert.load_spec(raw)

    def test_external_ref_fails_closed(self):
        spec = base_spec()
        spec["paths"]["/status"]["get"]["responses"]["200"] = {
            "description": "ok",
            "content": {"application/json": {
                "schema": {"$ref": "other.yaml#/Thing"}}},
        }
        with self.assertRaisesRegex(convert.SpecError, "external"):
            convert.load_spec(json.dumps(spec).encode())

    def test_non_openapi3_fails_closed(self):
        spec = base_spec()
        spec["openapi"] = "2.0"
        with self.assertRaisesRegex(convert.SpecError, "OpenAPI 3"):
            convert.load_spec(json.dumps(spec).encode())

    def test_sanitised_name_collision_fails_closed(self):
        spec = base_spec()
        spec["paths"]["/other"] = {"get": {
            "operationId": "get_thing",
            "responses": {"200": {"description": "ok"}}}}
        with self.assertRaisesRegex(convert.SpecError, "collide"):
            convert.generate_python(spec, SHA)

    def test_undeclared_path_placeholder_fails_closed(self):
        spec = base_spec()
        spec["paths"]["/x/{nope}"] = {"get": {
            "operationId": "x", "responses": {"200": {"description": "ok"}}}}
        with self.assertRaisesRegex(convert.SpecError, "no declared path"):
            convert.generate_python(spec, SHA)

    def test_non_bool_required_treated_optional(self):
        # Lighter aggregatedTrades quirk: description string in `required`.
        spec = base_spec()
        spec["paths"]["/status"]["get"]["parameters"] = [
            {"name": "market_type", "in": "query",
             "required": "perps,spot,bo comma-separated",
             "schema": {"type": "string", "default": "all"}}]
        module, _ = load_generated_python(spec)
        calls = []
        client = module.Client(
            "https://example.test",
            transport=lambda *a: calls.append(a) or (200, {}, b"{}"),
        )
        client.status()  # must not require market_type
        self.assertEqual(calls[0][1], "https://example.test/status")


class DeterminismTests(unittest.TestCase):
    def test_byte_identical_regeneration(self):
        spec = base_spec()
        self.assertEqual(convert.generate_python(spec, SHA),
                         convert.generate_python(spec, SHA))
        self.assertEqual(convert.generate_go(spec, SHA),
                         convert.generate_go(spec, SHA))

    def test_provenance_consts_both_languages(self):
        py = convert.generate_python(base_spec(), SHA)
        go = convert.generate_go(base_spec(), SHA)
        for text in (py, go):
            self.assertIn("2.1.0", text)
            self.assertIn(SHA, text)
            self.assertIn("0.1.0", text)
            self.assertIn("DO NOT EDIT", text)


class GeneratedPythonTests(unittest.TestCase):
    def setUp(self):
        self.module, _ = load_generated_python()
        self.calls = []

        def transport(method, url, headers, body, timeout):
            self.calls.append((method, url, headers, body))
            return 200, {}, b'{"ok": true, "future_enum": "SOMETHING_NEW"}'

        self.client = self.module.Client(
            "https://example.test/",
            auth_headers=lambda: {"Authorization": "Bearer hook-token"},
            expected_spec_sha256=SHA,
            transport=transport,
        )

    def test_pinned_sha_mismatch_fails_closed(self):
        with self.assertRaisesRegex(ValueError, "sha256 mismatch"):
            self.module.Client("https://example.test",
                               expected_spec_sha256="b" * 64)

    def test_empty_base_url_rejected_no_mainnet_default(self):
        with self.assertRaisesRegex(ValueError, "base_url is required"):
            self.module.Client("")

    def test_typed_params_path_query_header_auth_hook(self):
        result = self.client.get_thing(
            thing_id="a/b", verbose=True, tag=["x", "y"], from_=7)
        # Unknown enum value passes through, never crashes (CONV-GP-3.3).
        self.assertEqual(result["future_enum"], "SOMETHING_NEW")
        method, url, headers, body = self.calls[0]
        self.assertEqual(method, "GET")
        self.assertEqual(
            url,
            "https://example.test/things/a%2Fb"
            "?verbose=true&tag=x&tag=y&from=7",
        )
        self.assertEqual(headers["Authorization"], "Bearer hook-token")
        self.assertIsNone(body)

    def test_explicit_header_param_wins_over_hook(self):
        self.client.get_thing(thing_id="1", authorization="Bearer explicit")
        self.assertEqual(self.calls[0][2].get("authorization"), "Bearer explicit")
        self.assertNotIn("Authorization", self.calls[0][2])

    def test_optional_params_omitted(self):
        self.client.get_thing(thing_id="1")
        self.assertEqual(self.calls[0][1], "https://example.test/things/1")

    def test_json_body_passthrough(self):
        self.client.update_thing(thing_id="9", body={"qty": 3})
        method, url, headers, body = self.calls[0]
        self.assertEqual(method, "POST")
        self.assertEqual(json.loads(body), {"qty": 3})
        self.assertEqual(headers["Content-Type"], "application/json")

    def test_bytes_body_passthrough_untouched(self):
        self.client.update_thing(thing_id="9", body=b"a=1&b=2")
        self.assertEqual(self.calls[0][3], b"a=1&b=2")
        self.assertNotIn("Content-Type", self.calls[0][2])

    def test_api_error_carries_status_and_raw_body(self):
        client = self.module.Client(
            "https://example.test",
            transport=lambda *a: (429, {}, b"slow down"))
        with self.assertRaises(self.module.ApiError) as ctx:
            client.status()
        self.assertEqual(ctx.exception.status, 429)
        self.assertEqual(ctx.exception.body, "slow down")


class GeneratedGoTests(unittest.TestCase):
    def setUp(self):
        self.go = convert.generate_go(base_spec(), SHA, package="demo")

    def test_package_methods_and_params_struct(self):
        self.assertIn("package demo", self.go)
        self.assertIn("func (c *Client) GetThing(", self.go)
        self.assertIn("func (c *Client) UpdateThing(", self.go)
        self.assertIn("type GetThingParams struct {", self.go)
        self.assertRegex(self.go, r"Verbose\s+\*bool")       # optional scalar
        self.assertRegex(self.go, r"From\s+\*int64")          # keyword-ish name
        self.assertRegex(self.go, r"Tag\s+\[\]string")         # array param
        self.assertRegex(self.go, r"Body\s+any")             # body passthrough

    def test_auth_hook_and_pin_check_present(self):
        self.assertIn("type AuthHeaderHook func()", self.go)
        self.assertIn("expectedSpecSHA256 != SpecSHA256", self.go)
        self.assertIn("json.RawMessage", self.go)


class CliTests(unittest.TestCase):
    def run_cli(self, spec_text, out):
        with tempfile.TemporaryDirectory() as tmp:
            spec_path = Path(tmp) / "spec.yaml"
            spec_path.write_text(spec_text)
            return subprocess.run(
                [sys.executable, str(CONVERTER_DIR / "convert.py"),
                 str(spec_path), "--out", str(out), "--go-package", "demo"],
                capture_output=True, text=True)

    def test_cli_writes_both_languages_with_real_sha(self):
        spec_text = json.dumps(base_spec())
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "out"
            proc = self.run_cli(spec_text, out)
            self.assertEqual(proc.returncode, 0, proc.stderr)
            sha = hashlib.sha256(spec_text.encode()).hexdigest()
            self.assertIn(sha, (out / "python" / "client.py").read_text())
            self.assertIn(sha, (out / "go" / "client.go").read_text())

    def test_cli_invalid_spec_writes_nothing(self):
        spec = base_spec()
        del spec["paths"]["/status"]["get"]["operationId"]
        with tempfile.TemporaryDirectory() as tmp:
            out = Path(tmp) / "out"
            proc = self.run_cli(json.dumps(spec), out)
            self.assertEqual(proc.returncode, 2)
            self.assertIn("missing operationId", proc.stderr)
            self.assertFalse(out.exists())


if __name__ == "__main__":
    unittest.main()
