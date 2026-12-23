#!/usr/bin/env python3
"""Guilder OpenAPI (+ AsyncAPI WS) -> Go + Python + Rust native client converter.

Requirements: docs/REQUIREMENTS-CONVERTER-GO-PYTHON-2026-12-23.md
(CONV-GP-1.x, 2.3, 2.4, 3.x, 4.1, 4.2) and
docs/REQUIREMENTS-CONVERTER-RUST-2026-12-23.md (CONV-RS-1.x..5.x).
Mister Sho 2026-12-23: the under-layer client is NEVER hand-written;
this generator produces it (e.g. Hyperliquid), the generated crate is
published to crates.io for version management, and the Guilder client
connects the abstraction directly to the generated client. No
middleware/HAL layer anywhere.

Design, deliberately small:
  * Input: one OpenAPI 3.x YAML file (exchange-collection asset shape).
  * Output: one Go file (net/http), one Python file (urllib), and/or
    one publishable Rust crate (Cargo.toml + src/lib.rs, reqwest +
    serde_json). Go/Python are stdlib-only at runtime; PyYAML is a
    converter-time dependency only.
  * One method per operationId, typed path/query/header params,
    JSON body passthrough, raw JSON response passthrough (unknown enum
    values can never crash decode, CONV-GP-3.3).
  * Signing/auth lifecycle are NOT generated (CONV-GP-3.2); the
    generated client exposes an auth-header hook only.
  * Optional AsyncAPI 3 WebSocket spec (--ws-spec, Rust target only,
    CONV-RS-5.x): generates src/ws.rs in the same crate — connect,
    subscribe/unsubscribe, one typed helper per subscribe channel,
    raw JSON event passthrough, ping when the spec models it.
  * Provenance consts in every generated client: spec version, spec
    sha256, converter version. Constructor verifies a pinned expected
    sha256 and fails closed on mismatch (CONV-GP-3.1).
  * Deterministic: operations sorted by (path, method), no timestamps,
    no absolute paths in output. Same spec in = byte-identical out
    (CONV-GP-2.4).
  * Fail-closed, no output written, on: non-OpenAPI-3 spec, missing or
    duplicate operationId, duplicate generated method name, dangling or
    external $ref (CONV-GP-1.1/1.2/1.3). Both languages are generated
    in memory before any file is written.

Known spec quirk tolerated: a parameter whose `required` is not a bool
(Lighter aggregatedTrades carries description strings there) is treated
as optional. Only `required: true` (bool) makes a parameter required.
"""

from __future__ import annotations

import argparse
import hashlib
import keyword
import re
import sys
from dataclasses import dataclass, field
from pathlib import Path

import yaml

CONVERTER_VERSION = "0.3.0"
HTTP_METHODS = ("get", "put", "post", "delete", "patch", "head", "options", "trace")


class SpecError(Exception):
    """Invalid spec: converter fails closed and writes nothing."""


@dataclass
class Param:
    name: str  # wire name
    location: str  # path | query | header
    required: bool
    schema: dict = field(default_factory=dict)


@dataclass
class Operation:
    operation_id: str
    method: str
    path: str
    params: list  # list[Param], spec order, path-level merged
    has_body: bool
    body_required: bool
    summary: str = ""


# --------------------------------------------------------------------------
# Spec loading / validation
# --------------------------------------------------------------------------

def load_spec(raw: bytes) -> dict:
    try:
        spec = yaml.safe_load(raw)
    except yaml.YAMLError as exc:
        raise SpecError(f"spec is not valid YAML: {exc}") from exc
    if not isinstance(spec, dict):
        raise SpecError("spec root is not a mapping")
    version = str(spec.get("openapi", ""))
    if not version.startswith("3."):
        raise SpecError(f"expected OpenAPI 3.x spec, got openapi={version!r}")
    info = spec.get("info")
    if not isinstance(info, dict) or not info.get("version"):
        raise SpecError("spec missing info.version")
    if not isinstance(spec.get("paths"), dict) or not spec["paths"]:
        raise SpecError("spec missing paths")
    _check_refs(spec)
    return spec


def _check_refs(spec: dict) -> None:
    """Every $ref must be a local pointer that resolves (CONV-GP-1.3)."""
    refs: list[str] = []

    def walk(node):
        if isinstance(node, dict):
            for key, value in node.items():
                if key == "$ref":
                    refs.append(value)
                else:
                    walk(value)
        elif isinstance(node, list):
            for value in node:
                walk(value)

    walk(spec)
    for ref in refs:
        if not isinstance(ref, str) or not ref.startswith("#/"):
            raise SpecError(f"unsupported external $ref: {ref!r}")
        node = spec
        for part in ref[2:].split("/"):
            part = part.replace("~1", "/").replace("~0", "~")
            if not isinstance(node, dict) or part not in node:
                raise SpecError(f"dangling $ref: {ref}")
            node = node[part]


def _resolve(spec: dict, node):
    """Follow a local $ref chain; refs are pre-validated by _check_refs."""
    seen = set()
    while isinstance(node, dict) and "$ref" in node:
        ref = node["$ref"]
        if ref in seen:
            raise SpecError(f"circular $ref: {ref}")
        seen.add(ref)
        target = spec
        for part in ref[2:].split("/"):
            target = target[part.replace("~1", "/").replace("~0", "~")]
        node = target
    return node


def _clean_comment(text: str) -> str:
    """One-line, quote-free text safe for generated comments/docstrings."""
    return re.sub(r"\s+", " ", text.replace('"', "'").replace("\\", "/")).strip()


def collect_operations(spec: dict) -> list:
    operations: list[Operation] = []
    seen_ids: dict[str, str] = {}
    for path in sorted(spec["paths"]):
        item = spec["paths"][path]
        if not isinstance(item, dict):
            raise SpecError(f"path item for {path} is not a mapping")
        item = _resolve(spec, item)
        path_params = item.get("parameters") or []
        for method in HTTP_METHODS:
            if method not in item:
                continue
            op = item[method]
            if not isinstance(op, dict):
                raise SpecError(f"{method.upper()} {path} is not a mapping")
            op_id = op.get("operationId")
            if not op_id or not isinstance(op_id, str):
                raise SpecError(
                    f"missing operationId: {method.upper()} {path} (CONV-GP-1.2)"
                )
            if op_id in seen_ids:
                raise SpecError(
                    f"duplicate operationId {op_id!r}: {seen_ids[op_id]} and "
                    f"{method.upper()} {path} (CONV-GP-1.2)"
                )
            seen_ids[op_id] = f"{method.upper()} {path}"

            merged: dict[tuple, Param] = {}
            order: list[tuple] = []
            for raw_param in list(path_params) + list(op.get("parameters") or []):
                param = _resolve(spec, raw_param)
                if not isinstance(param, dict) or "name" not in param or "in" not in param:
                    raise SpecError(
                        f"{method.upper()} {path}: parameter missing name/in"
                    )
                if re.search(r'["`\\\s]', str(param["name"])):
                    raise SpecError(
                        f"{method.upper()} {path}: unsafe parameter name "
                        f"{param['name']!r}"
                    )
                if param["in"] not in ("path", "query", "header"):
                    raise SpecError(
                        f"{method.upper()} {path}: unsupported parameter "
                        f"location {param['in']!r} for {param['name']!r}"
                    )
                key = (param["name"], param["in"])
                if key not in merged:
                    order.append(key)
                merged[key] = Param(
                    name=str(param["name"]),
                    location=param["in"],
                    # Only bool true is required; see module docstring quirk.
                    required=param.get("required") is True,
                    schema=_resolve(spec, param.get("schema") or {}),
                )
            params = [merged[key] for key in order]
            # Path template placeholders must all be declared, and vice versa.
            placeholders = re.findall(r"\{([^}]+)\}", path)
            declared = [p.name for p in params if p.location == "path"]
            for name in placeholders:
                if name not in declared:
                    raise SpecError(
                        f"{method.upper()} {path}: path placeholder "
                        f"{{{name}}} has no declared path parameter"
                    )
            for param in params:
                if param.location == "path":
                    param.required = True

            body = op.get("requestBody")
            has_body = body is not None
            body_required = False
            if has_body:
                body = _resolve(spec, body)
                body_required = isinstance(body, dict) and body.get("required") is True

            operations.append(
                Operation(
                    operation_id=op_id,
                    method=method,
                    path=path,
                    params=params,
                    has_body=has_body,
                    body_required=body_required,
                    summary=_clean_comment(str(op.get("summary") or "")),
                )
            )
    if not operations:
        raise SpecError("spec contains no operations")
    # Generated names must not collide after sanitisation, either language.
    for lang, namer in (("python", py_method_name), ("go", go_method_name),
                        ("rust", rust_method_name)):
        seen: dict[str, str] = {}
        for op in operations:
            name = namer(op.operation_id)
            if name in seen:
                raise SpecError(
                    f"operationIds {seen[name]!r} and {op.operation_id!r} "
                    f"collide as {lang} method {name!r}"
                )
            seen[name] = op.operation_id
    return operations


# --------------------------------------------------------------------------
# Naming
# --------------------------------------------------------------------------

def _words(identifier: str) -> list:
    parts = re.split(r"[^0-9A-Za-z]+", identifier)
    words: list[str] = []
    for part in parts:
        if not part:
            continue
        part = re.sub(r"([A-Z]+)([A-Z][a-z])", r"\1_\2", part)
        part = re.sub(r"([a-z0-9])([A-Z])", r"\1_\2", part)
        words.extend(w for w in part.split("_") if w)
    return words


def py_method_name(operation_id: str) -> str:
    name = "_".join(w.lower() for w in _words(operation_id)) or "operation"
    if name[0].isdigit():
        name = "op_" + name
    if keyword.iskeyword(name):
        name += "_"
    return name


