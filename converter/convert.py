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
  * One method per operationId, typed path/query/header params.
    Go/Python: JSON body + raw JSON response passthrough. Rust:
    typed serde payloads (src/models.rs, src/ws_models.rs) wherever
    the spec carries a schema -- discriminated info/exchange bodies
    and WS messages included -- with unknown enum values and unknown
    fields preserved, never a decode crash; raw Value only where
    the spec has no schema.
  * Signing: generated for the Rust target only when the spec (or a
    --signing-descriptor overlay) carries a complete structured
    x-signing descriptor for a known scheme
    (hyperliquid-eip712-msgpack-phantom-agent -> src/signing.rs).
    An absent/incomplete x-signing generates no signing code and is
    never invented from prose; the auth-header hook remains.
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

CONVERTER_VERSION = "0.6.0"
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
    body_schema: dict = None  # requestBody JSON schema node, if modelled
    response_schema: dict = None  # 2xx JSON schema node, if modelled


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


def _json_schema(spec: dict, container):
    """JSON schema node from a requestBody/response container, or None."""
    if not isinstance(container, dict):
        return None
    content = container.get("content") or {}
    if not isinstance(content, dict):
        return None
    for media in ("application/json", "*/*"):
        entry = content.get(media)
        if isinstance(entry, dict) and isinstance(entry.get("schema"), dict):
            return entry["schema"]
    for entry in content.values():
        if isinstance(entry, dict) and isinstance(entry.get("schema"), dict):
            return entry["schema"]
    return None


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
            body_schema = None
            if has_body:
                body = _resolve(spec, body)
                body_required = isinstance(body, dict) and body.get("required") is True
                body_schema = _json_schema(spec, body)
            response_schema = None
            responses = op.get("responses") or {}
            for status in sorted(responses, key=str):
                if str(status).startswith("2") or status == "default":
                    response_schema = _json_schema(
                        spec, _resolve(spec, responses[status]))
                    if response_schema is not None:
                        break

            operations.append(
                Operation(
                    operation_id=op_id,
                    method=method,
                    path=path,
                    params=params,
                    has_body=has_body,
                    body_required=body_required,
                    summary=_clean_comment(str(op.get("summary") or "")),
                    body_schema=body_schema,
                    response_schema=response_schema,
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
    /// The response could not be decoded into the typed model.
    Decode(String),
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
            Error::Decode(message) => {
                write!(f, "response decode failed: {message}")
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

/// Supplies auth headers per request. Body signing, when the spec
/// carries a complete structured `x-signing` descriptor, is generated
/// in the `signing` module; otherwise it stays with the caller.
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

    /// Raw JSON request passthrough: typed response unions can lose
    /// fields when a spec schema diverges from the wire (e.g.
    /// tuple-shaped responses modelled as objects); callers that
    /// decode venue payloads themselves use this so no field is
    /// silently dropped by a scored union decode.
    pub async fn request_raw(
        &self,
        method: &str,
        path: &str,
        body: Option<&serde_json::Value>,
    ) -> Result<serde_json::Value, Error> {
        let method = reqwest::Method::from_bytes(method.as_bytes())
            .map_err(|error| Error::BodyEncode(error.to_string()))?;
        self.request(method, path, &[], &[], body).await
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


# --------------------------------------------------------------------------
# Rust typed payload models (serde) from OpenAPI/AsyncAPI schemas
#
# Every components/schemas entry becomes a Rust type; inline schemas
# (operation bodies/responses, WS channel payloads, nested properties)
# become named types too. Unknown enum values are preserved
# (Known(..) / Unknown(..)), unknown object fields land in a flattened
# `extra` map, and oneOf/anyOf unions are score-dispatched so
# overlapping variants (e.g. Hyperliquid /info responses, all-optional
# objects) decode to the best-matching variant, falling back to
# Unknown(serde_json::Value) -- never a decode crash. Raw Value is
# used only where the spec carries no schema at all.
# --------------------------------------------------------------------------

def rust_type_name(identifier: str) -> str:
    name = "".join(w[:1].upper() + w[1:] for w in _words(str(identifier)))
    if not name:
        name = "Schema"
    if name[0].isdigit():
        name = "Schema" + name
    if name in _RUST_KEYWORDS:
        name += "Type"
    return name


def _rust_field_name(wire_name: str, taken: set) -> str:
    name = "_".join(w.lower() for w in _words(wire_name))
    if not name:
        name = "field"
    if name[0].isdigit():
        name = "field_" + name
    if name in _RUST_KEYWORDS or name == "extra":
        name += "_"
    if name in taken:
        # e.g. wire "t" and "T", or "a" and "A": keep both, distinctly.
        suffix = "_upper" if wire_name[:1].isupper() else "_2"
        candidate = name + suffix
        counter = 2
        while candidate in taken:
            counter += 1
            candidate = f"{name}_{counter}"
        name = candidate
    taken.add(name)
    return name


def _rust_variant_name(value, taken: set) -> str:
    name = rust_type_name(str(value))
    if name in ("Known", "Unknown"):
        name += "Value"
    candidate = name
    counter = 2
    while candidate in taken:
        candidate = f"{name}{counter}"
        counter += 1
    taken.add(candidate)
    return candidate


def _is_nullable(schema) -> bool:
    if not isinstance(schema, dict):
        return False
    if schema.get("nullable") is True:
        return True
    json_type = schema.get("type")
    return isinstance(json_type, list) and "null" in json_type


def _merged_object_schema(spec: dict, schema: dict):
    """Merge allOf object parts into one object schema, or None."""
    properties: dict = {}
    required: list = []
    additional = None
    for part in schema.get("allOf") or []:
        part = _resolve(spec, part)
        if not isinstance(part, dict):
            return None
        if "allOf" in part:
            part = _merged_object_schema(spec, part)
            if part is None:
                return None
        if part.get("type") not in (None, "object") and "properties" not in part:
            return None
        for key, value in (part.get("properties") or {}).items():
            properties[key] = value
        for key in part.get("required") or []:
            if key not in required:
                required.append(key)
        if isinstance(part.get("additionalProperties"), dict):
            additional = part["additionalProperties"]
    merged = {"type": "object", "properties": properties, "required": required}
    if additional is not None:
        merged["additionalProperties"] = additional
    return merged


@dataclass
class _ModelDef:
    name: str
    schema: dict
    kind: str = ""  # struct | enum | union | alias
    fields: list = field(default_factory=list)  # (wire, rust, type, attrs)
    variants: list = field(default_factory=list)  # (variant, type, schema)
    discriminator: list = field(default_factory=list)  # (wire, variant, type)
    enum_values: list = field(default_factory=list)
    alias_target: str = ""
    expanded: bool = False


class RustModels:
    """Registry + renderer for one spec's typed payload models."""

    def __init__(self, spec: dict):
        self.spec = spec
        self.defs: dict[str, _ModelDef] = {}
        self.order: list[str] = []
        self._ref_names: dict[str, str] = {}

    # -- registration ---------------------------------------------------
    def _claim(self, hint: str, schema: dict) -> str:
        base = rust_type_name(hint)
        name = base
        counter = 2
        while name in self.defs and self.defs[name].schema is not schema:
            name = f"{base}{counter}"
            counter += 1
        if name not in self.defs:
            self.defs[name] = _ModelDef(name=name, schema=schema)
            self.order.append(name)
        return name

    def register_components(self) -> None:
        schemas = ((self.spec.get("components") or {}).get("schemas") or {})
        for schema_name, schema in schemas.items():
            if isinstance(schema, dict):
                name = self._claim(schema_name, schema)
                self._ref_names[schema_name] = name

    def register_named(self, hint: str, schema) -> str:
        """Register an inline schema under a hint name; return type name."""
        if not isinstance(schema, dict) or not schema:
            return "serde_json::Value"
        if "$ref" in schema:
            return self.type_expr(schema, hint)
        return self._claim(hint, schema)

    def type_expr(self, schema, hint: str) -> str:
        """Rust type for a schema node, registering inline types."""
        if not isinstance(schema, dict) or not schema:
            return "serde_json::Value"
        if "$ref" in schema:
            ref = str(schema["$ref"])
            schema_name = ref.rsplit("/", 1)[-1].replace("~1", "/") \
                .replace("~0", "~")
            if schema_name not in self._ref_names:
                target = _resolve(self.spec, schema)
                if isinstance(target, dict):
                    self._ref_names[schema_name] = self._claim(
                        schema_name, target)
                else:
                    return "serde_json::Value"
            return self._ref_names[schema_name]
        if _is_nullable(schema):
            inner = {k: v for k, v in schema.items() if k != "nullable"}
            if isinstance(inner.get("type"), list):
                non_null = [t for t in inner["type"] if t != "null"]
                if len(non_null) == 1:
                    inner = dict(inner, type=non_null[0])
                else:
                    inner = dict(inner)
                    del inner["type"]
            inner_t = self.type_expr(inner, hint)
            if inner_t.startswith("Option<"):
                return inner_t
            return f"Option<{inner_t}>"
        if "enum" in schema or "const" in schema:
            return self._claim(hint, schema)
        if "oneOf" in schema or "anyOf" in schema:
            return self._claim(hint, schema)
        if "allOf" in schema:
            if _merged_object_schema(self.spec, schema) is not None:
                return self._claim(hint, schema)
            parts = schema.get("allOf") or []
            if len(parts) == 1:
                return self.type_expr(parts[0], hint)
            return "serde_json::Value"
        json_type = schema.get("type")
        if isinstance(json_type, list):
            non_null = [t for t in json_type if t != "null"]
            if len(non_null) == 1:
                return self.type_expr(dict(schema, type=non_null[0]), hint)
            return "serde_json::Value"
        if json_type == "string":
            return "String"
        if json_type == "integer":
            return _RUST_INT.get(str(schema.get("format", "")), "i64")
        if json_type == "number":
            return "f32" if schema.get("format") == "float" else "f64"
        if json_type == "boolean":
            return "bool"
        if json_type == "array":
            prefix = schema.get("prefixItems")
            if isinstance(prefix, list) and prefix and "items" not in schema:
                parts = [
                    self.type_expr(item, f"{hint}Item{index}")
                    for index, item in enumerate(prefix)
                ]
                return "(" + ", ".join(parts) + ")"
            item_t = self.type_expr(schema.get("items") or {}, f"{hint}Item")
            return f"Vec<{item_t}>"
        if json_type == "object" or "properties" in schema:
            return self._claim(hint, schema)
        return "serde_json::Value"

    # -- expansion ------------------------------------------------------
    def expand_all(self) -> None:
        index = 0
        while index < len(self.order):
            definition = self.defs[self.order[index]]
            index += 1
            if not definition.expanded:
                definition.expanded = True
                self._expand(definition)
        self._box_recursive_fields()

    def _expand(self, definition: _ModelDef) -> None:
        schema = definition.schema
        name = definition.name
        if "enum" in schema or "const" in schema:
            values = schema.get("enum")
            if values is None:
                values = [schema.get("const")]
            if values and all(isinstance(v, str) for v in values):
                definition.kind = "enum"
                definition.enum_values = list(values)
            else:
                # Non-string enums: raw passthrough, unknown preserved.
                definition.kind = "alias"
                definition.alias_target = "serde_json::Value"
            return
        if "oneOf" in schema or "anyOf" in schema:
            definition.kind = "union"
            taken: set = set()
            variants = schema.get("oneOf") or schema.get("anyOf") or []
            for index, variant in enumerate(variants):
                if isinstance(variant, dict) and "$ref" in variant:
                    type_t = self.type_expr(variant, f"{name}Variant{index}")
                    variant_name = _rust_variant_name(type_t, taken)
                else:
                    hint = f"{name}Variant{index}"
                    type_t = self.type_expr(variant, hint)
                    if type_t == "serde_json::Value":
                        type_t = self._claim(hint, variant) \
                            if isinstance(variant, dict) and variant \
                            else type_t
                    variant_name = _rust_variant_name(
                        type_t.split("<")[0].rsplit("::", 1)[-1], taken)
                definition.variants.append((variant_name, type_t, variant))
            return
        if "allOf" in schema:
            merged = _merged_object_schema(self.spec, schema)
            if merged is not None:
                schema = merged
            else:
                definition.kind = "alias"
                definition.alias_target = "serde_json::Value"
                return
        json_type = schema.get("type")
        if json_type == "object" or "properties" in schema:
            properties = schema.get("properties") or {}
            additional = schema.get("additionalProperties")
            if not properties and isinstance(additional, dict) and additional:
                definition.kind = "alias"
                value_t = self.type_expr(additional, f"{name}Value")
                definition.alias_target = f"BTreeMap<String, {value_t}>"
                return
            definition.kind = "struct"
            required = set(schema.get("required") or [])
            taken = set()
            for wire, prop_schema in properties.items():
                rust_name = _rust_field_name(str(wire), taken)
                hint = name + rust_type_name(str(wire))
                type_t = self.type_expr(prop_schema, hint)
                attrs = []
                if rust_name != wire:
                    attrs.append(f'rename = {_toml_string(str(wire))}')
                if wire not in required:
                    if not type_t.startswith("Option<"):
                        type_t = f"Option<{type_t}>"
                    attrs.extend([
                        "default",
                        'skip_serializing_if = "Option::is_none"',
                    ])
                elif _is_nullable(prop_schema) and \
                        not type_t.startswith("Option<"):
                    type_t = f"Option<{type_t}>"
                    attrs.append("default")
                definition.fields.append((str(wire), rust_name, type_t, attrs))
            return
        # Array / primitive / free-form component schema: type alias.
        definition.kind = "alias"
        if schema:
            definition.alias_target = self.type_expr(
                {k: v for k, v in schema.items()
                 if k not in ("description", "example", "examples")},
                f"{name}Inner")
            if definition.alias_target == name:
                definition.alias_target = "serde_json::Value"
        else:
            definition.alias_target = "serde_json::Value"

    def _box_recursive_fields(self) -> None:
        structs = {n: d for n, d in self.defs.items() if d.kind == "struct"}

        def direct_target(type_t: str):
            inner = type_t
            if inner.startswith("Option<") and inner.endswith(">"):
                inner = inner[len("Option<"):-1]
            return inner if inner in structs else None

        edges = {
            n: {t for _w, _r, type_t, _a in d.fields
                if (t := direct_target(type_t)) is not None}
            for n, d in structs.items()
        }

        def reaches(start: str, goal: str) -> bool:
            seen, stack = set(), [start]
            while stack:
                node = stack.pop()
                if node == goal:
                    return True
                if node not in seen:
                    seen.add(node)
                    stack.extend(edges.get(node, ()))
            return False

        for name, definition in structs.items():
            new_fields = []
            for wire, rust_name, type_t, attrs in definition.fields:
                target = direct_target(type_t)
                if target is not None and reaches(target, name):
                    if type_t.startswith("Option<"):
                        type_t = f"Option<Box<{target}>>"
                    else:
                        type_t = f"Box<{target}>"
                new_fields.append((wire, rust_name, type_t, attrs))
            definition.fields = new_fields

    def _defaultable(self) -> set:
        defaultable: set = set()
        changed = True
        while changed:
            changed = False
            for name in self.order:
                if name in defaultable:
                    continue
                definition = self.defs[name]
                if definition.kind in ("enum", "union"):
                    defaultable.add(name)
                    changed = True
                elif definition.kind == "struct" and all(
                        self._type_defaultable(type_t, defaultable)
                        for _w, _r, type_t, _a in definition.fields):
                    defaultable.add(name)
                    changed = True
                elif definition.kind == "alias" and self._type_defaultable(
                        definition.alias_target, defaultable):
                    defaultable.add(name)
                    changed = True
        return defaultable

    @staticmethod
    def _type_defaultable(type_t: str, defaultable: set) -> bool:
        if type_t.startswith(("Option<", "Vec<", "BTreeMap<")):
            return True
        if type_t in ("String", "bool", "serde_json::Value",
                      "i8", "i16", "i32", "i64", "u8", "u16", "u32",
                      "u64", "f32", "f64"):
            return True
        if type_t.startswith("Box<") and type_t.endswith(">"):
            return type_t[4:-1] in defaultable
        if type_t.startswith("("):
            return True
        return type_t in defaultable

    # -- scoring (union dispatch) ---------------------------------------
    def _score_lines(self, schema, var: str, indent: str, depth: int,
                     seen: frozenset, counter: list) -> list:
        lines: list = []
        if depth > 3 or not isinstance(schema, dict) or not schema:
            return lines
        if "$ref" in schema:
            ref = str(schema["$ref"])
            if ref in seen:
                return lines
            return self._score_lines(
                _resolve(self.spec, schema), var, indent, depth,
                seen | {ref}, counter)
        if "oneOf" in schema or "anyOf" in schema:
            variants = schema.get("oneOf") or schema.get("anyOf") or []
            counter[0] += 1
            best = f"best_{counter[0]}"
            lines.append(f"{indent}let mut {best} = i64::MIN;")
            for variant in variants:
                nested = self._score_lines(
                    variant, var, indent + "    ", depth + 1, seen, counter)
                lines.append(f"{indent}{{")
                if nested:
                    lines.append(f"{indent}    let mut score = 0_i64;")
                    lines.extend(nested)
                    lines.append(f"{indent}    {best} = {best}.max(score);")
                else:
                    lines.append(f"{indent}    {best} = {best}.max(0);")
                lines.append(f"{indent}}}")
            lines.append(f"{indent}score += {best}.max(-1000);")
            return lines
        if "allOf" in schema:
            merged = _merged_object_schema(self.spec, schema)
            if merged is not None:
                return self._score_lines(
                    merged, var, indent, depth, seen, counter)
            return lines
        if "enum" in schema or "const" in schema:
            values = schema.get("enum") or [schema.get("const")]
            if all(isinstance(v, str) for v in values):
                joined = " | ".join(_toml_string(v) for v in values)
                lines.append(
                    f"{indent}match {var}.as_str() {{")
                arm = f"{indent}    Some({joined}) => score += 50,"
                if len(arm) <= 100:
                    lines.append(arm)
                else:
                    lines.append(f"{indent}    Some({joined}) => {{")
                    lines.append(f"{indent}        score += 50")
                    lines.append(f"{indent}    }}")
                lines.append(f"{indent}    Some(_) => score -= 50,")
                lines.append(f"{indent}    None => score -= 1000,")
                lines.append(f"{indent}}}")
            return lines
        json_type = schema.get("type")
        if isinstance(json_type, list):
            non_null = [t for t in json_type if t != "null"]
            if len(non_null) == 1:
                return self._score_lines(
                    dict(schema, type=non_null[0]), var, indent, depth,
                    seen, counter)
            return lines
        if json_type == "object" or "properties" in schema:
            properties = schema.get("properties") or {}
            required = schema.get("required") or []
            counter[0] += 1
            obj = f"obj_{counter[0]}"
            if not properties and not required:
                return [
                    f"{indent}if {var}.is_object() {{",
                    f"{indent}    score += 5;",
                    f"{indent}}} else {{",
                    f"{indent}    score -= 1000;",
                    f"{indent}}}",
                ]
            lines.append(f"{indent}if let Some({obj}) = {var}.as_object() {{")
            inner = indent + "    "
            for wire in properties:
                lines.append(
                    f"{inner}if {obj}.contains_key({_toml_string(str(wire))}) {{")
                lines.append(f"{inner}    score += 10;")
                lines.append(f"{inner}}}")
            for wire in required:
                lines.append(
                    f"{inner}if !{obj}.contains_key({_toml_string(str(wire))}) {{")
                lines.append(f"{inner}    score -= 50;")
                lines.append(f"{inner}}}")
            for wire, prop_schema in properties.items():
                nested = self._prop_score_lines(
                    str(wire), prop_schema, obj, inner, depth, seen, counter)
                lines.extend(nested)
            lines.append(f"{indent}}} else {{")
            lines.append(f"{indent}    score -= 1000;")
            lines.append(f"{indent}}}")
            return lines
        if json_type == "array":
            counter[0] += 1
            arr = f"arr_{counter[0]}"
            first = f"first_{counter[0]}"
            lines.append(f"{indent}if let Some({arr}) = {var}.as_array() {{")
            lines.append(f"{indent}    score += 5;")
            item_schema = schema.get("items")
            if isinstance(item_schema, dict) and item_schema:
                nested = self._score_lines(
                    item_schema, first, indent + "        ", depth + 1,
                    seen, counter)
                if nested:
                    lines.append(
                        f"{indent}    if let Some({first}) = {arr}.first() {{")
                    lines.extend(nested)
                    lines.append(f"{indent}    }}")
            lines.append(f"{indent}}} else {{")
            lines.append(f"{indent}    score -= 1000;")
            lines.append(f"{indent}}}")
            return lines
        check = {"string": "is_string", "integer": "is_number",
                 "number": "is_number", "boolean": "is_boolean"}.get(
                     str(json_type))
        if check:
            lines.append(f"{indent}if {var}.{check}() {{")
            lines.append(f"{indent}    score += 5;")
            lines.append(f"{indent}}} else {{")
            lines.append(f"{indent}    score -= 1000;")
            lines.append(f"{indent}}}")
        return lines

    def _prop_score_lines(self, wire, prop_schema, obj, indent, depth,
                          seen, counter) -> list:
        if not isinstance(prop_schema, dict):
            return []
        resolved = _resolve(self.spec, prop_schema)
        if not isinstance(resolved, dict):
            return []
        # Unpinned discriminator (type/channel/method declared but
        # no enum/example in the spec, e.g. Hyperliquid
        # SpotMetaAndAssetCtxsRequest.type): presence is weak
        # evidence -- an unmodelled discriminator value must fall
        # back to Unknown, not match the unpinned variant.
        if wire in ("type", "channel", "method") and \
                "enum" not in resolved and "const" not in resolved and \
                not isinstance(resolved.get("example"), str):
            return [
                f"{indent}if {obj}.contains_key({_toml_string(wire)}) {{",
                f"{indent}    score -= 20;",
                f"{indent}}}",
            ]
        # Discriminator example (type/channel/method): spec-pinned value.
        example = resolved.get("example")
        if wire in ("type", "channel", "method") and \
                isinstance(example, str) and "enum" not in resolved:
            counter[0] += 1
            val = f"val_{counter[0]}"
            return [
                f"{indent}if let Some({val}) = {obj}.get({_toml_string(wire)}) {{",
                f"{indent}    match {val}.as_str() {{",
                f"{indent}        Some({_toml_string(example)}) => score += 100,",
                f"{indent}        Some(_) => score -= 100,",
                f"{indent}        None => score -= 1000,",
                f"{indent}    }}",
                f"{indent}}}",
            ]
        # Recurse only where it discriminates: enum/union properties
        # and discriminator-carrying containers (action/response/
        # data/delta). Other structured properties already scored
        # by presence; expanding them all bloats the generated crate
        # (every union variant re-scoring its full nested schema).
        if any(k in resolved for k in ("enum", "const", "oneOf", "anyOf")) \
                or wire in ("action", "response", "data", "delta"):
            counter[0] += 1
            val = f"val_{counter[0]}"
            nested = self._score_lines(
                prop_schema, val, indent + "    ", depth + 1, seen, counter)
            if not nested:
                return []
            return [
                f"{indent}if let Some({val}) = {obj}.get({_toml_string(wire)}) {{",
                *nested,
                f"{indent}}}",
            ]
        return []

    # -- rendering ------------------------------------------------------
    def render(self, header_lines: list) -> str:
        self.expand_all()
        defaultable = self._defaultable()
        body: list = [
            "/// Pack a typed model as MsgPack (named/map form) -- the",
            "/// production wire form where we control both ends. Same",
            "/// struct as the JSON form; venue wire stays JSON.",
            "pub fn to_msgpack<T: Serialize>(value: &T) "
            "-> Result<Vec<u8>, rmp_serde::encode::Error> {",
            "    rmp_serde::to_vec_named(value)",
            "}",
            "",
            "/// Decode a typed model from MsgPack (named/map form).",
            "pub fn from_msgpack<T: serde::de::DeserializeOwned>(",
            "    bytes: &[u8],",
            ") -> Result<T, rmp_serde::decode::Error> {",
            "    rmp_serde::from_slice(bytes)",
            "}",
            "",
            "/// Encode a typed model as a JSON string (test/debug form).",
            "pub fn to_json<T: Serialize>(value: &T) "
            "-> Result<String, serde_json::Error> {",
            "    serde_json::to_string(value)",
            "}",
            "",
            "/// Decode a typed model from a JSON string (test/debug form).",
            "pub fn from_json<T: serde::de::DeserializeOwned>(text: &str) "
            "-> Result<T, serde_json::Error> {",
            "    serde_json::from_str(text)",
            "}",
            "",
        ]
        if any(d.kind == "union" and not d.discriminator for d in self.defs.values()):
            body.extend([
                "fn decode_variant<T: serde::de::DeserializeOwned>(",
                "    value: &serde_json::Value,",
                ") -> Result<T, serde_json::Error> {",
                "    serde_json::from_value(value.clone())",
                "}",
                "",
            ])
        for index, name in enumerate(self.order):
            if index:
                body.append("")
            body.extend(self._render_def(self.defs[name], defaultable))
        body_text = "\n".join(body)
        lines = list(header_lines)
        lines.append("")
        if "BTreeMap<" in body_text:
            lines.append("use std::collections::BTreeMap;")
            lines.append("")
        if "Serialize" in body_text or "Deserialize" in body_text:
            lines.append("use serde::{Deserialize, Serialize};")
            lines.append("")
        lines.extend(body)
        lines.append("")
        return "\n".join(lines)

    def _render_def(self, definition: _ModelDef, defaultable: set) -> list:
        name = definition.name
        if definition.kind == "alias":
            target = definition.alias_target
            if len(f"pub type {name} = {target};") <= 100:
                return [f"pub type {name} = {target};"]
            return [f"pub type {name} =", f"    {target};"]
        if definition.kind == "enum":
            return self._render_enum(definition)
        if definition.kind == "union":
            return self._render_union(definition)
        derives = "Debug, Clone, PartialEq, Serialize, Deserialize"
        if name in defaultable:
            derives += ", Default"
        lines = [
            f"#[derive({derives})]",
            f"pub struct {name} {{",
        ]
        for _wire, rust_name, type_t, attrs in definition.fields:
            if attrs:
                attr_line = f"    #[serde({', '.join(attrs)})]"
                if len(attr_line) > 84:
                    lines.append("    #[serde(")
                    for index, attr in enumerate(attrs):
                        comma = "," if index < len(attrs) - 1 else ""
                        lines.append(f"        {attr}{comma}")
                    lines.append("    )]")
                else:
                    lines.append(attr_line)
            lines.append(f"    pub {rust_name}: {type_t},")
        # No flatten `extra` map: serde flatten buffers every field
        # (hot-path cost) and breaks non-self-describing formats
        # (MsgPack). Unknown fields are ignored; unknown enum/union
        # values are still preserved.
        if not definition.fields:
            lines[-1] = f"pub struct {name} {{}}"
            return lines
        lines.append("}")
        return lines

    def _render_enum(self, definition: _ModelDef) -> list:
        name = definition.name
        known = f"{name}Known"
        taken: set = set()
        variants = [(_rust_variant_name(v, taken), v)
                    for v in definition.enum_values]
        lines = [
            "/// Known values from the spec; unknown values are preserved.",
            "#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]",
            "#[serde(untagged)]",
            f"pub enum {name} {{",
            f"    Known({known}),",
            "    Unknown(String),",
            "}",
            "",
            f"impl Default for {name} {{",
            "    fn default() -> Self {",
            *([f"        Self::Known({known}::default())"]
              if len(f"        Self::Known({known}::default())") <= 100
              else ["        Self::Known(",
                    f"            {known}::default(),",
                    "        )"]),
            "    }",
            "}",
            "",
            *([f"impl From<{known}> for {name} {{"]
              if len(f"impl From<{known}> for {name} {{") <= 100
              else [f"impl From<{known}>", f"    for {name}", "{"]),
            *([f"    fn from(value: {known}) -> Self {{"]
              if len(f"    fn from(value: {known}) -> Self {{") <= 100
              else ["    fn from(",
                    f"        value: {known},",
                    "    ) -> Self {"]),
            "        Self::Known(value)",
            "    }",
            "}",
            "",
            "#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]",
            f"pub enum {known} {{",
        ]
        for index, (variant, wire) in enumerate(variants):
            if index == 0:
                lines.append("    #[default]")
            if variant != wire:
                lines.append(f"    #[serde(rename = {_toml_string(wire)})]")
            lines.append(f"    {variant},")
        lines.append("}")
        return lines

    def _render_union(self, definition: _ModelDef) -> list:
        if definition.discriminator:
            return self._render_discriminated_union(definition)
        name = definition.name
        lines = [
            "/// One of the spec variants; unmatched payloads are preserved.",
            "#[derive(Debug, Clone, PartialEq)]",
            "#[allow(clippy::large_enum_variant)]",
            f"pub enum {name} {{",
        ]
        for variant, type_t, _schema in definition.variants:
            decl = f"    {variant}({type_t}),"
            if len(decl) <= 100:
                lines.append(decl)
            else:
                lines.append(f"    {variant}(")
                lines.append(f"        {type_t},")
                lines.append("    ),")
        lines.extend([
            "    Unknown(serde_json::Value),",
            "}",
            "",
            f"impl Default for {name} {{",
            "    fn default() -> Self {",
            "        Self::Unknown(serde_json::Value::Null)",
            "    }",
            "}",
            "",
            f"impl Serialize for {name} {{",
            "    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>",
            "    where",
            "        S: serde::Serializer,",
            "    {",
            "        match self {",
        ])
        for variant, _type_t, _schema in definition.variants:
            arm = f"            Self::{variant}(value) => value.serialize(serializer),"
            if len(arm) <= 100:
                lines.append(arm)
            else:
                lines.append(f"            Self::{variant}(value) => {{")
                lines.append("                value.serialize(serializer)")
                lines.append("            }")
        lines.extend([
            "            Self::Unknown(value) => value.serialize(serializer),",
            "        }",
            "    }",
            "}",
            "",
            f"impl<'de> Deserialize<'de> for {name} {{",
            "    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>",
            "    where",
            "        D: serde::Deserializer<'de>,",
            "    {",
            "        let value = serde_json::Value::deserialize(deserializer)?;",
            "        let mut candidates = [",
        ])
        for index, (variant, _type_t, schema) in enumerate(definition.variants):
            score_fn = f"score_{rust_method_name(name)}_{index}"
            tuple_line = f"            ({score_fn}(&value), {index}),"
            if len(tuple_line) <= 72:
                lines.append(tuple_line)
            else:
                lines.append("            (")
                lines.append(f"                {score_fn}(&value),")
                lines.append(f"                {index},")
                lines.append("            ),")
            _ = variant, schema
        lines.extend([
            "        ];",
            "        candidates.sort_by_key(|candidate| std::cmp::Reverse(candidate.0));",
            "        for (score, index) in candidates {",
            "            if score <= 0 {",
            "                continue;",
            "            }",
            "            let result = match index {",
        ])
        for index, (variant, _type_t, _schema) in enumerate(definition.variants):
            arm = (f"                {index} => decode_variant(&value)"
                   f".map(Self::{variant}),")
            if len(arm) <= 100:
                lines.append(arm)
            elif len(arm) <= 105:
                lines.append(f"                {index} => {{")
                lines.append(
                    f"                    decode_variant(&value)"
                    f".map(Self::{variant})")
                lines.append("                }")
            else:
                lines.append(
                    f"                {index} => decode_variant(&value)")
                lines.append(f"                    .map(Self::{variant}),")
        lines.extend([
            '                _ => Err(serde::de::Error::custom('
            '"unknown variant index")),',
            "            };",
            "            if let Ok(decoded) = result {",
            "                return Ok(decoded);",
            "            }",
            "        }",
            "        Ok(Self::Unknown(value))",
            "    }",
            "}",
        ])
        for index, (_variant, _type_t, schema) in enumerate(definition.variants):
            score_fn = f"score_{rust_method_name(name)}_{index}"
            lines.append("")
            signature = f"fn {score_fn}(value: &serde_json::Value) -> i64 {{"
            if len(signature) <= 100:
                lines.append(signature)
            else:
                lines.append(f"fn {score_fn}(")
                lines.append("    value: &serde_json::Value,")
                lines.append(") -> i64 {")
            counter = [0]
            score_lines = self._score_lines(
                schema, "value", "    ", 0, frozenset(), counter)
            if score_lines:
                lines.append("    let mut score = 0_i64;")
                lines.extend(score_lines)
                lines.append("    score")
            else:
                lines.append("    let _ = value;")
                lines.append("    0")
            lines.append("}")
        return lines

    def _render_discriminated_union(self, definition: _ModelDef) -> list:
        """Channel-discriminated union (WsEvent): peek `channel`,
        then decode that variant directly from the JSON string /
        MsgPack bytes. No Value DOM, no score dispatch, no clone.
        Unknown channels decode as Unknown(Value). No generic
        Deserialize impl: use from_json_str / from_msgpack_slice
        (the fast paths); Serialize is implemented."""
        name = definition.name
        seen = set()
        arms = []
        for wire, variant, type_t in definition.discriminator:
            if wire in seen:
                continue
            seen.add(wire)
            arms.append((wire, variant, type_t))
        lines = [
            "/// Channel-discriminated event union; decode with",
            "/// `from_json_str` (venue wire / test) or",
            "/// `from_msgpack_slice` (packed production form).",
            "#[derive(Debug, Clone, PartialEq)]",
            "#[allow(clippy::large_enum_variant)]",
            f"pub enum {name} {{",
        ]
        for variant, type_t, _schema in definition.variants:
            decl = f"    {variant}({type_t}),"
            if len(decl) <= 100:
                lines.append(decl)
            else:
                lines.extend([f"    {variant}(", f"        {type_t},", "    ),"])
        lines.extend([
            "    Unknown(serde_json::Value),",
            "}",
            "",
            f"impl Default for {name} {{",
            "    fn default() -> Self {",
            "        Self::Unknown(serde_json::Value::Null)",
            "    }",
            "}",
            "",
            f"impl Serialize for {name} {{",
            "    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>",
            "    where",
            "        S: serde::Serializer,",
            "    {",
            "        match self {",
        ])
        for variant, _type_t, _schema in definition.variants:
            arm = f"            Self::{variant}(value) => value.serialize(serializer),"
            if len(arm) <= 100:
                lines.append(arm)
            else:
                lines.extend([
                    f"            Self::{variant}(value) => {{",
                    "                value.serialize(serializer)",
                    "            }",
                ])
        lines.extend([
            "            Self::Unknown(value) => value.serialize(serializer),",
            "        }",
            "    }",
            "}",
            "",
            f"impl {name} {{",
            "    /// Decode from a JSON string: peek `channel`, decode",
            "    /// that variant directly. No Value DOM / scoring.",
            "    pub fn from_json_str(text: &str) "
            "-> Result<Self, serde_json::Error> {",
            "        match peek_channel_json(text) {",
        ])
        for wire, variant, type_t in arms:
            wire_q = _toml_string(wire)
            single = (f"            Some({_toml_string(wire)}) => "
                      f"serde_json::from_str::<{type_t}>(text)"
                      f".map(Self::{variant}),")
            if len(single) <= 100:
                lines.append(single)
            else:
                lines.append(f"            Some({_toml_string(wire)}) => {{")
                inner = (f"                serde_json::from_str::<{type_t}>(text)"
                         f".map(Self::{variant})")
                if len(inner) <= 100:
                    lines.append(inner)
                    lines.append("            }")
                else:
                    first = (f"            Some({wire_q}) => "
                             f"serde_json::from_str::<{type_t}>(text)")
                    if len(first) <= 100:
                        lines.pop()
                        lines.append(first)
                        lines.append(
                            f"                .map(Self::{variant}),")
                    else:
                        lines.append(
                            f"                serde_json::from_str::<{type_t}>(text)")
                        lines.append(
                            f"                    .map(Self::{variant})")
                        lines.append("            }")
        lines.extend([
            "            _ => Ok(Self::Unknown(",
            "                serde_json::from_str(text)"
            ".unwrap_or(serde_json::Value::Null),",
            "            )),",
            "        }",
            "    }",
            "",
            "    /// Decode from MsgPack (named/map form, as produced",
            "    /// by `to_msgpack_vec`): peek `channel`, decode that",
            "    /// variant directly.",
            "    pub fn from_msgpack_slice(bytes: &[u8]) "
            "-> Result<Self, rmp_serde::decode::Error> {",
            "        #[derive(Deserialize)]",
            "        struct Peek {",
            "            channel: String,",
            "        }",
            "        let channel = rmp_serde::from_slice::<Peek>(bytes)",
            "            .map(|peek| peek.channel)",
            "            .ok();",
            "        match channel.as_deref() {",
        ])
        for wire, variant, type_t in arms:
            wire_q = _toml_string(wire)
            single = (f"            Some({_toml_string(wire)}) => "
                      f"rmp_serde::from_slice::<{type_t}>(bytes)"
                      f".map(Self::{variant}),")
            if len(single) <= 100:
                lines.append(single)
            else:
                lines.append(f"            Some({_toml_string(wire)}) => {{")
                inner = (f"                rmp_serde::from_slice::<{type_t}>(bytes)"
                         f".map(Self::{variant})")
                if len(inner) <= 100:
                    lines.append(inner)
                    lines.append("            }")
                else:
                    first = (f"            Some({wire_q}) => "
                             f"rmp_serde::from_slice::<{type_t}>(bytes)")
                    if len(first) <= 100:
                        lines.pop()
                        lines.append(first)
                        lines.append(
                            f"                .map(Self::{variant}),")
                    else:
                        lines.append(
                            f"                rmp_serde::from_slice::<{type_t}>(bytes)")
                        lines.append(
                            f"                    .map(Self::{variant})")
                        lines.append("            }")
        lines.extend([
            "            _ => Ok(Self::Unknown(",
            "                rmp_serde::from_slice(bytes)"
            ".unwrap_or(serde_json::Value::Null),",
            "            )),",
            "        }",
            "    }",
            "",
            "    /// JSON string form (venue wire / test / debug).",
            "    pub fn to_json_string(&self) "
            "-> Result<String, serde_json::Error> {",
            "        serde_json::to_string(self)",
            "    }",
            "",
            "    /// MsgPack packed form (production, where we control",
            "    /// both ends). Same typed struct as the JSON form.",
            "    pub fn to_msgpack_vec(&self) "
            "-> Result<Vec<u8>, rmp_serde::encode::Error> {",
            "        rmp_serde::to_vec_named(self)",
            "    }",
            "}",
            "",
            "/// Peek the `channel` discriminator without building a DOM:",
            "/// fast prefix scan (venue envelope puts channel first),",
            "/// else a borrowing peek struct that skips other fields.",
            "fn peek_channel_json(text: &str) -> Option<&str> {",
            "    let trimmed = text.trim_start();",
            '    for prefix in ["{\\"channel\\":\\"", "{\\"e\\":\\""] {',
            '        if let Some(rest) = trimmed.strip_prefix(prefix) {',
            "            if let Some(end) = rest.find('\"') {",
            "                return Some(&rest[..end]);",
            "            }",
            "        }",
            "    }",
            "    #[derive(Deserialize)]",
            "    struct Peek<'a> {",
            "        channel: Option<&'a str>,",
            "        e: Option<&'a str>,",
            "    }",
            "    serde_json::from_str::<Peek>(text)",
            "        .ok()",
            "        .and_then(|peek| peek.channel.or(peek.e))",
            "}",
        ])
        return lines


def _models_header(spec: dict, spec_sha256: str, module: str) -> list:
    title = _clean_comment(str(spec["info"].get("title", "API")))
    return [
        f"// Code generated by guilder converter {CONVERTER_VERSION}. DO NOT EDIT.",
        f"// Source spec: {title} {spec['info']['version']} (sha256 {spec_sha256})",
        "// Regenerate from the spec; hand edits will be overwritten.",
        "",
        f"//! Typed payload models (`{module}`) generated from the spec",
        "//! schemas: serde structs/enums for every modelled payload.",
        "//! Unknown enum/union values are preserved; unknown",
        "//! fields are ignored (no flatten extra: hot-path cost",
        "//! and MsgPack incompatibility). JSON string form for",
        "//! test/debug, MsgPack packed form for production where",
        "//! we control both ends (to_msgpack/from_msgpack).",
        "//! unmatched union payloads decode as `Unknown(Value)`.",
    ]


# --------------------------------------------------------------------------
# Signing generation from a structured x-signing descriptor
#
# Known scheme: hyperliquid-eip712-msgpack-phantom-agent. The spec's
# info.x-signing must describe it completely (domain, agent sources,
# msgpack action hash); a --signing-descriptor overlay file carrying
# the same mapping may supply it when the upstream spec's x-signing is
# absent/incomplete. Incomplete or unknown descriptors fail closed
# when explicitly supplied, and generate nothing when merely present
# but incomplete in the spec (never invented from prose).
# --------------------------------------------------------------------------

SIGNING_SCHEME = "hyperliquid-eip712-msgpack-phantom-agent"


def _validate_signing_descriptor(descriptor) -> dict:
    if not isinstance(descriptor, dict):
        raise SpecError("x-signing descriptor is not a mapping")
    scheme = descriptor.get("scheme")
    if scheme != SIGNING_SCHEME:
        raise SpecError(
            f"unsupported x-signing scheme {scheme!r}; "
            f"known scheme: {SIGNING_SCHEME}")
    domain = descriptor.get("domain") or {}
    agent = descriptor.get("agent") or {}
    action_hash = descriptor.get("action_hash") or {}
    required = {
        "domain.name": domain.get("name"),
        "domain.version": domain.get("version"),
        "domain.chain_id": domain.get("chain_id"),
        "domain.verifying_contract": domain.get("verifying_contract"),
        "agent.type": agent.get("type"),
        "agent.source_mainnet": agent.get("source_mainnet"),
        "agent.source_testnet": agent.get("source_testnet"),
        "action_hash.serialization": action_hash.get("serialization"),
        "action_hash.hash": action_hash.get("hash"),
    }
    missing = [key for key, value in required.items()
               if value is None or value == ""]
    if missing:
        raise SpecError(
            "x-signing descriptor incomplete, missing: " + ", ".join(missing))
    if agent.get("type") != "Agent(string source,bytes32 connectionId)":
        raise SpecError(
            f"unsupported x-signing agent.type {agent.get('type')!r}")
    if action_hash.get("serialization") != "msgpack":
        raise SpecError("x-signing action_hash.serialization must be msgpack")
    if action_hash.get("hash") != "keccak256":
        raise SpecError("x-signing action_hash.hash must be keccak256")
    if not isinstance(domain.get("chain_id"), int):
        raise SpecError("x-signing domain.chain_id must be an integer")
    contract = str(domain.get("verifying_contract"))
    if not re.fullmatch(r"0x[0-9a-fA-F]{40}", contract):
        raise SpecError(
            "x-signing domain.verifying_contract must be a 42-char hex address")
    return descriptor


def signing_descriptor_from_spec(spec: dict):
    """Complete structured x-signing from the spec, or None.

    Present-but-incomplete x-signing (e.g. Hyperliquid's current
    SLH-DSA-only stub) returns None: no signing code is generated and
    nothing is invented from prose.
    """
    descriptor = (spec.get("info") or {}).get("x-signing")
    if not isinstance(descriptor, dict):
        return None
    try:
        return _validate_signing_descriptor(descriptor)
    except SpecError:
        return None


def load_signing_descriptor(raw: bytes) -> dict:
    try:
        descriptor = yaml.safe_load(raw)
    except yaml.YAMLError as exc:
        raise SpecError(f"signing descriptor is not valid YAML: {exc}") from exc
    if isinstance(descriptor, dict) and "x-signing" in descriptor:
        descriptor = descriptor["x-signing"]
    return _validate_signing_descriptor(descriptor)


def generate_rust_signing(spec: dict, spec_sha256: str,
                          descriptor: dict) -> str:
    domain = descriptor["domain"]
    agent = descriptor["agent"]
    title = _clean_comment(str(spec["info"].get("title", "API")))
    lines = [
        f"// Code generated by guilder converter {CONVERTER_VERSION}. DO NOT EDIT.",
        f"// Source spec: {title} {spec['info']['version']} (sha256 {spec_sha256})",
        "// Regenerate from the spec; hand edits will be overwritten.",
        "",
        "//! Generated L1 action signing from the structured `x-signing`",
        "//! descriptor: msgpack action hash + EIP-712 phantom-agent",
        "//! (`Agent(string source,bytes32 connectionId)`) secp256k1",
        "//! signing. Field order in the action is load-bearing for",
        "//! msgpack: serialize typed actions in spec field order",
        "//! (serde_json `preserve_order` is enabled for `Value`).",
        "",
        "use std::fmt;",
        "",
        "use k256::ecdsa::SigningKey;",
        "use sha3::{Digest, Keccak256};",
        "",
        "/// x-signing scheme this module was generated from.",
        f"pub const SIGNING_SCHEME: &str = {_toml_string(SIGNING_SCHEME)};",
        "/// EIP-712 domain name from the descriptor.",
        f"pub const DOMAIN_NAME: &str = {_toml_string(str(domain['name']))};",
        "/// EIP-712 domain version from the descriptor.",
        f"pub const DOMAIN_VERSION: &str = {_toml_string(str(domain['version']))};",
        "/// EIP-712 domain chain id from the descriptor.",
        f"pub const DOMAIN_CHAIN_ID: u64 = {int(domain['chain_id'])};",
        "/// EIP-712 verifying contract from the descriptor.",
        "pub const DOMAIN_VERIFYING_CONTRACT: &str = "
        f"{_toml_string(str(domain['verifying_contract']))};",
        "",
        "/// Network selecting the phantom-agent `source` string.",
        "#[derive(Debug, Clone, Copy, PartialEq, Eq)]",
        "pub enum Network {",
        "    Mainnet,",
        "    Testnet,",
        "}",
        "",
        "impl Network {",
        "    /// Phantom-agent source for this network (descriptor).",
        "    pub fn source(self) -> &'static str {",
        "        match self {",
        f"            Network::Mainnet => {_toml_string(str(agent['source_mainnet']))},",
        f"            Network::Testnet => {_toml_string(str(agent['source_testnet']))},",
        "        }",
        "    }",
        "}",
        "",
        "/// ECDSA signature in wire form (`r`/`s` 0x-hex, `v` 27 or 28).",
        "#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]",
        "pub struct Signature {",
        "    pub r: String,",
        "    pub s: String,",
        "    pub v: u8,",
        "}",
        "",
        "/// Signing failures; no key material is ever included.",
        "#[derive(Debug)]",
        "pub enum SigningError {",
        "    Msgpack(String),",
        "    InvalidVaultAddress(String),",
        "    InvalidPrivateKey,",
        "    Sign(String),",
        "}",
        "",
        "impl fmt::Display for SigningError {",
        "    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {",
        "        match self {",
        "            SigningError::Msgpack(message) => {",
        '                write!(f, "msgpack encode failed: {message}")',
        "            }",
        "            SigningError::InvalidVaultAddress(address) => {",
        '                write!(f, "invalid vault address: {address}")',
        "            }",
        "            SigningError::InvalidPrivateKey => {",
        '                write!(f, "invalid private key")',
        "            }",
        "            SigningError::Sign(message) => {",
        '                write!(f, "signing failed: {message}")',
        "            }",
        "        }",
        "    }",
        "}",
        "",
        "impl std::error::Error for SigningError {}",
        "",
        "fn keccak256(data: &[u8]) -> [u8; 32] {",
        "    Keccak256::digest(data).into()",
        "}",
        "",
        "fn hex_encode(bytes: &[u8]) -> String {",
        "    let mut out = String::with_capacity(bytes.len() * 2);",
        "    for byte in bytes {",
        '        out.push_str(&format!("{byte:02x}"));',
        "    }",
        "    out",
        "}",
        "",
        "fn hex_decode(text: &str) -> Option<Vec<u8>> {",
        '    let text = text.strip_prefix("0x").unwrap_or(text);',
        "    if !text.len().is_multiple_of(2) {",
        "        return None;",
        "    }",
        "    let mut out = Vec::with_capacity(text.len() / 2);",
        "    let bytes = text.as_bytes();",
        "    let mut index = 0;",
        "    while index < bytes.len() {",
        "        let high = char::from(bytes[index]).to_digit(16)?;",
        "        let low = char::from(bytes[index + 1]).to_digit(16)?;",
        "        out.push(((high << 4) | low) as u8);",
        "        index += 2;",
        "    }",
        "    Some(out)",
        "}",
        "",
        "/// Msgpack-encode an action, preserving field order. Typed",
        "/// structs encode as maps in declaration (spec) order;",
        "/// `serde_json::Value` maps keep insertion order.",
        "pub fn action_msgpack<T: serde::Serialize>(action: &T) "
        "-> Result<Vec<u8>, SigningError> {",
        "    rmp_serde::to_vec_named(action)"
        ".map_err(|error| SigningError::Msgpack(error.to_string()))",
        "}",
        "",
        "/// EIP-712 digest for an L1 action: keccak256 over",
        "/// msgpack(action) || nonce u64 BE || vault flag/address",
        "/// (|| 0x00 || expires_after u64 BE when set) is the agent",
        "/// `connectionId`; the digest is the EIP-712 hash of",
        "/// `Agent(source, connectionId)` under the descriptor domain.",
        "pub fn eip712_digest(",
        "    action_msgpack: &[u8],",
        "    nonce: u64,",
        "    vault_address: Option<&str>,",
        "    expires_after: Option<u64>,",
        "    source: &str,",
        ") -> Result<[u8; 32], SigningError> {",
        "    let mut data = action_msgpack.to_vec();",
        "    data.extend_from_slice(&nonce.to_be_bytes());",
        "    match vault_address {",
        "        None => data.push(0_u8),",
        "        Some(address) => {",
        "            data.push(1_u8);",
        "            let address = address.to_lowercase();",
        "            let bytes = hex_decode(&address)",
        "                .filter(|bytes| bytes.len() == 20)",
        "                .ok_or_else(|| "
        "SigningError::InvalidVaultAddress(address.clone()))?;",
        "            data.extend_from_slice(&bytes);",
        "        }",
        "    }",
        "    if let Some(expires_after) = expires_after {",
        "        data.push(0_u8);",
        "        data.extend_from_slice(&expires_after.to_be_bytes());",
        "    }",
        "    let connection_id = keccak256(&data);",
        "    let agent_type_hash = "
        'keccak256(b"Agent(string source,bytes32 connectionId)");',
        "    let source_hash = keccak256(source.as_bytes());",
        "    let mut struct_data = [0_u8; 96];",
        "    struct_data[..32].copy_from_slice(&agent_type_hash);",
        "    struct_data[32..64].copy_from_slice(&source_hash);",
        "    struct_data[64..96].copy_from_slice(&connection_id);",
        "    let struct_hash = keccak256(&struct_data);",
        "    let domain_separator = domain_separator();",
        "    let mut final_data = Vec::with_capacity(66);",
        '    final_data.extend_from_slice(b"\\x19\\x01");',
        "    final_data.extend_from_slice(&domain_separator);",
        "    final_data.extend_from_slice(&struct_hash);",
        "    Ok(keccak256(&final_data))",
        "}",
        "",
        "fn domain_separator() -> [u8; 32] {",
        "    let type_hash = keccak256(",
        '        b"EIP712Domain(string name,string version,uint256 chainId,address verifyingContract)",',
        "    );",
        "    let name_hash = keccak256(DOMAIN_NAME.as_bytes());",
        "    let version_hash = keccak256(DOMAIN_VERSION.as_bytes());",
        "    let mut chain_id = [0_u8; 32];",
        "    chain_id[24..32].copy_from_slice(&DOMAIN_CHAIN_ID.to_be_bytes());",
        "    let mut verifying_contract = [0_u8; 32];",
        "    if let Some(bytes) = hex_decode(DOMAIN_VERIFYING_CONTRACT) {",
        "        if bytes.len() == 20 {",
        "            verifying_contract[12..32].copy_from_slice(&bytes);",
        "        }",
        "    }",
        "    let mut data = [0_u8; 160];",
        "    data[..32].copy_from_slice(&type_hash);",
        "    data[32..64].copy_from_slice(&name_hash);",
        "    data[64..96].copy_from_slice(&version_hash);",
        "    data[96..128].copy_from_slice(&chain_id);",
        "    data[128..160].copy_from_slice(&verifying_contract);",
        "    keccak256(&data)",
        "}",
        "",
        "/// Sign an L1 action with a hex secp256k1 private key",
        "/// (with or without `0x`). Deterministic RFC 6979 via k256.",
        "pub fn sign_l1_action<T: serde::Serialize>(",
        "    action: &T,",
        "    nonce: u64,",
        "    vault_address: Option<&str>,",
        "    expires_after: Option<u64>,",
        "    network: Network,",
        "    private_key_hex: &str,",
        ") -> Result<Signature, SigningError> {",
        "    let msgpack = action_msgpack(action)?;",
        "    let digest = eip712_digest(",
        "        &msgpack,",
        "        nonce,",
        "        vault_address,",
        "        expires_after,",
        "        network.source(),",
        "    )?;",
        "    sign_digest(&digest, private_key_hex)",
        "}",
        "",
        "/// Sign a precomputed EIP-712 digest with a hex private key.",
        "pub fn sign_digest(digest: &[u8; 32], private_key_hex: &str) "
        "-> Result<Signature, SigningError> {",
        "    let key_bytes = hex_decode(private_key_hex)",
        "        .filter(|bytes| bytes.len() == 32)",
        "        .ok_or(SigningError::InvalidPrivateKey)?;",
        "    let signing_key = SigningKey::from_bytes(key_bytes.as_slice().into())",
        "        .map_err(|_| SigningError::InvalidPrivateKey)?;",
        "    let (signature, recovery_id) = signing_key",
        "        .sign_prehash_recoverable(digest)",
        "        .map_err(|error| SigningError::Sign(error.to_string()))?;",
        "    let bytes = signature.to_bytes();",
        "    Ok(Signature {",
        '        r: format!("0x{}", hex_encode(&bytes[..32])),',
        '        s: format!("0x{}", hex_encode(&bytes[32..64])),',
        "        v: 27 + recovery_id.to_byte(),",
        "    })",
        "}",
        "",
    ]
    return "\n".join(lines)



def _operation_models(spec: dict, operations: list) -> RustModels:
    """Models registry pre-loaded with components + operation payloads."""
    models = RustModels(spec)
    models.register_components()
    for op in operations:
        base = rust_type_name(op.operation_id)
        if op.body_schema is not None:
            models.register_named(f"{base}Request", op.body_schema)
        if op.response_schema is not None:
            models.register_named(f"{base}Response", op.response_schema)
    return models


def _op_body_type(models: RustModels, op: Operation) -> str:
    if op.body_schema is None:
        return "serde_json::Value"
    base = rust_type_name(op.operation_id)
    return models.type_expr(op.body_schema, f"{base}Request")


def _op_response_type(models: RustModels, op: Operation) -> str:
    if op.response_schema is None:
        return "serde_json::Value"
    base = rust_type_name(op.operation_id)
    return models.type_expr(op.response_schema, f"{base}Response")


def generate_rust_lib(spec: dict, spec_sha256: str, ws: bool = False,
                      signing: bool = False,
                      models: RustModels = None) -> str:
    operations = collect_operations(spec)
    if models is None:
        models = _operation_models(spec, operations)
    title = _clean_comment(str(spec["info"].get("title", "API")))
    doc_lines = [
        "//! Generated REST" + (" + WebSocket" if ws else "") +
        " client: one async method per",
        "//! REST `operationId`" +
        (", WebSocket client in [`ws`]." if ws else "."),
        "//!",
        "//! Payloads are typed serde models ([`models`]" +
        (", [`ws_models`]" if ws else "") + ") wherever",
        "//! the spec carries a schema; unknown enum values and fields",
        "//! are preserved and never crash decode. Raw",
        "//! `serde_json::Value` is used only where the spec has no",
        "//! schema. " + ("Signing is generated in [`signing`] from the"
                         if signing else
                         "No complete structured `x-signing` descriptor"),
    ]
    if signing:
        doc_lines.extend([
            "//! structured `x-signing` descriptor; the REST client also",
            "//! exposes an auth header hook.",
        ])
    else:
        doc_lines.extend([
            "//! was present, so no signing is generated; the REST client",
            "//! exposes an auth header hook only.",
        ])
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
        "/// Typed payload models generated from the spec schemas.",
        "pub mod models;",
    ]
    if ws:
        lines.extend([
            "",
            "/// Typed WebSocket payload models (AsyncAPI schemas).",
            "pub mod ws_models;",
            "",
            "/// Generated WebSocket client (AsyncAPI spec, CONV-RS-5.x).",
            "pub mod ws;",
        ])
    if signing:
        lines.extend([
            "",
            "/// Generated signing from the structured `x-signing` descriptor.",
            "pub mod signing;",
        ])
    lines.append("")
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
        lines.extend(_rust_method(spec, op, models))
    lines.append("}")
    lines.append("")
    return "\n".join(lines)


def _models_prefix(type_t: str) -> str:
    """Prefix a generated model type with `models::`, inside Vec<>/Option<>."""
    if type_t == "serde_json::Value":
        return type_t
    for wrapper in ("Vec<", "Option<"):
        if type_t.startswith(wrapper) and type_t.endswith(">"):
            return wrapper + _models_prefix(type_t[len(wrapper):-1]) + ">"
    return f"models::{type_t}"


def _rust_method(spec: dict, op: Operation, models: RustModels = None) -> list:
    if models is None:
        models = _operation_models(spec, [op])
    args = ["&self"]
    for param in op.params:
        rust_t = rust_type(spec, param.schema)
        if not param.required:
            rust_t = f"Option<{rust_t}>"
        args.append(f"{rust_param_name(param.name)}: {rust_t}")
    body_t = None
    if op.has_body:
        inner_t = _op_body_type(models, op)
        inner_t = _models_prefix(inner_t)
        body_t = inner_t if op.body_required else f"Option<{inner_t}>"
        args.append(f"body: {body_t}")
    response_t = _op_response_type(models, op)
    response_t = _models_prefix(response_t)
    name = rust_method_name(op.operation_id)
    summary = op.summary.replace("[", "\\[").replace("]", "\\]")
    doc = f"    /// {op.method.upper()} {op.path} (`{op.operation_id}`)"
    if summary:
        doc += f" — {summary}"
    if not doc.endswith("."):
        doc += "."
    lines = [doc]
    signature = f"    pub async fn {name}({', '.join(args)})" \
                f" -> Result<{response_t}, Error> {{"
    if len(signature) <= 100:
        lines.append(signature)
    else:
        lines.append(f"    pub async fn {name}(")
        for arg in args:
            lines.append(f"        {arg},")
        lines.append(f"    ) -> Result<{response_t}, Error> {{")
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
    elif body_t == "serde_json::Value" or \
            body_t == "Option<serde_json::Value>":
        body_arg = "Some(&body)" if op.body_required else "body.as_ref()"
    elif op.body_required:
        lines.append("        let body =")
        lines.append(
            "            serde_json::to_value(&body)"
            ".map_err(|error| Error::BodyEncode(error.to_string()))?;")
        body_arg = "Some(&body)"
    else:
        lines.append("        let body = body")
        lines.append("            .as_ref()")
        lines.append("            .map(serde_json::to_value)")
        lines.append("            .transpose()")
        lines.append(
            "            .map_err(|error| Error::BodyEncode(error.to_string()))?;")
        body_arg = "body.as_ref()"
    request_line = (
        f"            .request(reqwest::Method::{op.method.upper()}, "
        f"{path_arg}, &query, &headers, {body_arg})")
    lines.append("        let value = self")
    if len(request_line) <= 100:
        lines.append(request_line)
    else:
        lines.append("            .request(")
        lines.append(f"                reqwest::Method::{op.method.upper()},")
        lines.append(f"                {path_arg},")
        lines.append("                &query,")
        lines.append("                &headers,")
        lines.append(f"                {body_arg},")
        lines.append("            )")
    lines.append("            .await?;")
    if response_t == "serde_json::Value":
        lines.append("        Ok(value)")
    else:
        lines.append(f"        serde_json::from_value::<{response_t}>(value)")
        lines.append(
            "            .map_err(|error| Error::Decode(error.to_string()))")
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
                             ws_spec_sha256: str = None,
                             signing: bool = False) -> str:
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
        'serde = { version = "1", features = ["derive"] }',
        # preserve_order: typed/Value map order is load-bearing for
        # msgpack signing and must survive a to_value round-trip.
        'serde_json = { version = "1", features = ["preserve_order"] }',
        # Typed models pack/unpack MsgPack (same structs as JSON).
        'rmp-serde = "1"',
    ])
    if signing:
        lines.extend([
            'k256 = { version = "0.13", features = ["ecdsa"] }',
            'sha3 = "0.11"',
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
                        ws_spec_sha256: str = None,
                        signing_descriptor: dict = None) -> dict:
    """Return {relative path: content} for a publishable Rust crate.

    Always emits typed payload models (src/models.rs; plus
    src/ws_models.rs with a WS spec). Signing (src/signing.rs) is
    emitted only from a complete structured x-signing descriptor --
    the explicit signing_descriptor overlay wins, else the spec's
    info.x-signing when complete; incomplete x-signing generates
    nothing. With ws_spec (parsed AsyncAPI 3), also emits src/ws.rs
    and the WS runtime dependencies.
    """
    descriptor = signing_descriptor
    if descriptor is not None:
        descriptor = _validate_signing_descriptor(descriptor)
    else:
        descriptor = signing_descriptor_from_spec(spec)
    operations = collect_operations(spec)
    models = _operation_models(spec, operations)
    crate = {
        "Cargo.toml": generate_rust_cargo_toml(
            spec, spec_sha256, crate_name, crate_version,
            ws_spec=ws_spec, ws_spec_sha256=ws_spec_sha256,
            signing=descriptor is not None),
        "src/lib.rs": generate_rust_lib(
            spec, spec_sha256, ws=ws_spec is not None,
            signing=descriptor is not None, models=models),
        "src/models.rs": models.render(
            _models_header(spec, spec_sha256, "models")),
    }
    if descriptor is not None:
        crate["src/signing.rs"] = generate_rust_signing(
            spec, spec_sha256, descriptor)
    if ws_spec is not None:
        ws_models, event_variants = _ws_models(ws_spec)
        crate["src/ws_models.rs"] = ws_models.render(
            _models_header(ws_spec, ws_spec_sha256, "ws_models"))
        crate["src/ws.rs"] = generate_rust_ws(
            ws_spec, ws_spec_sha256, models=ws_models,
            event_variants=event_variants)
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
    subscription_schema: dict = None  # raw schema node (may be $ref)
    event_payloads: list = field(default_factory=list)  # [(msg, schema)]
    style: str = "method"  # method|channel (type+channel subscribe)
    params: list = field(default_factory=list)  # [(name, rust_type)]
    auth: bool = False  # channel-string style: auth token in subscribe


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
    """Return (payload, subscription_schema, raw_node) for subscribe."""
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
            return (payload,
                    subscription if isinstance(subscription, dict) else {},
                    props["subscription"])
    return None, None, None


def _channel_string_style(spec: dict) -> bool:
    """True when subscribe is {"type":"subscribe","channel":"a/{id}"}
    (e.g. Lighter) instead of HL method+subscription object."""
    for raw in (spec.get("channels") or {}).values():
        channel = _resolve(spec, raw)
        if not isinstance(channel, dict):
            continue
        for raw_message in (channel.get("messages") or {}).values():
            message = _resolve(spec, raw_message)
            if not isinstance(message, dict):
                continue
            payload = _resolve(spec, message.get("payload") or {})
            if not isinstance(payload, dict):
                continue
            props = payload.get("properties") or {}
            type_enum = (props.get("type") or {}).get("enum") or []
            if "subscribe" in type_enum and "channel" in props:
                return True
    return False


def collect_ws_channels(spec: dict) -> list:
    channels: list[WsChannel] = []
    seen_helpers: dict[str, str] = {}
    channel_style = _channel_string_style(spec)
    for name in sorted(spec["channels"]):
        channel = _resolve(spec, spec["channels"][name])
        if not isinstance(channel, dict):
            raise SpecError(f"ws channel {name!r} is not a mapping")
        address = channel.get("address", name)
        if address is None:
            address = ""  # AsyncAPI 3: null = no channel address (control)
        if not isinstance(address, str):
            raise SpecError(f"ws channel {name!r} has no valid address")
        messages = channel.get("messages")
        if messages is not None and not isinstance(messages, dict):
            raise SpecError(f"ws channel {name!r} messages is not a mapping")
        payload, subscription, subscription_node = _subscribe_payload(
            spec, channel)
        subscription_type = None
        required_fields: list = []
        event_payloads = []
        for message_name, raw_message in (messages or {}).items():
            message = _resolve(spec, raw_message)
            if not isinstance(message, dict):
                continue
            node = message.get("payload")
            resolved = _resolve(spec, node or {})
            if isinstance(resolved, dict) and \
                    ("channel" in (resolved.get("properties") or {})
                 or "e" in (resolved.get("properties") or {})):
                event_payloads.append((str(message_name), node))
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
        style = "method"
        params = []
        auth = False
        if channel_style and address:
            style = "channel"
            subscription_type = address
            auth = bool(channel.get("x-auth"))
            for pname, praw in (channel.get("parameters") or {}).items():
                param = _resolve(spec, praw)
                schema = _resolve(spec, (param or {}).get("schema") or {})
                ptype = (schema or {}).get("type")
                rust_t = "i64" if ptype == "integer" else "&str"
                params.append((str(pname), rust_t))
            helper = "subscribe_" + rust_method_name(name)
            if helper in seen_helpers:
                raise SpecError(
                    f"ws channels {seen_helpers[helper]!r} and {name!r} "
                    f"collide as rust helper {helper!r}")
            seen_helpers[helper] = name
        channels.append(WsChannel(
            name=str(name), address=address,
            subscription_type=subscription_type,
            required_fields=required_fields,
            subscription_schema=subscription_node,
            event_payloads=event_payloads, style=style, params=params,
            auth=auth))
    if not any(c.subscription_type for c in channels) and \
            not any(c.event_payloads for c in channels):
        raise SpecError("ws spec has no subscribe channel "
                        "(method enum subscribe + subscription payload) "
                        "and no event payloads (URL-stream mode)")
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
/// never defaults to a mainnet endpoint. Events decode into the
/// typed `ws_models::WsEvent` union (`next_event`); unknown
/// channels, fields and enum values are preserved, never a decode
/// crash, and `next_event_raw` keeps the raw JSON. Public subscribe
/// channels need no auth; user channels carry the user address
/// inside the subscription object itself.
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
            None => {
                // Some venues' CDN 403s bare handshakes; send a UA.
                let request = tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(ws_url)
                    .map_err(|error| WsError::Transport(error.to_string()))?;
                let mut request = request;
                request.headers_mut().insert(
                    "user-agent",
                    "guilder-generated-ws-client".parse().expect("static header"),
                );
                tokio_tungstenite::connect_async(request)
            }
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

    /// Subscribe with a raw subscription object (prefer the typed
    /// per-channel helpers where the spec models the subscription):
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

    /// Next event as raw JSON. `Ok(None)` means the
    /// server closed the connection. Non-JSON text frames pass
    /// through as JSON strings; protocol ping/pong/frame messages
    /// are handled internally and never returned.
    pub async fn next_event_raw(&mut self) -> Result<Option<serde_json::Value>, WsError> {
        match self.next_text().await? {
            None => Ok(None),
            Some(text) => Ok(Some(match serde_json::from_str(&text) {
                Ok(value) => value,
                Err(_) => serde_json::Value::String(text),
            })),
        }
    }

    /// Next text frame verbatim (typed decode goes through here,
    /// straight from the string -- no intermediate Value DOM).
    pub async fn next_text(&mut self) -> Result<Option<String>, WsError> {
        loop {
            match self.stream.next().await {
                None => return Ok(None),
                Some(Err(error)) => {
                    return Err(WsError::Transport(error.to_string()));
                }
                Some(Ok(Message::Text(text))) => {
                    return Ok(Some(text.to_string()));
                }
                Some(Ok(Message::Binary(bytes))) => {
                    if let Ok(text) = String::from_utf8(bytes.to_vec()) {
                        return Ok(Some(text));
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

#[allow(dead_code)]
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
    let mut request = tokio_tungstenite::tungstenite::client::IntoClientRequest::into_client_request(ws_url)
        .map_err(|error| WsError::Transport(error.to_string()))?;
    request.headers_mut().insert(
        "user-agent",
        "guilder-generated-ws-client".parse().expect("static header"),
    );
    let (stream, _response) = if scheme == "wss" {
        tokio_tungstenite::client_async_tls(request, tcp)
            .await
            .map_err(|error| WsError::Transport(error.to_string()))?
    } else {
        tokio_tungstenite::client_async(request, tokio_tungstenite::MaybeTlsStream::Plain(tcp))
            .await
            .map_err(|error| WsError::Transport(error.to_string()))?
    };
    Ok(stream)
}
'''


def _ws_models(spec: dict):
    """(RustModels, event variant names) for an AsyncAPI spec.

    Registers every component schema, each subscribe channel's typed
    subscription, each channel event payload (`channel`-discriminated
    messages) as `<Channel>Event`, and a `WsEvent` union over them
    (Unknown(Value) fallback for unmodelled channels).
    """
    models = RustModels(spec)
    models.register_components()
    channels = collect_ws_channels(spec)
    variants = []
    taken: set = set()
    for channel in channels:
        if channel.subscription_schema is not None:
            models.type_expr(
                channel.subscription_schema,
                f"{rust_type_name(channel.name)}Subscription")
        for message_name, node in channel.event_payloads:
            resolved = _resolve(spec, node or {})
            props = resolved.get("properties") or {}
            channel_prop = props.get("channel") or props.get("e") or {}
            channel_prop = _resolve(spec, channel_prop)
            enum = channel_prop.get("enum") or []
            wire = str(enum[0]) if len(enum) == 1 else str(
                channel_prop.get("example") or channel.address)
            type_name = models.register_named(
                f"{rust_type_name(wire)}Event", node)
            variant = _rust_variant_name(wire, taken)
            variants.append((variant, type_name, node, wire))
            _ = message_name
    if variants:
        definition = _ModelDef(
            name="WsEvent", schema={"oneOf": [v[2] for v in variants]},
            kind="union",
            variants=[(v[0], v[1], v[2]) for v in variants],
            discriminator=[(v[3], v[0], v[1]) for v in variants],
            expanded=True)
        if "WsEvent" not in models.defs:
            models.defs["WsEvent"] = definition
            models.order.append("WsEvent")
    return models, [v[0] for v in variants]


def generate_rust_ws(spec: dict, ws_spec_sha256: str,
                     models: RustModels = None,
                     event_variants: list = None) -> str:
    channels = collect_ws_channels(spec)
    servers = ws_servers(spec)
    ping = ws_ping_method(spec)
    if models is None:
        models, event_variants = _ws_models(spec)
    title = _clean_comment(str(spec["info"].get("title", "API")))
    subscribe_channels = [c for c in channels if c.subscription_type]
    lines = [
        f"// Code generated by guilder converter {CONVERTER_VERSION}. DO NOT EDIT.",
        f"// Source spec: {title} {spec['info']['version']} "
        f"(sha256 {ws_spec_sha256})",
        "// Regenerate from the spec; hand edits will be overwritten.",
        "",
        "//! Generated WebSocket client from the AsyncAPI spec: one",
        "//! typed `subscribe_*`/`unsubscribe_*` helper per subscribe",
        "//! channel (subscription models in [`crate::ws_models`]),",
        "//! events as the typed `ws_models::WsEvent` union via",
        "//! `next_event` (raw JSON via `next_event_raw`). Unknown",
        "//! channels/fields/enum values are preserved.",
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
    if event_variants:
        first = False
        lines.extend([
            "    /// Next event as the typed `ws_models::WsEvent` union.",
            "    /// `Ok(None)` means the server closed the connection;",
            "    /// unmodelled channels decode as `WsEvent::Unknown`.",
            "    pub async fn next_event(&mut self) "
            "-> Result<Option<crate::ws_models::WsEvent>, WsError> {",
            "        match self.next_text().await? {",
            "            None => Ok(None),",
            "            Some(text) => Ok(Some(",
            "                crate::ws_models::WsEvent::from_json_str(&text)"
            ".unwrap_or_else(|_| {",
            "                    crate::ws_models::WsEvent::Unknown("
            "serde_json::Value::Null)",
            "                }),",
            "            )),",
            "        }",
            "    }",
        ])
    for channel in subscribe_channels:
        if channel.style == "channel":
            for method in ("subscribe", "unsubscribe"):
                if not first:
                    lines.append("")
                first = False
                helper = f"{method}_{rust_method_name(channel.name)}"
                args = "".join(
                    f", {rust_method_name(pn)}: {pt}"
                    for pn, pt in channel.params)
                if channel.auth:
                    args += ", auth: Option<&str>"
                rendered = channel.address
                for pn, _pt in channel.params:
                    rendered = rendered.replace(
                        "{" + pn + "}",
                        "{" + rust_method_name(pn) + "}")
                lines.append(
                    f"    /// {method.capitalize()} channel "
                    f"`{channel.address}` (type+channel style).")
                lines.append(
                    f"    pub async fn {helper}(&mut self{args}) "
                    "-> Result<(), WsError> {")
                lines.append(
                    f"        let channel = format!({_toml_string(rendered)});")
                if channel.auth:
                    lines.append(
                        "        let mut message = serde_json::json!({"
                        f"\"type\": {_toml_string(method)}, "
                        "\"channel\": channel});")
                    lines.append("        if let Some(auth) = auth {")
                    lines.append(
                        "            message[\"auth\"] = "
                        "serde_json::Value::String(auth.to_string());")
                    lines.append("        }")
                else:
                    lines.append(
                        "        let message = serde_json::json!({"
                        f"\"type\": {_toml_string(method)}, "
                        "\"channel\": channel});")
                lines.append("        self.send_json(message).await")
                lines.append("    }")
            continue
        sub_t = "serde_json::Value"
        if channel.subscription_schema is not None:
            sub_t = models.type_expr(
                channel.subscription_schema,
                f"{rust_type_name(channel.name)}Subscription")
            if sub_t != "serde_json::Value":
                sub_t = f"crate::ws_models::{sub_t}"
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
                         f"subscription: {sub_t}) "
                         "-> Result<(), WsError> {")
            if len(signature) <= 100:  # rustfmt-clean by construction
                lines.append(signature)
            else:
                lines.append(f"    pub async fn {helper}(")
                lines.append("        &mut self,")
                lines.append(f"        subscription: {sub_t},")
                lines.append("    ) -> Result<(), WsError> {")
            if sub_t != "serde_json::Value":
                lines.append(
                    "        let subscription = serde_json::to_value(&subscription)")
                lines.append(
                    "            .map_err(|error| "
                    "WsError::InvalidSubscription(error.to_string()))?;")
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
            ws_spec_path: Path = None,
            signing_descriptor_path: Path = None) -> dict:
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
    signing_descriptor = None
    if signing_descriptor_path is not None:
        if "rust" not in languages:
            raise SpecError(
                "--signing-descriptor requires the rust target "
                "(signing generation is Rust-only)")
        signing_descriptor = load_signing_descriptor(
            signing_descriptor_path.read_bytes())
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
                ws_spec_sha256=ws_spec_sha256,
                signing_descriptor=signing_descriptor).items():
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
    parser.add_argument("--signing-descriptor", type=Path, default=None,
                        help="YAML/JSON x-signing descriptor overlay for "
                             "when the spec's info.x-signing is absent or "
                             "incomplete; Rust target only, writes "
                             "rust/src/signing.rs")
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
    if args.signing_descriptor and "rust" not in languages:
        parser.error("--signing-descriptor requires the rust target "
                     "(--languages rust --rust-crate <name>)")
    try:
        result = convert(args.spec, args.out, args.go_package, languages,
                         rust_crate=args.rust_crate,
                         rust_crate_version=args.rust_crate_version,
                         ws_spec_path=args.ws_spec,
                         signing_descriptor_path=args.signing_descriptor)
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