_PY_RESERVED = set(keyword.kwlist) | {"self", "body", "type", "filter", "format", "id"}


def py_param_name(wire_name: str) -> str:
    name = "_".join(w.lower() for w in _words(wire_name)) or "param"
    if name[0].isdigit():
        name = "p_" + name
    if name in _PY_RESERVED:
        name += "_"
    return name


def go_method_name(operation_id: str) -> str:
    name = "".join(w[:1].upper() + w[1:] for w in _words(operation_id)) or "Operation"
    if name[0].isdigit():
        name = "Op" + name
    return name


_GO_KEYWORDS = {
    "break", "case", "chan", "const", "continue", "default", "defer", "else",
    "fallthrough", "for", "func", "go", "goto", "if", "import", "interface",
    "map", "package", "range", "return", "select", "struct", "switch",
    "type", "var",
}


def go_field_name(wire_name: str) -> str:
    return go_method_name(wire_name)


def go_local_name(wire_name: str) -> str:
    words = _words(wire_name)
    if not words:
        return "param"
    name = words[0].lower() + "".join(w[:1].upper() + w[1:] for w in words[1:])
    if name[0].isdigit():
        name = "p" + name
    if name in _GO_KEYWORDS:
        name += "Param"
    return name


_RUST_KEYWORDS = {
    "as", "async", "await", "break", "const", "continue", "crate", "dyn",
    "else", "enum", "extern", "false", "fn", "for", "if", "impl", "in",
    "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return",
    "self", "Self", "static", "struct", "super", "trait", "true", "type",
    "unsafe", "use", "where", "while",
}


def rust_method_name(operation_id: str) -> str:
    name = "_".join(w.lower() for w in _words(operation_id)) or "operation"
    if name[0].isdigit():
        name = "op_" + name
    if name in _RUST_KEYWORDS:
        name += "_"
    return name


def rust_param_name(wire_name: str) -> str:
    name = "_".join(w.lower() for w in _words(wire_name)) or "param"
    if name[0].isdigit():
        name = "p_" + name
    if name in _RUST_KEYWORDS or name == "body":
        name += "_"
    return name


# --------------------------------------------------------------------------
# Types
# --------------------------------------------------------------------------

def _schema_type(spec: dict, schema, depth: int = 0) -> tuple:
    """Return (json_type, format, item_schema). Passthrough-safe."""
    if depth > 8 or not isinstance(schema, dict):
        return ("", "", {})
    schema = _resolve(spec, schema)
    if not isinstance(schema, dict):
        return ("", "", {})
    if any(k in schema for k in ("allOf", "oneOf", "anyOf")):
        return ("", "", {})
    json_type = schema.get("type", "")
    if isinstance(json_type, list):  # OpenAPI 3.1 nullable union etc.
        non_null = [t for t in json_type if t != "null"]
        json_type = non_null[0] if len(non_null) == 1 else ""
    fmt = str(schema.get("format", ""))
    items = schema.get("items") or {}
    return (str(json_type), fmt, items)


def py_type(spec: dict, schema) -> str:
    json_type, fmt, items = _schema_type(spec, schema)
    if json_type == "string":
        return "str"
    if json_type == "integer":
        return "int"
    if json_type == "number":
        return "float"
    if json_type == "boolean":
        return "bool"
    if json_type == "array":
        return f"list[{py_type(spec, items)}]"
    if json_type == "object":
        return "dict[str, Any]"
    return "Any"


_GO_INT = {
    "int8": "int8", "int16": "int16", "int32": "int32", "int64": "int64",
    "uint8": "uint8", "uint16": "uint16", "uint32": "uint32",
    "uint64": "uint64",
}


def go_type(spec: dict, schema) -> str:
    json_type, fmt, items = _schema_type(spec, schema)
    if json_type == "string":
        return "string"
    if json_type == "integer":
        return _GO_INT.get(fmt, "int64")
    if json_type == "number":
        return "float32" if fmt == "float" else "float64"
    if json_type == "boolean":
        return "bool"
    if json_type == "array":
        return f"[]{go_type(spec, items)}"
    if json_type == "object":
        return "map[string]any"
    return "any"


def _is_slice(go_t: str) -> bool:
    return go_t.startswith("[]")


_RUST_INT = {
    "int8": "i8", "int16": "i16", "int32": "i32", "int64": "i64",
    "uint8": "u8", "uint16": "u16", "uint32": "u32", "uint64": "u64",
}


def rust_type(spec: dict, schema) -> str:
    json_type, fmt, items = _schema_type(spec, schema)
    if json_type == "string":
        return "String"
    if json_type == "integer":
        return _RUST_INT.get(fmt, "i64")
    if json_type == "number":
        return "f32" if fmt == "float" else "f64"
    if json_type == "boolean":
        return "bool"
    if json_type == "array":
        return f"Vec<{rust_type(spec, items)}>"
    # object / unknown: raw JSON passthrough, never a decode crash.
    return "serde_json::Value"


def _is_vec(rust_t: str) -> bool:
    return rust_t.startswith("Vec<")


# --------------------------------------------------------------------------
# Python generation
# --------------------------------------------------------------------------

_PY_RUNTIME = '''\
class ApiError(Exception):
    """Non-2xx response. Body is kept raw; nothing is decoded away."""

    def __init__(self, status: int, body: str, headers: dict | None = None):
        super().__init__(f"HTTP {status}: {body[:200]}")
        self.status = status
        self.body = body
        self.headers = headers or {}


def _format_scalar(value: Any) -> str:
    if isinstance(value, bool):
        return "true" if value else "false"
    return str(value)


class Client:
    """Generated REST client. Stdlib only (urllib).

    base_url is required and explicit: this client never defaults to a
    mainnet endpoint. auth_headers is the auth hook (CONV-GP-3.2): a
    callable returning a mapping, or a plain mapping; signing itself is
    hand-written by the caller, never generated. transport is an
    injectable callable (method, url, headers, body_bytes, timeout) ->
    (status, headers, body_bytes) for tests; default is urllib.

    If expected_spec_sha256 is pinned and does not match SPEC_SHA256,
    construction fails closed (CONV-GP-3.1).
    """

    def __init__(
        self,
        base_url: str,
        *,
        auth_headers: Any = None,
        expected_spec_sha256: str | None = None,
        transport: Any = None,
        timeout: float = 30.0,
    ):
        if expected_spec_sha256 is not None and expected_spec_sha256 != SPEC_SHA256:
            raise ValueError(
                f"spec sha256 mismatch: pinned {expected_spec_sha256}, "
                f"generated from {SPEC_SHA256}; refusing to construct client"
            )
        if not base_url:
            raise ValueError("base_url is required (no default endpoint)")
        self.base_url = base_url.rstrip("/")
        self.auth_headers = auth_headers
        self.transport = transport
        self.timeout = timeout

    def _auth(self) -> dict:
        if self.auth_headers is None:
            return {}
        headers = self.auth_headers() if callable(self.auth_headers) else self.auth_headers
        return dict(headers or {})

    def _request(self, method, path, query, headers, body):
        url = self.base_url + path
        if query:
            url += "?" + urllib.parse.urlencode(query, doseq=True)
        final_headers = {"Accept": "application/json"}
        final_headers.update(self._auth())
        # Explicit params win over the hook, case-insensitively (HTTP
        # header names are case-insensitive; spec says "authorization",
        # hooks typically say "Authorization").
        for name, value in headers.items():
            for existing in [k for k in final_headers
                             if k.lower() == name.lower()]:
                del final_headers[existing]
            final_headers[name] = value
        body_bytes = None
        if body is not None:
            if isinstance(body, bytes):
                body_bytes = body
            elif isinstance(body, str):
                body_bytes = body.encode()
            else:
                body_bytes = json.dumps(body).encode()
                final_headers.setdefault("Content-Type", "application/json")
        if self.transport is not None:
            status, resp_headers, resp_body = self.transport(
                method, url, final_headers, body_bytes, self.timeout
            )
        else:
            request = urllib.request.Request(
                url, data=body_bytes, headers=final_headers, method=method
            )
            try:
                with urllib.request.urlopen(request, timeout=self.timeout) as resp:
                    status, resp_headers, resp_body = (
                        resp.status, dict(resp.headers), resp.read(),
                    )
            except urllib.error.HTTPError as exc:
                status, resp_headers, resp_body = (
                    exc.code, dict(exc.headers or {}), exc.read(),
                )
        text = resp_body.decode(errors="replace") if isinstance(resp_body, bytes) else str(resp_body)
        if not 200 <= status < 300:
            raise ApiError(status, text, resp_headers)
        if not text:
            return None
        try:
            return json.loads(text)
        except ValueError:
            return text
'''


def generate_python(spec: dict, spec_sha256: str) -> str:
    operations = collect_operations(spec)
    title = _clean_comment(str(spec["info"].get("title", "API")))
    lines = [
        "# Code generated by guilder converter "
        f"{CONVERTER_VERSION}. DO NOT EDIT.",
        f"# Source spec: {title} {spec['info']['version']} "
        f"(sha256 {spec_sha256})",
        "# Regenerate from the spec; hand edits will be overwritten.",
        '"""Generated REST client: one method per operationId, stdlib only.',
        "",
        "Responses are raw JSON passthrough (parsed, untyped): unknown",
        "fields and enum values never crash decode.",
        '"""',
        "",
        "from __future__ import annotations",
        "",
        "import json",
        "import urllib.error",
        "import urllib.parse",
        "import urllib.request",
        "from typing import Any",
        "",
        f"SPEC_VERSION = {str(spec['info']['version'])!r}",
        f"SPEC_SHA256 = {spec_sha256!r}",
        f"CONVERTER_VERSION = {CONVERTER_VERSION!r}",
        f"OPERATION_COUNT = {len(operations)}",
        "",
        "",
    ]
    lines.append(_PY_RUNTIME.rstrip("\n"))
    for op in operations:
        lines.append("")
        lines.extend(_py_method(spec, op))
    lines.append("")
    return "\n".join(lines)


def _py_method(spec: dict, op: Operation) -> list:
    required = [p for p in op.params if p.required]
    optional = [p for p in op.params if not p.required]
    args = ["self"]
    for param in required:
        args.append(f"{py_param_name(param.name)}: {py_type(spec, param.schema)}")
    if op.has_body and op.body_required:
        args.append("body: Any")
    for param in optional:
        args.append(
            f"{py_param_name(param.name)}: {py_type(spec, param.schema)} | None = None"
        )
    if op.has_body and not op.body_required:
        args.append("body: Any = None")
    if len(args) > 1:
        args.insert(1, "*")  # keyword-only params
    signature = ", ".join(args)
    doc = f"{op.method.upper()} {op.path} ({op.operation_id})"
    if op.summary:
        doc += f" — {op.summary}"
    body_lines = [f'        """{doc}"""']
    # Path construction with quoted placeholders.
    path_expr = _py_path_expr(op)
    body_lines.append(f"        path = {path_expr}")
    body_lines.append("        query: dict[str, Any] = {}")
    body_lines.append("        headers: dict[str, str] = {}")
    for param in op.params:
        if param.location == "path":
            continue
        local = py_param_name(param.name)
        target = "query" if param.location == "query" else "headers"
        if param.location == "query":
            assign = (
                f"query[{param.name!r}] = "
                f"[_format_scalar(v) for v in {local}] "
                f"if isinstance({local}, list) else _format_scalar({local})"
            )
        else:
            assign = (
                f"headers[{param.name!r}] = "
                f"','.join(_format_scalar(v) for v in {local}) "
                f"if isinstance({local}, list) else _format_scalar({local})"
            )
        if param.required:
            body_lines.append(f"        {assign}")
        else:
            body_lines.append(f"        if {local} is not None:")
            body_lines.append(f"            {assign}")
    body_arg = "body" if op.has_body else "None"
    body_lines.append(
        f"        return self._request({op.method.upper()!r}, path, query, "
        f"headers, {body_arg})"
    )
    return [
        f"    def {py_method_name(op.operation_id)}({signature}) -> Any:",
        *body_lines,
    ]


def _py_path_expr(op: Operation) -> str:
    parts = re.split(r"(\{[^}]+\})", op.path)
    exprs = []
    for part in parts:
        if part.startswith("{") and part.endswith("}"):
            local = py_param_name(part[1:-1])
            exprs.append(
                f"urllib.parse.quote(_format_scalar({local}), safe='')"
            )
        elif part:
            exprs.append(repr(part))
    return " + ".join(exprs) if exprs else "''"


# --------------------------------------------------------------------------
# Go generation (gofmt-clean by construction: tabs, aligned struct fields)
# --------------------------------------------------------------------------

_GO_RUNTIME = '''\
// AuthHeaderHook supplies auth headers per request. Signing itself is
// hand-written by the caller and never generated (CONV-GP-3.2).
type AuthHeaderHook func() (map[string]string, error)

// APIError is a non-2xx response. Body is kept raw.
type APIError struct {
\tStatusCode int
\tBody       string
}

func (e *APIError) Error() string {
\treturn fmt.Sprintf("HTTP %d: %s", e.StatusCode, e.Body)
}

// Client is a generated REST client (net/http only). BaseURL is required
// and explicit: this client never defaults to a mainnet endpoint.
type Client struct {
\tBaseURL     string
\tHTTPClient  *http.Client
\tAuthHeaders AuthHeaderHook
}

// NewClient fails closed when a pinned expectedSpecSHA256 does not match
// SpecSHA256 (CONV-GP-3.1). Pass "" to skip the pin check.
func NewClient(baseURL string, expectedSpecSHA256 string) (*Client, error) {
\tif expectedSpecSHA256 != "" && expectedSpecSHA256 != SpecSHA256 {
\t\treturn nil, fmt.Errorf("spec sha256 mismatch: pinned %s, generated from %s; refusing to construct client", expectedSpecSHA256, SpecSHA256)
\t}
\tif baseURL == "" {
\t\treturn nil, fmt.Errorf("baseURL is required (no default endpoint)")
\t}
\treturn &Client{BaseURL: strings.TrimRight(baseURL, "/"), HTTPClient: http.DefaultClient}, nil
}

func formatScalar(value any) string {
\tswitch v := value.(type) {
\tcase string:
\t\treturn v
\tcase bool:
\t\treturn strconv.FormatBool(v)
\tcase int8:
\t\treturn strconv.FormatInt(int64(v), 10)
\tcase int16:
\t\treturn strconv.FormatInt(int64(v), 10)
\tcase int32:
\t\treturn strconv.FormatInt(int64(v), 10)
\tcase int64:
\t\treturn strconv.FormatInt(v, 10)
\tcase uint8:
\t\treturn strconv.FormatUint(uint64(v), 10)
\tcase uint16:
\t\treturn strconv.FormatUint(uint64(v), 10)
\tcase uint32:
\t\treturn strconv.FormatUint(uint64(v), 10)
\tcase uint64:
\t\treturn strconv.FormatUint(v, 10)
\tcase float32:
\t\treturn strconv.FormatFloat(float64(v), 'g', -1, 32)
\tcase float64:
\t\treturn strconv.FormatFloat(v, 'g', -1, 64)
\tdefault:
\t\treturn fmt.Sprint(v)
\t}
}

// do performs one request and returns the raw JSON body passthrough:
// unknown fields and enum values never crash decode (CONV-GP-3.3).
// A dict/struct body is JSON-marshalled; []byte and string bodies pass
// through untouched.
func (c *Client) do(ctx context.Context, method string, path string, query url.Values, headers map[string]string, body any) (json.RawMessage, error) {
\tvar bodyReader io.Reader
\tcontentType := ""
\tif body != nil {
\t\tswitch v := body.(type) {
\t\tcase []byte:
\t\t\tbodyReader = bytes.NewReader(v)
\t\tcase string:
\t\t\tbodyReader = strings.NewReader(v)
\t\tdefault:
\t\t\tencoded, err := json.Marshal(v)
\t\t\tif err != nil {
\t\t\t\treturn nil, err
\t\t\t}
\t\t\tbodyReader = bytes.NewReader(encoded)
\t\t\tcontentType = "application/json"
\t\t}
\t}
\trequestURL := strings.TrimRight(c.BaseURL, "/") + path
\tif len(query) > 0 {
\t\trequestURL += "?" + query.Encode()
\t}
\treq, err := http.NewRequestWithContext(ctx, method, requestURL, bodyReader)
\tif err != nil {
\t\treturn nil, err
\t}
\treq.Header.Set("Accept", "application/json")
\tif c.AuthHeaders != nil {
\t\tauthHeaders, err := c.AuthHeaders()
\t\tif err != nil {
\t\t\treturn nil, err
\t\t}
\t\tfor name, value := range authHeaders {
\t\t\treq.Header.Set(name, value)
\t\t}
\t}
\tfor name, value := range headers {
\t\treq.Header.Set(name, value)
\t}
\tif contentType != "" && req.Header.Get("Content-Type") == "" {
\t\treq.Header.Set("Content-Type", contentType)
\t}
\thttpClient := c.HTTPClient
\tif httpClient == nil {
\t\thttpClient = http.DefaultClient
\t}
\tresp, err := httpClient.Do(req)
\tif err != nil {
\t\treturn nil, err
\t}
\tdefer resp.Body.Close()
\trespBody, err := io.ReadAll(resp.Body)
\tif err != nil {
\t\treturn nil, err
\t}
\tif resp.StatusCode < 200 || resp.StatusCode >= 300 {
\t\treturn nil, &APIError{StatusCode: resp.StatusCode, Body: string(respBody)}
\t}
\tif len(respBody) == 0 {
\t\treturn nil, nil
\t}
\treturn json.RawMessage(respBody), nil
}
'''


def generate_go(spec: dict, spec_sha256: str, package: str = "client") -> str:
    if not re.fullmatch(r"[a-z][a-z0-9_]*", package):
        raise SpecError(f"invalid Go package name: {package!r}")
    operations = collect_operations(spec)
    title = _clean_comment(str(spec["info"].get("title", "API")))
    consts = [
        ("SpecVersion", f'"{spec["info"]["version"]}"'),
        ("SpecSHA256", f'"{spec_sha256}"'),
        ("ConverterVersion", f'"{CONVERTER_VERSION}"'),
        ("OperationCount", str(len(operations))),
    ]
    width = max(len(name) for name, _ in consts)
    lines = [
        f"// Code generated by guilder converter {CONVERTER_VERSION}. DO NOT EDIT.",
        f"// Source spec: {title} {spec['info']['version']} (sha256 {spec_sha256})",
        "// Regenerate from the spec; hand edits will be overwritten.",
        "",
        f"// Package {package} is a generated REST client: one method per",
        "// operationId, stdlib only. Responses are raw JSON passthrough.",
        f"package {package}",
        "",
        "import (",
        '\t"bytes"',
        '\t"context"',
        '\t"encoding/json"',
        '\t"fmt"',
        '\t"io"',
        '\t"net/http"',
        '\t"net/url"',
        '\t"strconv"',
        '\t"strings"',
        ")",
        "",
        "// Provenance of this generated client (CONV-GP-3.1).",
        "const (",
    ]
    for name, value in consts:
        lines.append(f"\t{name.ljust(width)} = {value}")
    lines.append(")")
    lines.append("")
    lines.append(_GO_RUNTIME.rstrip("\n"))
    for op in operations:
        lines.append("")
        lines.extend(_go_method(spec, op))
    lines.append("")
    return "\n".join(lines)


def _go_method(spec: dict, op: Operation) -> list:
    method_name = go_method_name(op.operation_id)
    params_name = method_name + "Params"
    fields = []  # (field, type, tag, comment)
    for param in op.params:
        go_t = go_type(spec, param.schema)
        if not param.required and not _is_slice(go_t) and go_t != "any" \
                and not go_t.startswith("map["):
            go_t = "*" + go_t
        fields.append((go_field_name(param.name), go_t, param.name, param))
    if op.has_body:
        fields.append(("Body", "any", "-", None))

    lines = [
        f"// {params_name} holds the typed parameters for {method_name}.",
        f"// Required parameters are plain values; optional scalars are",
        f"// pointers (nil = omitted).",
        f"type {params_name} struct {{",
    ]
    if fields:
        name_w = max(len(f[0]) for f in fields)
        type_w = max(len(f[1]) for f in fields)
        for field_name, go_t, wire, _ in fields:
            tag = f'`json:"{wire}"`'
            lines.append(
                f"\t{field_name.ljust(name_w)} {go_t.ljust(type_w)} {tag}"
            )
    lines.append("}")
    lines.append("")
    summary = f" — {op.summary}" if op.summary else ""
    lines.append(
        f"// {method_name} calls {op.method.upper()} {op.path} "
        f"({op.operation_id}){summary}."
    )
    lines.append(
        f"func (c *Client) {method_name}(ctx context.Context, "
        f"params {params_name}) (json.RawMessage, error) {{"
    )
    lines.append(f"\tpath := {_go_path_expr(op)}")
    lines.append("\tquery := url.Values{}")
    lines.append("\theaders := map[string]string{}")
    for param in op.params:
        if param.location == "path":
            continue
        field_name = go_field_name(param.name)
        go_t = go_type(spec, param.schema)
        access = f"params.{field_name}"
        if param.location == "query":
            if _is_slice(go_t):
                lines.append(f"\tfor _, value := range {access} {{")
                lines.append(
                    f'\t\tquery.Add("{param.name}", formatScalar(value))'
                )
                lines.append("\t}")
            elif param.required:
                lines.append(
                    f'\tquery.Set("{param.name}", formatScalar({access}))'
                )
            elif go_t in ("any",) or go_t.startswith("map["):
                lines.append(f"\tif {access} != nil {{")
                lines.append(
                    f'\t\tquery.Set("{param.name}", formatScalar({access}))'
                )
                lines.append("\t}")
            else:
                lines.append(f"\tif {access} != nil {{")
                lines.append(
                    f'\t\tquery.Set("{param.name}", formatScalar(*{access}))'
                )
                lines.append("\t}")
        else:  # header
            if _is_slice(go_t):
                lines.append(f"\tif len({access}) > 0 {{")
                lines.append("\t\tvalues := make([]string, 0, len(" + access + "))")
                lines.append(f"\t\tfor _, value := range {access} {{")
                lines.append("\t\t\tvalues = append(values, formatScalar(value))")
                lines.append("\t\t}")
                lines.append(
                    f'\t\theaders["{param.name}"] = strings.Join(values, ",")'
                )
                lines.append("\t}")
            elif param.required:
                lines.append(
                    f'\theaders["{param.name}"] = formatScalar({access})'
                )
            elif go_t in ("any",) or go_t.startswith("map["):
                lines.append(f"\tif {access} != nil {{")
                lines.append(
                    f'\t\theaders["{param.name}"] = formatScalar({access})'
                )
                lines.append("\t}")
            else:
                lines.append(f"\tif {access} != nil {{")
                lines.append(
                    f'\t\theaders["{param.name}"] = formatScalar(*{access})'
                )
                lines.append("\t}")
    body_arg = "params.Body" if op.has_body else "nil"
    lines.append(
        f'\treturn c.do(ctx, "{op.method.upper()}", path, query, headers, {body_arg})'
    )
    lines.append("}")
    return lines


def _go_path_expr(op: Operation) -> str:
    parts = re.split(r"(\{[^}]+\})", op.path)
    exprs = []
    for part in parts:
        if part.startswith("{") and part.endswith("}"):
            field_name = go_field_name(part[1:-1])
            exprs.append(
                f"url.PathEscape(formatScalar(params.{field_name}))"
            )
        elif part:
            exprs.append(f'"{part}"')
    return " + ".join(exprs) if exprs else '""'


# --------------------------------------------------------------------------
# Rust generation (publishable crate: Cargo.toml + src/lib.rs)
# --------------------------------------------------------------------------

_RUST_RUNTIME = '''\
/// Errors returned by the generated client.
#[derive(Debug)]
pub enum Error {
    /// Pinned expected spec sha256 does not match `SPEC_SHA256`.
    SpecSha256Mismatch {
        /// The sha256 the caller pinned.
        expected: String,
        /// The sha256 this client was generated from.
        actual: &'static str,
    },
    /// `base_url` was empty; there is no default endpoint.
    EmptyBaseUrl,
    /// The auth header hook failed.
    Auth(String),
    /// A header name or value could not be encoded.
    InvalidHeader(String),
    /// The JSON request body could not be encoded.
    BodyEncode(String),
    /// Non-2xx response; the body is kept raw.
    Api {
        /// HTTP status code.
        status: u16,
        /// Raw response body.
        body: String,
    },
    /// Transport error from reqwest.
    Http(reqwest::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::SpecSha256Mismatch { expected, actual } => write!(
                f,
                "spec sha256 mismatch: pinned {expected}, generated from \
                 {actual}; refusing to construct client"
            ),
            Error::EmptyBaseUrl => {
                write!(f, "base_url is required (no default endpoint)")
            }
            Error::Auth(message) => write!(f, "auth header hook failed: {message}"),
            Error::InvalidHeader(message) => write!(f, "invalid header: {message}"),
            Error::BodyEncode(message) => {
                write!(f, "request body encode failed: {message}")
            }
            Error::Api { status, body } => write!(f, "HTTP {status}: {body}"),
            Error::Http(error) => write!(f, "http transport error: {error}"),
        }
    }
}

impl std::error::Error for Error {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Error::Http(error) => Some(error),
            _ => None,
        }
    }
}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        Error::Http(error)
    }
}

/// Supplies auth headers per request. Signing itself is hand-written by
/// the caller and never generated (CONV-RS-3.2).
pub type AuthHeaderHook = Arc<dyn Fn() -> Result<Vec<(String, String)>, Error> + Send + Sync>;

/// Generated REST client (reqwest + serde_json). `base_url` is required
/// and explicit: this client never defaults to a mainnet endpoint.
pub struct Client {
    base_url: String,
    http: reqwest::Client,
    auth_headers: Option<AuthHeaderHook>,
}

impl Client {
    /// Construct a client. Fails closed when a pinned
    /// `expected_spec_sha256` does not match `SPEC_SHA256`
    /// (CONV-RS-3.1); pass `None` to skip the pin check.
    pub fn new(
        base_url: impl Into<String>,
        expected_spec_sha256: Option<&str>,
    ) -> Result<Self, Error> {
        if let Some(expected) = expected_spec_sha256 {
            if expected != SPEC_SHA256 {
                return Err(Error::SpecSha256Mismatch {
                    expected: expected.to_string(),
                    actual: SPEC_SHA256,
                });
            }
        }
        let base_url = base_url.into();
        let base_url = base_url.trim_end_matches('/').to_string();
        if base_url.is_empty() {
            return Err(Error::EmptyBaseUrl);
        }
        Ok(Self {
            base_url,
            http: reqwest::Client::new(),
            auth_headers: None,
        })
    }

    /// Set the auth header hook (CONV-RS-3.2). Explicit header
    /// parameters win over hook headers.
    #[must_use]
    pub fn with_auth_headers(mut self, hook: AuthHeaderHook) -> Self {
        self.auth_headers = Some(hook);
        self
    }

    /// Replace the reqwest client (timeouts, proxies, test transports).
    #[must_use]
    pub fn with_http_client(mut self, http: reqwest::Client) -> Self {
        self.http = http;
        self
    }

    /// The explicit base URL this client was constructed with.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    async fn request(
        &self,
        method: reqwest::Method,
        path: &str,
        query: &[(String, String)],
        extra_headers: &[(String, String)],
        body: Option<&serde_json::Value>,
    ) -> Result<serde_json::Value, Error> {
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            reqwest::header::ACCEPT,
            reqwest::header::HeaderValue::from_static("application/json"),
        );
        if let Some(hook) = &self.auth_headers {
            for (name, value) in hook()? {
                insert_header(&mut headers, &name, &value)?;
            }
        }
        for (name, value) in extra_headers {
            insert_header(&mut headers, name, value)?;
        }
        if body.is_some() && !headers.contains_key(reqwest::header::CONTENT_TYPE) {
            headers.insert(
                reqwest::header::CONTENT_TYPE,
                reqwest::header::HeaderValue::from_static("application/json"),
            );
        }
        let mut request = self
            .http
            .request(method, format!("{}{}", self.base_url, path))
            .headers(headers)
            .query(query);
        if let Some(body) = body {
            let encoded =
                serde_json::to_vec(body).map_err(|error| Error::BodyEncode(error.to_string()))?;
            request = request.body(encoded);
        }
        let response = request.send().await?;
        let status = response.status();
        let text = response.text().await?;
        if !status.is_success() {
            return Err(Error::Api {
                status: status.as_u16(),
                body: text,
            });
        }
        if text.is_empty() {
            return Ok(serde_json::Value::Null);
        }
        // Raw JSON passthrough: unknown fields and enum values never
        // crash decode (CONV-RS-3.3); non-JSON bodies pass as strings.
        match serde_json::from_str(&text) {
            Ok(value) => Ok(value),
            Err(_) => Ok(serde_json::Value::String(text)),
        }
    }
}

fn insert_header(
    headers: &mut reqwest::header::HeaderMap,
    name: &str,
    value: &str,
) -> Result<(), Error> {
    let name = reqwest::header::HeaderName::from_bytes(name.as_bytes())
        .map_err(|error| Error::InvalidHeader(error.to_string()))?;
    let value = reqwest::header::HeaderValue::from_str(value)
        .map_err(|error| Error::InvalidHeader(error.to_string()))?;
    headers.insert(name, value);
    Ok(())
}

'''

# Helpers are emitted only when an operation uses them, so a spec with
# no parameters (e.g. Hyperliquid) generates no dead code.
_RUST_FORMAT_SCALAR = '''\
fn format_scalar<T: fmt::Display>(value: &T) -> String {
    value.to_string()
}
'''

_RUST_PERCENT_ENCODE = '''\
fn percent_encode(value: &str) -> String {
    let mut encoded = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                encoded.push(byte as char);
            }
            _ => {
                encoded.push_str(&format!("%{byte:02X}"));
            }
        }
    }
    encoded
}
'''


def _toml_string(value: str) -> str:
    return '"' + value.replace("\\", "\\\\").replace('"', '\\"') + '"'


def generate_rust_lib(spec: dict, spec_sha256: str, ws: bool = False) -> str:
    operations = collect_operations(spec)
    title = _clean_comment(str(spec["info"].get("title", "API")))
    if ws:
        doc_lines = [
            "//! Generated REST + WebSocket client: one async method per",
            "//! REST `operationId`, WebSocket client in [`ws`].",
            "//!",
            "//! Responses and WS events are raw JSON passthrough",
            "//! (`serde_json::Value`): unknown fields and enum values",
            "//! never crash decode. Signing and auth-token lifecycle",
            "//! are NOT generated; the REST client exposes an auth",
            "//! header hook only.",
        ]
    else:
        doc_lines = [
            "//! Generated REST client: one async method per `operationId`.",
            "//!",
            "//! Responses are raw JSON passthrough (`serde_json::Value`):",
            "//! unknown fields and enum values never crash decode. Signing,",
            "//! auth-token lifecycle and WebSocket are NOT generated; the",
            "//! client exposes an auth header hook only.",
        ]
    lines = [
        f"// Code generated by guilder converter {CONVERTER_VERSION}. DO NOT EDIT.",
        f"// Source spec: {title} {spec['info']['version']} (sha256 {spec_sha256})",
        "// Regenerate from the spec; hand edits will be overwritten.",
        "",
        *doc_lines,
        "",
        "use std::fmt;",
        "use std::sync::Arc;",
        "",
        "/// Spec version this client was generated from (CONV-RS-3.1).",
        f"pub const SPEC_VERSION: &str = {_toml_string(str(spec['info']['version']))};",
        "/// Sha256 of the spec this client was generated from (CONV-RS-3.1).",
        f"pub const SPEC_SHA256: &str = {_toml_string(spec_sha256)};",
        "/// Converter version that generated this client (CONV-RS-3.1).",
        f"pub const CONVERTER_VERSION: &str = {_toml_string(CONVERTER_VERSION)};",
        "/// Number of operations (methods) in this client.",
        f"pub const OPERATION_COUNT: usize = {len(operations)};",
        "",
    ]
    if ws:
        lines.extend([
            "/// Generated WebSocket client (AsyncAPI spec, CONV-RS-5.x).",
            "pub mod ws;",
            "",
        ])
    lines.append(_RUST_RUNTIME.rstrip("\n"))
    if any(op.params for op in operations):
        lines.append("")
        lines.append(_RUST_FORMAT_SCALAR.rstrip("\n"))
    if any(p.location == "path" for op in operations for p in op.params):
        lines.append("")
        lines.append(_RUST_PERCENT_ENCODE.rstrip("\n"))
    lines.append("")
    lines.append("impl Client {")
    for index, op in enumerate(operations):
        if index:
            lines.append("")
        lines.extend(_rust_method(spec, op))
    lines.append("}")
    lines.append("")
    return "\n".join(lines)


def _rust_method(spec: dict, op: Operation) -> list:
    args = ["&self"]
    for param in op.params:
        rust_t = rust_type(spec, param.schema)
        if not param.required:
            rust_t = f"Option<{rust_t}>"
        args.append(f"{rust_param_name(param.name)}: {rust_t}")
    if op.has_body:
        body_t = "serde_json::Value" if op.body_required \
            else "Option<serde_json::Value>"
        args.append(f"body: {body_t}")
    name = rust_method_name(op.operation_id)
    summary = op.summary.replace("[", "\\[").replace("]", "\\]")
    doc = f"    /// {op.method.upper()} {op.path} (`{op.operation_id}`)"
    if summary:
        doc += f" — {summary}"
    if not doc.endswith("."):
        doc += "."
    lines = [doc]
    signature = f"    pub async fn {name}({', '.join(args)})" \
                " -> Result<serde_json::Value, Error> {"
    if len(signature) <= 100:
        lines.append(signature)
    else:
        lines.append(f"    pub async fn {name}(")
        for arg in args:
            lines.append(f"        {arg},")
        lines.append("    ) -> Result<serde_json::Value, Error> {")
    path_line, path_arg = _rust_path_line(op)
    lines.append(path_line)
    query_pushes = [p for p in op.params if p.location == "query"]
    header_pushes = [p for p in op.params if p.location == "header"]
    lines.append(
        "        let mut query: Vec<(String, String)> = Vec::new();"
        if query_pushes else
        "        let query: Vec<(String, String)> = Vec::new();"
    )
    lines.append(
        "        let mut headers: Vec<(String, String)> = Vec::new();"
        if header_pushes else
        "        let headers: Vec<(String, String)> = Vec::new();"
    )
    for param in query_pushes:
        lines.extend(_rust_push(spec, param, "query"))
    for param in header_pushes:
        lines.extend(_rust_push(spec, param, "headers"))
    if not op.has_body:
        body_arg = "None"
    elif op.body_required:
        body_arg = "Some(&body)"
    else:
        body_arg = "body.as_ref()"
    call = (f"        self.request(reqwest::Method::{op.method.upper()}, "
            f"{path_arg}, &query, &headers, {body_arg})")
    if len(call) <= 100:
        lines.append(call)
        lines.append("            .await")
    else:
        lines.append("        self.request(")
        lines.append(f"            reqwest::Method::{op.method.upper()},")
        lines.append(f"            {path_arg},")
        lines.append("            &query,")
        lines.append("            &headers,")
        lines.append(f"            {body_arg},")
        lines.append("        )")
        lines.append("        .await")
    lines.append("    }")
    return lines


def _rust_push(spec: dict, param: Param, target: str) -> list:
    local = rust_param_name(param.name)
    is_vec = _is_vec(rust_type(spec, param.schema))
    wire = _toml_string(param.name)
    if is_vec:
        inner = [
            f"            {target}.push(({wire}.to_string(), "
            "format_scalar(value)));",
        ]
        if param.required:
            return [f"        for value in &{local} {{", *inner, "        }"]
        return [
            f"        if let Some({local}) = &{local} {{",
            f"            for value in {local} {{",
            f"                {target}.push(({wire}.to_string(), "
            "format_scalar(value)));",
            "            }",
            "        }",
        ]
    if param.required:
        return [
            f"        {target}.push(({wire}.to_string(), "
            f"format_scalar(&{local})));"
        ]
    return [
        f"        if let Some({local}) = &{local} {{",
        f"            {target}.push(({wire}.to_string(), "
        f"format_scalar({local})));",
        "        }",
    ]


def _rust_path_line(op: Operation) -> tuple:
    parts = re.split(r"(\{[^}]+\})", op.path)
    if not any(part.startswith("{") for part in parts):
        return f"        let path = {_toml_string(op.path)};", "path"
    fmt = ""
    exprs = []
    for part in parts:
        if part.startswith("{") and part.endswith("}"):
            fmt += "{}"
            local = rust_param_name(part[1:-1])
            exprs.append(f"percent_encode(&format_scalar(&{local}))")
        else:
            fmt += part.replace("{", "{{").replace("}", "}}")
    line = f"        let path = format!({_toml_string(fmt)}, {', '.join(exprs)});"
    return line, "&path"


def generate_rust_cargo_toml(spec: dict, spec_sha256: str, crate_name: str,
                             crate_version: str, ws_spec: dict = None,
                             ws_spec_sha256: str = None) -> str:
    if not re.fullmatch(r"[A-Za-z][A-Za-z0-9_-]*", crate_name):
        raise SpecError(f"invalid Rust crate name: {crate_name!r}")
    if not re.fullmatch(r"\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?", crate_version):
        raise SpecError(f"invalid Rust crate version: {crate_version!r}")
    title = _clean_comment(str(spec["info"].get("title", "API")))
    ws = ws_spec is not None
    description = (
        f"Generated {title} REST + WebSocket client (exchange-collection "
        "OpenAPI + AsyncAPI converter; do not edit)"
        if ws else
        f"Generated {title} REST client (exchange-collection OpenAPI "
        "converter; do not edit)"
    )
    lines = [
        f"# Code generated by guilder converter {CONVERTER_VERSION}. DO NOT EDIT.",
        f"# Source spec: {title} {spec['info']['version']} (sha256 {spec_sha256})",
    ]
    if ws:
        ws_title = _clean_comment(str(ws_spec["info"].get("title", "API")))
        lines.append(
            f"# WS source spec: {ws_title} {ws_spec['info']['version']} "
            f"(sha256 {ws_spec_sha256})")
    lines.extend([
        "# Regenerate from the spec; hand edits will be overwritten.",
        "",
        "[package]",
        f"name = {_toml_string(crate_name)}",
        f"version = {_toml_string(crate_version)}",
        'edition = "2021"',
        'license = "MIT"',
        f"description = {_toml_string(description)}",
        'repository = "https://github.com/kanekoshoyu/guilder"',
        'keywords = ["generated-client", "openapi", "asyncapi", '
        '"websocket"]' if ws else
        'keywords = ["generated-client", "openapi", "rest-client"]',
        'categories = ["api-bindings"]',
        "",
        "# Standalone generated crate: never a member of a surrounding",
        "# workspace, so it publishes and versions on its own.",
        "[workspace]",
        "",
        "[dependencies]",
        'reqwest = { version = "0.12", default-features = false, '
        'features = ["rustls-tls"] }',
        'serde_json = "1"',
    ])
    if ws:
        # WS runtime deps only when a WS spec was given (CONV-RS-5.3).
        # tokio-tungstenite 0.29 matches client/ in this repo; rustls
        # roots match the REST client's TLS stack.
        lines.extend([
            'futures-util = "0.3"',
            'tokio = { version = "1", features = ["io-util", "net"] }',
            'tokio-tungstenite = { version = "0.29", '
            'features = ["rustls-tls-webpki-roots"] }',
        ])
    lines.extend([
        "",
        "# Only for hand-written smoke examples/tests beside the",
        "# generated crate; not a runtime dependency of the client.",
        "[dev-dependencies]",
        'tokio = { version = "1", features = ["rt-multi-thread", "macros", "time"] }',
        "",
    ])
    return "\n".join(lines)


def generate_rust_crate(spec: dict, spec_sha256: str, crate_name: str,
                        crate_version: str = "0.1.0",
                        ws_spec: dict = None,
                        ws_spec_sha256: str = None) -> dict:
    """Return {relative path: content} for a publishable Rust crate.

    With ws_spec (parsed AsyncAPI 3), also emits src/ws.rs and the WS
    runtime dependencies; without it, output is REST-only as before.
    """
    crate = {
        "Cargo.toml": generate_rust_cargo_toml(
            spec, spec_sha256, crate_name, crate_version,
            ws_spec=ws_spec, ws_spec_sha256=ws_spec_sha256),
        "src/lib.rs": generate_rust_lib(
            spec, spec_sha256, ws=ws_spec is not None),
    }
    if ws_spec is not None:
        crate["src/ws.rs"] = generate_rust_ws(ws_spec, ws_spec_sha256)
    return crate


# --------------------------------------------------------------------------
# AsyncAPI 3 WebSocket generation (Rust target only, CONV-RS-5.x)
# --------------------------------------------------------------------------

@dataclass
class WsChannel:
    name: str  # channel key in the spec
    address: str  # channel address (wire channel name)
    subscription_type: str = None  # None = not a subscribe channel
    required_fields: list = field(default_factory=list)


def load_ws_spec(raw: bytes) -> dict:
    """Load + validate an AsyncAPI 3 spec; fail closed, no output."""
    try:
        spec = yaml.safe_load(raw)
    except yaml.YAMLError as exc:
        raise SpecError(f"ws spec is not valid YAML: {exc}") from exc
    if not isinstance(spec, dict):
        raise SpecError("ws spec root is not a mapping")
    version = str(spec.get("asyncapi", ""))
    if not version.startswith("3."):
        raise SpecError(f"expected AsyncAPI 3.x ws spec, got asyncapi={version!r}")
    info = spec.get("info")
    if not isinstance(info, dict) or not info.get("version"):
        raise SpecError("ws spec missing info.version")
    channels = spec.get("channels")
    if not isinstance(channels, dict) or not channels:
        raise SpecError("ws spec missing channels")
    _check_refs(spec)  # dangling/external $ref = fail closed (CONV-RS-5.1)
    collect_ws_channels(spec)  # structural validation, name collisions
    ws_servers(spec)  # server URL validation
    return spec


def _subscribe_payload(spec: dict, channel: dict):
    """Return (payload, subscription_schema) for a subscribe message."""
    for message in (channel.get("messages") or {}).values():
        message = _resolve(spec, message)
        if not isinstance(message, dict):
            continue
        payload = _resolve(spec, message.get("payload") or {})
        if not isinstance(payload, dict):
            continue
        props = payload.get("properties") or {}
        method_enum = (props.get("method") or {}).get("enum") or []
        if "subscribe" in method_enum and "subscription" in props:
            subscription = _resolve(spec, props["subscription"])
            return payload, subscription if isinstance(subscription, dict) else {}
    return None, None


def collect_ws_channels(spec: dict) -> list:
    channels: list[WsChannel] = []
    seen_helpers: dict[str, str] = {}
    for name in sorted(spec["channels"]):
        channel = _resolve(spec, spec["channels"][name])
        if not isinstance(channel, dict):
            raise SpecError(f"ws channel {name!r} is not a mapping")
        address = channel.get("address", name)
        if not isinstance(address, str) or not address:
            raise SpecError(f"ws channel {name!r} has no valid address")
        messages = channel.get("messages")
        if messages is not None and not isinstance(messages, dict):
            raise SpecError(f"ws channel {name!r} messages is not a mapping")
        payload, subscription = _subscribe_payload(spec, channel)
        subscription_type = None
        required_fields: list = []
        if payload is not None:
            # Subscription discriminator: the subscription schema's
            # `type` enum wins (e.g. userEvents channel address "user"
            # still subscribes with type "userEvents"); address is the
            # fallback when the schema does not pin one value.
            type_schema = (subscription.get("properties") or {}).get("type") or {}
            type_enum = type_schema.get("enum") or []
            subscription_type = str(type_enum[0]) if len(type_enum) == 1 else address
            required_fields = [str(f) for f in (subscription.get("required") or [])]
            helper = "subscribe_" + rust_method_name(name)
            if helper in seen_helpers:
                raise SpecError(
                    f"ws channels {seen_helpers[helper]!r} and {name!r} "
                    f"collide as rust helper {helper!r}"
                )
            seen_helpers[helper] = name
        channels.append(WsChannel(
            name=str(name), address=address,
            subscription_type=subscription_type,
            required_fields=required_fields))
    if not any(c.subscription_type for c in channels):
        raise SpecError("ws spec has no subscribe channel "
                        "(method enum subscribe + subscription payload)")
    return channels


def ws_servers(spec: dict) -> list:
    """[(server_name, ws_url)] sorted by name; fail closed on bad shape."""
    servers = spec.get("servers") or {}
    if not isinstance(servers, dict):
        raise SpecError("ws spec servers is not a mapping")
    result = []
    seen_consts: dict[str, str] = {}
    for name in sorted(servers):
        server = _resolve(spec, servers[name])
        if not isinstance(server, dict):
            raise SpecError(f"ws server {name!r} is not a mapping")
        protocol = str(server.get("protocol", ""))
        host = str(server.get("host", ""))
        pathname = str(server.get("pathname", "") or "")
        if protocol not in ("ws", "wss"):
            raise SpecError(
                f"ws server {name!r}: unsupported protocol {protocol!r}")
        if not host or "{" in host or "{" in pathname:
            raise SpecError(
                f"ws server {name!r}: missing host or templated "
                "host/pathname (variables not generated)")
        if pathname and not pathname.startswith("/"):
            pathname = "/" + pathname
        const = "WS_SERVER_" + "_".join(
            w.upper() for w in _words(str(name))) or "WS_SERVER"
        if const in seen_consts:
            raise SpecError(
                f"ws servers {seen_consts[const]!r} and {name!r} "
                f"collide as const {const!r}")
        seen_consts[const] = name
        result.append((str(name), f"{protocol}://{host}{pathname}", const))
    return result


def ws_ping_method(spec: dict):
    """The ping method string when the spec models a ping message."""
    for name in sorted(spec["channels"]):
        channel = _resolve(spec, spec["channels"][name])
        if not isinstance(channel, dict):
            continue
        for message in (channel.get("messages") or {}).values():
            message = _resolve(spec, message)
            if not isinstance(message, dict):
                continue
            payload = _resolve(spec, message.get("payload") or {})
            if not isinstance(payload, dict):
                continue
            method_enum = ((payload.get("properties") or {})
                           .get("method") or {}).get("enum") or []
            if method_enum == ["ping"]:
                return "ping"
    return None


_RUST_WS_RUNTIME = r'''
/// Errors returned by the generated WebSocket client.
#[derive(Debug)]
pub enum WsError {
    /// Pinned expected WS spec sha256 does not match `WS_SPEC_SHA256`.
    WsSpecSha256Mismatch {
        /// The sha256 the caller pinned.
        expected: String,
        /// The sha256 this client was generated from.
        actual: &'static str,
    },
    /// `ws_url` was empty; there is no default endpoint.
    EmptyWsUrl,
    /// A subscription argument was not a JSON object, or its `type`
    /// field disagreed with the channel helper it was passed to.
    InvalidSubscription(String),
    /// Proxy environment was set but not a supported `http://` proxy,
    /// or the proxy CONNECT tunnel failed.
    Proxy(String),
    /// Transport error from tokio-tungstenite.
    Transport(String),
}

impl fmt::Display for WsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WsError::WsSpecSha256Mismatch { expected, actual } => write!(
                f,
                "ws spec sha256 mismatch: pinned {expected}, generated \
                 from {actual}; refusing to connect"
            ),
            WsError::EmptyWsUrl => {
                write!(f, "ws_url is required (no default endpoint)")
            }
            WsError::InvalidSubscription(message) => {
                write!(f, "invalid subscription: {message}")
            }
            WsError::Proxy(message) => write!(f, "proxy error: {message}"),
            WsError::Transport(message) => {
                write!(f, "websocket transport error: {message}")
            }
        }
    }
}

impl std::error::Error for WsError {}

type WsStream =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// Generated WebSocket client. `ws_url` is required and explicit:
/// pass one of the `WS_SERVER_*` consts or your own URL; this client
/// never defaults to a mainnet endpoint. Events are raw JSON
/// passthrough (`serde_json::Value`): unknown channels, fields and
/// enum values never crash decode. No signing/auth is generated;
/// public subscribe channels need none, user channels carry the user
/// address inside the subscription object itself.
pub struct WsClient {
    stream: WsStream,
}

impl WsClient {
    /// Connect to `ws_url`. Fails closed when a pinned
    /// `expected_ws_spec_sha256` does not match `WS_SPEC_SHA256`;
    /// pass `None` to skip the pin check.
    ///
    /// tokio-tungstenite ignores proxy environment variables, so when
    /// `HTTPS_PROXY`/`https_proxy` (wss) or `HTTP_PROXY`/`http_proxy`
    /// (ws) is set and the host is not in `NO_PROXY`, the connection
    /// is tunnelled through that HTTP CONNECT proxy; otherwise it
    /// connects directly.
    pub async fn connect(
        ws_url: &str,
        expected_ws_spec_sha256: Option<&str>,
    ) -> Result<Self, WsError> {
        if let Some(expected) = expected_ws_spec_sha256 {
            if expected != WS_SPEC_SHA256 {
                return Err(WsError::WsSpecSha256Mismatch {
                    expected: expected.to_string(),
                    actual: WS_SPEC_SHA256,
                });
            }
        }
        if ws_url.is_empty() {
            return Err(WsError::EmptyWsUrl);
        }
        let stream = match proxy_for(ws_url)? {
            Some(proxy) => connect_via_proxy(ws_url, &proxy).await?,
            None => tokio_tungstenite::connect_async(ws_url)
                .await
                .map(|(stream, _response)| stream)
                .map_err(|error| WsError::Transport(error.to_string()))?,
        };
        Ok(Self { stream })
    }

    /// Send one raw JSON message.
    pub async fn send_json(&mut self, message: serde_json::Value) -> Result<(), WsError> {
        self.stream
            .send(Message::Text(message.to_string().into()))
            .await
            .map_err(|error| WsError::Transport(error.to_string()))
    }

    /// Subscribe with a raw subscription object:
    /// `{"method":"subscribe","subscription":<subscription>}`.
    /// Prefer the per-channel `subscribe_*` helpers, which pin the
    /// subscription `type` from the spec.
    pub async fn subscribe(&mut self, subscription: serde_json::Value) -> Result<(), WsError> {
        self.send_json(serde_json::json!({
            "method": "subscribe",
            "subscription": subscription,
        }))
        .await
    }

    /// Unsubscribe with the same subscription object used to subscribe.
    pub async fn unsubscribe(&mut self, subscription: serde_json::Value) -> Result<(), WsError> {
        self.send_json(serde_json::json!({
            "method": "unsubscribe",
            "subscription": subscription,
        }))
        .await
    }

    /// Next event as raw JSON passthrough. `Ok(None)` means the
    /// server closed the connection. Non-JSON text frames pass
    /// through as JSON strings; protocol ping/pong/frame messages
    /// are handled internally and never returned.
    pub async fn next_event(&mut self) -> Result<Option<serde_json::Value>, WsError> {
        loop {
            match self.stream.next().await {
                None => return Ok(None),
                Some(Err(error)) => {
                    return Err(WsError::Transport(error.to_string()));
                }
                Some(Ok(Message::Text(text))) => {
                    return Ok(Some(match serde_json::from_str(text.as_str()) {
                        Ok(value) => value,
                        Err(_) => serde_json::Value::String(text.to_string()),
                    }));
                }
                Some(Ok(Message::Binary(bytes))) => {
                    if let Ok(value) = serde_json::from_slice(&bytes) {
                        return Ok(Some(value));
                    }
                }
                Some(Ok(Message::Ping(_))) => {
                    // Tungstenite queues the pong; flush it out.
                    let _ = self.stream.flush().await;
                }
                Some(Ok(Message::Pong(_) | Message::Frame(_))) => {}
                Some(Ok(Message::Close(_))) => return Ok(None),
            }
        }
    }

    /// Close the connection gracefully.
    pub async fn close(&mut self) -> Result<(), WsError> {
        self.stream
            .close(None)
            .await
            .map_err(|error| WsError::Transport(error.to_string()))
    }
}

fn subscription_message(
    method: &str,
    subscription_type: &str,
    mut subscription: serde_json::Value,
) -> Result<serde_json::Value, WsError> {
    let object = subscription.as_object_mut().ok_or_else(|| {
        WsError::InvalidSubscription(format!(
            "subscription for {subscription_type} must be a JSON object"
        ))
    })?;
    if let Some(existing) = object.get("type") {
        if existing.as_str() != Some(subscription_type) {
            return Err(WsError::InvalidSubscription(format!(
                "subscription type {existing} does not match channel \
                 helper type {subscription_type:?}"
            )));
        }
    }
    object.insert(
        "type".to_string(),
        serde_json::Value::String(subscription_type.to_string()),
    );
    Ok(serde_json::json!({
        "method": method,
        "subscription": subscription,
    }))
}

struct ProxyAddr {
    host_port: String,
    auth: Option<String>,
}

fn proxy_for(ws_url: &str) -> Result<Option<ProxyAddr>, WsError> {
    let (scheme, rest) = ws_url
        .split_once("://")
        .ok_or_else(|| WsError::Transport(format!("unsupported ws url {ws_url}")))?;
    let authority = rest.split('/').next().unwrap_or_default();
    let host = authority
        .rsplit_once('@')
        .map_or(authority, |(_userinfo, host)| host)
        .split(':')
        .next()
        .unwrap_or_default();
    let no_proxy = std::env::var("NO_PROXY")
        .or_else(|_| std::env::var("no_proxy"))
        .unwrap_or_default();
    if no_proxy.split(',').any(|entry| {
        let entry = entry.trim().trim_start_matches('.');
        entry == "*" || (!entry.is_empty() && (host == entry || host.ends_with(entry)))
    }) {
        return Ok(None);
    }
    let keys: &[&str] = match scheme {
        "wss" => &["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"],
        "ws" => &["HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"],
        _ => return Err(WsError::Transport(format!("unsupported ws url {ws_url}"))),
    };
    for key in keys {
        if let Ok(raw) = std::env::var(key) {
            if raw.is_empty() {
                continue;
            }
            return parse_proxy(&raw).map(Some).ok_or_else(|| {
                WsError::Proxy(format!(
                    "{key} is set but is not a supported \
                     http://[user:pass@]host:port proxy"
                ))
            });
        }
    }
    Ok(None)
}

/// Parse `http://[user:pass@]host:port` (the only proxy shape supported).
fn parse_proxy(raw: &str) -> Option<ProxyAddr> {
    let rest = raw.strip_prefix("http://")?;
    let rest = rest.trim_end_matches('/');
    let (auth, host_port) = match rest.rsplit_once('@') {
        Some((auth, host_port)) => (Some(auth.to_string()), host_port),
        None => (None, rest),
    };
    if host_port.is_empty() || !host_port.contains(':') {
        return None;
    }
    Some(ProxyAddr {
        host_port: host_port.to_string(),
        auth,
    })
}

fn base64(input: &[u8]) -> String {
    const TABLE: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for chunk in input.chunks(3) {
        let bytes = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let value = (u32::from(bytes[0]) << 16) | (u32::from(bytes[1]) << 8) | u32::from(bytes[2]);
        for index in 0..4 {
            if index <= chunk.len() {
                out.push(TABLE[((value >> (18 - 6 * index)) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

async fn connect_via_proxy(ws_url: &str, proxy: &ProxyAddr) -> Result<WsStream, WsError> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let (scheme, rest) = ws_url
        .split_once("://")
        .ok_or_else(|| WsError::Transport(format!("unsupported ws url {ws_url}")))?;
    let authority = rest.split('/').next().unwrap_or_default();
    let authority = if authority.contains(':') {
        authority.to_string()
    } else {
        let port = if scheme == "wss" { 443 } else { 80 };
        format!("{authority}:{port}")
    };
    let mut tcp = tokio::net::TcpStream::connect(&proxy.host_port)
        .await
        .map_err(|error| WsError::Proxy(format!("proxy connect {}: {error}", proxy.host_port)))?;
    let mut request = format!("CONNECT {authority} HTTP/1.1\r\nHost: {authority}\r\n");
    if let Some(auth) = &proxy.auth {
        request.push_str(&format!(
            "Proxy-Authorization: Basic {}\r\n",
            base64(auth.as_bytes())
        ));
    }
    request.push_str("\r\n");
    tcp.write_all(request.as_bytes())
        .await
        .map_err(|error| WsError::Proxy(format!("proxy CONNECT write: {error}")))?;
    let mut buffer = Vec::new();
    let mut byte = [0_u8; 1];
    while !buffer.ends_with(b"\r\n\r\n") && buffer.len() < 8192 {
        let read = tcp
            .read(&mut byte)
            .await
            .map_err(|error| WsError::Proxy(format!("proxy CONNECT read: {error}")))?;
        if read == 0 {
            break;
        }
        buffer.push(byte[0]);
    }
    let head = String::from_utf8_lossy(&buffer);
    if !head.starts_with("HTTP/1.1 200") && !head.starts_with("HTTP/1.0 200") {
        return Err(WsError::Proxy(format!(
            "proxy CONNECT rejected: {}",
            head.lines().next().unwrap_or_default()
        )));
    }
    let (stream, _response) = if scheme == "wss" {
        tokio_tungstenite::client_async_tls(ws_url, tcp)
            .await
            .map_err(|error| WsError::Transport(error.to_string()))?
    } else {
        tokio_tungstenite::client_async(ws_url, tokio_tungstenite::MaybeTlsStream::Plain(tcp))
            .await
            .map_err(|error| WsError::Transport(error.to_string()))?
    };
    Ok(stream)
}
'''


def generate_rust_ws(spec: dict, ws_spec_sha256: str) -> str:
    channels = collect_ws_channels(spec)
    servers = ws_servers(spec)
    ping = ws_ping_method(spec)
    title = _clean_comment(str(spec["info"].get("title", "API")))
    subscribe_channels = [c for c in channels if c.subscription_type]
    lines = [
        f"// Code generated by guilder converter {CONVERTER_VERSION}. DO NOT EDIT.",
        f"// Source spec: {title} {spec['info']['version']} "
        f"(sha256 {ws_spec_sha256})",
        "// Regenerate from the spec; hand edits will be overwritten.",
        "",
        "//! Generated WebSocket client from the AsyncAPI spec: one",
        "//! `subscribe_*`/`unsubscribe_*` helper per subscribe channel,",
        "//! raw JSON event passthrough (`serde_json::Value`). Typed",
        "//! payload structs are NOT generated in v1; signing/auth is",
        "//! NOT generated either.",
        "",
        "use std::fmt;",
        "",
        "use futures_util::{SinkExt, StreamExt};",
        "use tokio_tungstenite::tungstenite::Message;",
        "",
        "/// WS spec version this client was generated from (CONV-RS-5.2).",
        f"pub const WS_SPEC_VERSION: &str = "
        f"{_toml_string(str(spec['info']['version']))};",
        "/// Sha256 of the WS spec this client was generated from (CONV-RS-5.2).",
        f"pub const WS_SPEC_SHA256: &str = {_toml_string(ws_spec_sha256)};",
        "/// Number of channels in the WS spec (subscribe + control).",
        f"pub const WS_CHANNEL_COUNT: usize = {len(channels)};",
        "/// Channel addresses in the WS spec, sorted.",
        "pub const WS_CHANNELS: &[&str] = &[",
    ]
    for channel in channels:
        lines.append(f"    {_toml_string(channel.address)},")
    lines.append("];")
    for server_name, url, const in servers:
        lines.append("")
        lines.append(
            f"/// WS server `{_clean_comment(server_name)}` from the spec. "
            "Passing it to")
        lines.append("/// `WsClient::connect` is the caller's explicit choice;")
        lines.append("/// nothing connects to it by default.")
        lines.append(f"pub const {const}: &str = {_toml_string(url)};")
    lines.append(_RUST_WS_RUNTIME.rstrip("\n"))
    lines.append("")
    lines.append("impl WsClient {")
    first = True
    for channel in subscribe_channels:
        for method in ("subscribe", "unsubscribe"):
            if not first:
                lines.append("")
            first = False
            helper = f"{method}_{rust_method_name(channel.name)}"
            required = [f for f in channel.required_fields if f != "type"]
            doc = (f"    /// {method.capitalize()} channel "
                   f"`{channel.address}` (subscription type "
                   f"`{channel.subscription_type}`")
            if required:
                doc += "; required subscription fields: " + ", ".join(
                    f"`{f}`" for f in required)
            doc += "). The `type` field is pinned from the spec."
            lines.append(doc)
            signature = (f"    pub async fn {helper}(&mut self, "
                         "subscription: serde_json::Value) "
                         "-> Result<(), WsError> {")
            if len(signature) <= 100:  # rustfmt-clean by construction
                lines.append(signature)
            else:
                lines.append(f"    pub async fn {helper}(")
                lines.append("        &mut self,")
                lines.append("        subscription: serde_json::Value,")
                lines.append("    ) -> Result<(), WsError> {")
            call = (f"subscription_message({_toml_string(method)}, "
                    f"{_toml_string(channel.subscription_type)}, "
                    "subscription)?;")
            if len("        let message = " + call) <= 100:
                lines.append("        let message = " + call)
            elif len("            " + call) <= 100:
                lines.append("        let message =")
                lines.append("            " + call)
            else:
                lines.append("        let message = subscription_message(")
                lines.append(f"            {_toml_string(method)},")
                lines.append(
                    f"            {_toml_string(channel.subscription_type)},")
                lines.append("            subscription,")
                lines.append("        )?;")
            lines.append("        self.send_json(message).await")
            lines.append("    }")
    if ping:
        if not first:
            lines.append("")
        lines.append(
            "    /// Application-level ping from the spec "
            f"(`{{\"method\":\"{ping}\"}}`);")
        lines.append("    /// the pong arrives as a normal event.")
        lines.append("    pub async fn ping(&mut self) -> Result<(), WsError> {")
        lines.append(
            f"        self.send_json(serde_json::json!({{\"method\": "
            f"{_toml_string(ping)}}})).await")
        lines.append("    }")
    lines.append("}")
    lines.append("")
    return "\n".join(lines)


# --------------------------------------------------------------------------
# CLI
# --------------------------------------------------------------------------

def convert(spec_path: Path, out_dir: Path, go_package: str,
            languages: list, rust_crate: str = None,
            rust_crate_version: str = "0.1.0",
            ws_spec_path: Path = None) -> dict:
    raw = spec_path.read_bytes()
    spec_sha256 = hashlib.sha256(raw).hexdigest()
    spec = load_spec(raw)
    ws_spec = None
    ws_spec_sha256 = None
    if ws_spec_path is not None:
        if "rust" not in languages:
            raise SpecError(
                "--ws-spec requires the rust target (AsyncAPI WebSocket "
                "generation is Rust-only, CONV-RS-5.1)")
        ws_raw = ws_spec_path.read_bytes()
        ws_spec_sha256 = hashlib.sha256(ws_raw).hexdigest()
        ws_spec = load_ws_spec(ws_raw)
    # Generate everything in memory first: invalid spec = no output.
    outputs: dict[Path, str] = {}
    if "go" in languages:
        outputs[out_dir / "go" / "client.go"] = generate_go(
            spec, spec_sha256, package=go_package
        )
    if "python" in languages:
        outputs[out_dir / "python" / "client.py"] = generate_python(
            spec, spec_sha256
        )
    if "rust" in languages:
        if not rust_crate:
            raise SpecError(
                "rust target requires --rust-crate <name> (publishable "
                "crate name, CONV-RS-2.1)"
            )
        for rel_path, content in generate_rust_crate(
                spec, spec_sha256, rust_crate, rust_crate_version,
                ws_spec=ws_spec,
                ws_spec_sha256=ws_spec_sha256).items():
            outputs[out_dir / "rust" / rel_path] = content
    for path, content in outputs.items():
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(content, encoding="utf-8", newline="\n")
    return {
        "spec_version": str(spec["info"]["version"]),
        "spec_sha256": spec_sha256,
        "operations": len(collect_operations(spec)),
        "ws_spec_version": (str(ws_spec["info"]["version"])
                            if ws_spec is not None else None),
        "ws_spec_sha256": ws_spec_sha256,
        "ws_channels": (len(collect_ws_channels(ws_spec))
                        if ws_spec is not None else None),
        "written": [str(p) for p in outputs],
    }


def main(argv=None) -> int:
    parser = argparse.ArgumentParser(
        description="OpenAPI 3 YAML (+ optional AsyncAPI 3 WS YAML) "
                    "-> Go + Python + Rust clients"
    )
    parser.add_argument("spec", type=Path, help="OpenAPI 3.x YAML file")
    parser.add_argument("--ws-spec", type=Path, default=None,
                        help="AsyncAPI 3.x WebSocket YAML file; Rust "
                             "target only, writes rust/src/ws.rs")
    parser.add_argument("--out", type=Path, required=True,
                        help="output dir; writes go/client.go, "
                             "python/client.py and/or "
                             "rust/{Cargo.toml,src/lib.rs[,src/ws.rs]}")
    parser.add_argument("--go-package", default="client")
    parser.add_argument("--languages", default="go,python",
                        help="comma list subset of go,python,rust")
    parser.add_argument("--rust-crate", default=None,
                        help="publishable Rust crate name; implies the "
                             "rust language target")
    parser.add_argument("--rust-crate-version", default="0.1.0",
                        help="version for the generated Rust crate")
    args = parser.parse_args(argv)
    languages = [part.strip() for part in args.languages.split(",") if part.strip()]
    if not languages or any(
            lang not in ("go", "python", "rust") for lang in languages):
        parser.error("--languages must be a subset of go,python,rust")
    if args.rust_crate and "rust" not in languages:
        languages.append("rust")
    if "rust" in languages and not args.rust_crate:
        parser.error("rust language target requires --rust-crate <name>")
    if args.ws_spec and "rust" not in languages:
        parser.error("--ws-spec requires the rust target "
                     "(--languages rust --rust-crate <name>)")
    try:
        result = convert(args.spec, args.out, args.go_package, languages,
                         rust_crate=args.rust_crate,
                         rust_crate_version=args.rust_crate_version,
                         ws_spec_path=args.ws_spec)
    except (SpecError, OSError) as exc:
        print(f"convert: error: {exc}", file=sys.stderr)
        return 2
    print(
        f"converted {result['operations']} operations "
        f"(spec {result['spec_version']}, sha256 {result['spec_sha256']})"
    )
    if result["ws_channels"] is not None:
        print(
            f"converted {result['ws_channels']} ws channels "
            f"(ws spec {result['ws_spec_version']}, "
            f"sha256 {result['ws_spec_sha256']})"
        )
    for path in result["written"]:
        print(f"  wrote {path}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
