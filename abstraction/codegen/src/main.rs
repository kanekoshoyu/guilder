use serde::{de, Deserialize, Deserializer, Serialize};
use std::fmt::{self};

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
enum ProgrammingLanguage {
    Rust,
    Python,
    Go,
}
impl ProgrammingLanguage {
    pub fn file_extension(&self) -> &'static str {
        match self {
            Self::Rust => "rs",
            Self::Python => "py",
            Self::Go => "go",
        }
    }
    pub fn alias(&self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Python => "python",
            Self::Go => "go",
        }
    }
}

#[derive(Deserialize, Debug, Clone)]
struct YamlConfig {
    #[serde(default)]
    metadata: Metadata,
    #[serde(skip)]
    content_sha256: String,
    traits: Vec<Trait>,
    structs: Vec<Struct>,
    #[serde(default)]
    enums: Vec<Enum>,
    // trading.yaml is the ONLY abstraction source (2026-12-21):
    // exchange + liquidation surface folded in declaratively, with
    // non-modelable behaviour in `rust_impls` verbatim blocks.
    #[serde(default)]
    constants: Vec<Constant>,
    #[serde(default)]
    enums_extra: Vec<Enum>,
    #[serde(default)]
    structs_extra: Vec<Struct>,
    #[serde(default)]
    traits_extra: Vec<Trait>,
    #[serde(default)]
    rust_impls: Vec<RustImpl>,
}

#[derive(Deserialize, Debug, Clone, Default)]
struct Metadata { #[serde(default)] version: String }
#[derive(Deserialize, Debug, Clone)]
struct Constant {
    name: String,
    description: Option<String>,
    #[serde(rename = "type")]
    const_type: String,
    value: String,
}

#[derive(Deserialize, Debug, Clone)]
struct RustImpl {
    #[allow(dead_code)]
    name: String,
    code: String,
}

impl YamlConfig {
    fn merged(mut self) -> Self {
        self.enums.extend(self.enums_extra.drain(..));
        self.structs.extend(self.structs_extra.drain(..));
        self.traits.extend(self.traits_extra.drain(..));
        self
    }
}

#[derive(Deserialize, Debug, Clone)]
struct Enum {
    name: String,
    description: Option<String>,
    #[serde(default)]
    derives: Vec<String>,
    values: Vec<EnumValue>,
}

#[derive(Deserialize, Debug, Clone)]
struct EnumValue {
    name: String,
    description: Option<String>,
    #[serde(default)]
    fields: Vec<StructValue>,
}

#[derive(Deserialize, Debug, Clone)]
struct Trait {
    name: String,
    description: Option<String>,
    #[serde(default)]
    r#async: bool,
    #[serde(default)]
    supertraits: Vec<String>,
    #[serde(default = "default_true")]
    template: bool,
    methods: Vec<TraitMethod>,
}

fn default_true() -> bool {
    true
}

#[derive(Deserialize, Debug, Clone)]
struct TraitMethod {
    name: String,
    description: Option<String>,
    // Per-method override; None inherits the trait flag. Sync
    // accessors inside an async trait set `async: false`.
    #[serde(default)]
    r#async: Option<bool>,
    #[serde(default)]
    default_rust: Option<String>,
    return_type: ValueType,
    #[serde(default)]
    // default to empty vec when not provided
    args: Vec<TraitMethodArgument>,
}

#[derive(Deserialize, Debug, Clone)]
struct TraitMethodArgument {
    name: String,
    #[serde(rename = "type")]
    arg_type: ValueType,
}

#[derive(Deserialize, Debug, Clone)]
struct Struct {
    name: String,
    description: String,
    #[serde(default)]
    derives: Vec<String>,
    // Tuple-struct fields (newtypes / handle); private in Rust.
    #[serde(default)]
    tuple: Vec<String>,
    values: Vec<StructValue>,
}

#[derive(Deserialize, Debug, Clone)]
struct StructValue {
    name: String,
    #[serde(rename = "type")]
    value_type: ValueType,
    #[serde(default)]
    #[allow(dead_code)]
    description: Option<String>,
}

// TODO implement the serde for ValueType::List
#[derive(Serialize, Debug, Clone)]
#[serde(rename_all = "lowercase")]
enum ValueType {
    I8,
    I16,
    I32,
    I64,
    I128,
    U8,
    U16,
    U32,
    U64,
    U128,
    F32,
    F64,
    Decimal,
    Bool,
    Char,
    #[serde(rename = "String")]
    String,
    #[serde(rename = "()")]
    Unit,
    // Represents a lazy pull-based sequence, from Iterator<T: ValueType>
    Iter(Box<ValueType>),
    // Represents an async push-based stream (e.g. WebSocket), from Stream<T: ValueType>
    Stream(Box<ValueType>),
    // Represents arrays of a specific type, from Vec<T: ValueType>
    List(Box<ValueType>),
    // Represents arrays of a specific type, from HashMap<T: ValueType, U: ValueType>
    Map {
        key_type: Box<ValueType>,
        value_type: Box<ValueType>,
    },
    // types that are defined in the yaml itself, and should be printed directly in outcome
    CustomType(String),
}
impl ValueType {
    pub fn to_string(&self, language: ProgrammingLanguage) -> String {
        self.to_string_async(language, false)
    }

    pub fn to_string_async(&self, language: ProgrammingLanguage, is_async: bool) -> String {
        match language {
            ProgrammingLanguage::Rust => match self {
                Self::I8 => "i8".into(),
                Self::I16 => "i16".into(),
                Self::I32 => "i32".into(),
                Self::I64 => "i64".into(),
                Self::I128 => "i128".into(),
                Self::U8 => "u8".into(),
                Self::U16 => "u16".into(),
                Self::U32 => "u32".into(),
                Self::U64 => "u64".into(),
                Self::U128 => "u128".into(),
                Self::F32 => "f32".into(),
                Self::F64 => "f64".into(),
                Self::Decimal => "Decimal".into(),
                Self::Bool => "bool".into(),
                Self::Char => "char".into(),
                Self::String => "String".into(),
                Self::Unit => "()".into(),
                Self::Stream(item_type) => {
                    format!(
                        "BoxStream<{}>",
                        item_type.to_string_async(ProgrammingLanguage::Rust, is_async)
                    )
                }
                Self::Iter(item_type) => {
                    format!(
                        "impl Iterator<Item = {}>",
                        item_type.to_string_async(ProgrammingLanguage::Rust, is_async)
                    )
                }
                Self::List(item_type) => {
                    format!(
                        "Vec<{}>",
                        item_type.to_string_async(ProgrammingLanguage::Rust, is_async)
                    )
                }
                Self::Map {
                    key_type,
                    value_type,
                } => {
                    format!(
                        "HashMap<{}, {}>",
                        key_type.to_string_async(ProgrammingLanguage::Rust, is_async),
                        value_type.to_string_async(ProgrammingLanguage::Rust, is_async)
                    )
                }
                Self::CustomType(type_str) => type_str.clone(),
            },
            ProgrammingLanguage::Python => match self {
                Self::I8
                | Self::I16
                | Self::I32
                | Self::I64
                | Self::I128
                | Self::U8
                | Self::U16
                | Self::U32
                | Self::U64
                | Self::U128 => "int".into(),
                Self::F32 | Self::F64 => "float".into(),
                Self::Decimal => "str".into(),
                Self::Bool => "bool".into(),
                Self::Char | Self::String => "str".into(),
                Self::Unit => "None".to_string(),
                Self::Stream(item_type) => {
                    // Stream is always async push — maps to AsyncIterator regardless of trait flag
                    let inner = item_type.to_string_async(ProgrammingLanguage::Python, is_async);
                    format!("AsyncIterator[{}]", inner)
                }
                Self::Iter(item_type) => {
                    let inner = item_type.to_string_async(ProgrammingLanguage::Python, is_async);
                    if is_async {
                        format!("AsyncIterator[{}]", inner)
                    } else {
                        format!("Iterator[{}]", inner)
                    }
                }
                Self::List(item_type) => {
                    format!(
                        "list[{}]",
                        item_type.to_string_async(ProgrammingLanguage::Python, is_async)
                    )
                }
                Self::Map {
                    key_type,
                    value_type,
                } => {
                    format!(
                        "dict[{}, {}]",
                        key_type.to_string_async(ProgrammingLanguage::Python, is_async),
                        value_type.to_string_async(ProgrammingLanguage::Python, is_async)
                    )
                }
                // Rust-isms (Result<..>, Option<Decimal>, &[u8; 32], ..)
                // are sanitized recursively; verbatim Rust syntax is not
                // valid Python (Result<bool, String> was a SyntaxError).
                Self::CustomType(type_str) => py_type_str(type_str),
            },
            ProgrammingLanguage::Go => go_value_type(self),
        }
    }
}

impl<'de> Deserialize<'de> for ValueType {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct ValueTypeVisitor;

        impl<'de> de::Visitor<'de> for ValueTypeVisitor {
            type Value = ValueType;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("a string representing a Rust type, like Vec<i64>")
            }

            fn visit_str<E>(self, value: &str) -> Result<ValueType, E>
            where
                E: de::Error,
            {
                parse_value_type(value).map_err(de::Error::custom)
            }
        }

        deserializer.deserialize_str(ValueTypeVisitor)
    }
}

/// Find the position of the first comma at angle-bracket depth 0.
/// This correctly handles nested generics like `HashMap<Vec<i32>, f64>`.
fn find_top_level_comma(s: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in s.char_indices() {
        match c {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => return Some(i),
            _ => {}
        }
    }
    None
}

fn parse_value_type(value: &str) -> Result<ValueType, String> {
    if value.starts_with("Stream<") && value.ends_with('>') {
        let inner_type_str = &value[7..value.len() - 1];
        let inner_type = parse_value_type(inner_type_str)?;
        Ok(ValueType::Stream(Box::new(inner_type)))
    } else if value.starts_with("Iterator<") && value.ends_with('>') {
        let inner_type_str = &value[9..value.len() - 1];
        let inner_type = parse_value_type(inner_type_str)?;
        Ok(ValueType::Iter(Box::new(inner_type)))
    } else if value.starts_with("Vec<") && value.ends_with('>') {
        let inner_type_str = &value[4..value.len() - 1];
        let inner_type = parse_value_type(inner_type_str)?;
        Ok(ValueType::List(Box::new(inner_type)))
    } else if value.starts_with("HashMap<") && value.ends_with('>') {
        let inner = &value[8..value.len() - 1];
        let comma_pos = find_top_level_comma(inner)
            .ok_or_else(|| format!("HashMap type missing comma: {}", value))?;
        let key_type_str = inner[..comma_pos].trim();
        let value_type_str = inner[comma_pos + 1..].trim();
        let key_type = parse_value_type(key_type_str)?;
        let value_type = parse_value_type(value_type_str)?;
        Ok(ValueType::Map {
            key_type: Box::new(key_type),
            value_type: Box::new(value_type),
        })
    } else {
        match value {
            "i8" => Ok(ValueType::I8),
            "i16" => Ok(ValueType::I16),
            "i32" => Ok(ValueType::I32),
            "i64" => Ok(ValueType::I64),
            "i128" => Ok(ValueType::I128),
            "u8" => Ok(ValueType::U8),
            "u16" => Ok(ValueType::U16),
            "u32" => Ok(ValueType::U32),
            "u64" => Ok(ValueType::U64),
            "u128" => Ok(ValueType::U128),
            "f32" => Ok(ValueType::F32),
            "f64" => Ok(ValueType::F64),
            "Decimal" => Ok(ValueType::Decimal),
            "bool" => Ok(ValueType::Bool),
            "char" => Ok(ValueType::Char),
            "String" => Ok(ValueType::String),
            "()" => Ok(ValueType::Unit),
            type_str => Ok(ValueType::CustomType(type_str.to_string())),
        }
    }
}

fn parse_yaml(file_path: impl AsRef<std::path::Path>) -> YamlConfig {
    let file_content = std::fs::read_to_string(file_path).expect("Failed to read YAML file");
    let mut config: YamlConfig = serde_yaml::from_str(&file_content).expect("Failed to parse YAML");
    use sha2::Digest;
    config.content_sha256 = format!("{:x}", sha2::Sha256::digest(file_content.as_bytes()));
    assert!(!config.metadata.version.is_empty(), "trading.yaml metadata.version required (ABS-1)");
    config
}

fn uses_decimal(vt: &ValueType) -> bool {
    match vt {
        ValueType::Decimal => true,
        ValueType::List(inner) | ValueType::Stream(inner) | ValueType::Iter(inner) => {
            uses_decimal(inner)
        }
        ValueType::Map {
            key_type,
            value_type,
        } => uses_decimal(key_type) || uses_decimal(value_type),
        _ => false,
    }
}

fn codegen_str_rust(config: YamlConfig) -> String {
    let language = ProgrammingLanguage::Rust;
    let mut code = String::new();

    // dependencies
    fn uses_map(vt: &ValueType) -> bool {
        match vt {
            ValueType::Map { .. } => true,
            ValueType::List(inner) | ValueType::Stream(inner) | ValueType::Iter(inner) => {
                uses_map(inner)
            }
            ValueType::CustomType(s) => s.contains("HashMap"),
            _ => false,
        }
    }
    let has_map = config
        .structs
        .iter()
        .any(|s| s.values.iter().any(|v| uses_map(&v.value_type)))
        || config.traits.iter().any(|tr| {
            tr.methods
                .iter()
                .any(|m| uses_map(&m.return_type) || m.args.iter().any(|a| uses_map(&a.arg_type)))
        });
    code.push_str("// GENERATED from abstraction/trading.yaml by abstraction/codegen.\n");
    code.push_str("// Do not edit: trading.yaml is the only source.\n\n");
    code.push_str("use async_trait::async_trait;\n");
    if has_map {
        code.push_str("use std::collections::HashMap;\n");
    }
    if !config.rust_impls.is_empty() {
        code.push_str("use std::collections::BTreeMap;\n");
        code.push_str("use std::fmt;\n");
        code.push_str("use std::sync::Arc;\n");
    }
    let has_stream = config.traits.iter().any(|tr| {
        tr.r#async
            && tr
                .methods
                .iter()
                .any(|m| matches!(m.return_type, ValueType::Stream(_)))
    });
    let has_decimal = config
        .structs
        .iter()
        .any(|s| s.values.iter().any(|v| uses_decimal(&v.value_type)))
        || config.traits.iter().any(|tr| {
            tr.methods.iter().any(|m| {
                uses_decimal(&m.return_type) || m.args.iter().any(|a| uses_decimal(&a.arg_type))
            })
        });
    if has_decimal {
        code.push_str("use rust_decimal::Decimal;\n");
    }
    code.push_str("use serde::{Deserialize, Serialize};\n");
    if has_stream {
        code.push_str("use std::pin::Pin;\n");
        code.push_str("use futures_core::Stream;\n");
        code.push_str(
            "\npub type BoxStream<T> = Pin<Box<dyn Stream<Item = T> + Send + 'static>>;\n",
        );
    }
    code.push('\n');

    code.push_str(&format!("pub const TRADING_YAML_VERSION: &str = {:?};\n", config.metadata.version));
    code.push_str(&format!("pub const TRADING_YAML_SHA256: &str = {:?};\n\n", config.content_sha256));
    // constants
    for c in &config.constants {
        if let Some(desc) = &c.description {
            code.push_str(&format!("/// {}\n", desc));
        }
        code.push_str(&format!(
            "pub const {}: {} = {};\n\n",
            c.name, c.const_type, c.value
        ));
    }

    // enums
    for en in &config.enums {
        if let Some(desc) = &en.description {
            code.push_str(&format!("/// {}\n", desc));
        }
        if en.derives.is_empty() {
            code.push_str("#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]\n");
        } else {
            code.push_str(&format!("#[derive({})]\n", en.derives.join(", ")));
        }
        code.push_str(&format!("pub enum {} {{\n", en.name));
        for value in &en.values {
            if let Some(desc) = &value.description {
                code.push_str(&format!("\t/// {}\n", desc));
            }
            if value.fields.is_empty() {
                code.push_str(&format!("\t{},\n", value.name));
            } else {
                code.push_str(&format!("\t{} {{\n", value.name));
                for f in &value.fields {
                    code.push_str(&format!(
                        "\t\t{}: {},\n",
                        f.name,
                        f.value_type.to_string(ProgrammingLanguage::Rust)
                    ));
                }
                code.push_str("\t},\n");
            }
        }
        code.push_str("}\n\n");
    }

    // structs
    for st in &config.structs {
        code.push_str(&format!("/// {}\n", st.description));
        if st.derives.is_empty() {
            code.push_str("#[derive(Debug, Clone)]\n");
        } else {
            code.push_str(&format!("#[derive({})]\n", st.derives.join(", ")));
        }
        if !st.tuple.is_empty() {
            code.push_str(&format!(
                "pub struct {}({});\n\n",
                st.name,
                st.tuple.join(", ")
            ));
            continue;
        }
        code.push_str(&format!("pub struct {} {{\n", st.name));
        for value in &st.values {
            code.push_str(&format!(
                "\tpub {}: {},\n",
                value.name,
                value.value_type.to_string(ProgrammingLanguage::Rust)
            ));
        }
        code.push_str("}\n\n");
    }

    // traits
    for tr in &config.traits {
        if let Some(description) = &tr.description {
            code.push_str(&format!("/// {}\n", description));
        }
        if tr.r#async {
            // async-trait keeps `dyn`-compatibility for client impls that use
            // #[async_trait] themselves (HL client does). The bare
            // #[allow(async_fn_in_trait)] variant breaks their impl blocks
            // (E0195 lifetime mismatches) — restored per 8690389.
            code.push_str("#[async_trait]\n");
            code.push_str("#[allow(async_fn_in_trait)]\n");
        }
        code.push_str("#[allow(clippy::too_many_arguments)]\n");
        if tr.supertraits.is_empty() {
            code.push_str(&format!("pub trait {} {{\n", tr.name));
        } else {
            code.push_str(&format!(
                "pub trait {}: {} {{\n",
                tr.name,
                tr.supertraits.join(" + ")
            ));
        }

        for method in &tr.methods {
            let mut args: Vec<String> = vec!["&self".to_string()];
            args.extend(method.args.iter().map(|arg| {
                format!(
                    "{}: {}",
                    arg.name,
                    arg.arg_type.to_string_async(language, tr.r#async)
                )
            }));
            let args_str = args.join(", ");

            if let Some(description) = &method.description {
                code.push_str(&format!("\t/// {}\n", description));
            }
            let is_streaming = matches!(method.return_type, ValueType::Stream(_));
            let method_async = method.r#async.unwrap_or(tr.r#async);
            let fn_keyword = if method_async && !is_streaming {
                "async fn"
            } else {
                "fn"
            };
            match &method.default_rust {
                Some(body) => code.push_str(&format!(
                    "\t{} {}({}) -> {} {{ {} }}\n",
                    fn_keyword,
                    method.name,
                    args_str,
                    method.return_type.to_string_async(language, tr.r#async),
                    body
                )),
                None => code.push_str(&format!(
                    "\t{} {}({}) -> {};\n",
                    fn_keyword,
                    method.name,
                    args_str,
                    method.return_type.to_string_async(language, tr.r#async)
                )),
            }
        }

        code.push_str("}\n\n");
    }

    // Behaviour blocks from trading.yaml `rust_impls`, verbatim.
    for block in &config.rust_impls {
        code.push_str(&block.code);
        code.push_str("\n\n");
    }

    code
}

fn codegen_str_python(config: YamlConfig) -> String {
    let language = ProgrammingLanguage::Python;
    let mut code = String::new();

    let has_async = config.traits.iter().any(|t| t.r#async);

    code.push_str("# GENERATED from abstraction/trading.yaml by abstraction/codegen.\n");
    code.push_str("# Do not edit: trading.yaml is the only source.\n");
    // Lazy annotations: forward references between generated classes
    // must not fail at import time.
    code.push_str("from __future__ import annotations\n\n");
    // Import the necessary ABC modules at the top
    code.push_str("from abc import ABC, abstractmethod\n");
    code.push_str("from enum import Enum\n");
    if has_async {
        code.push_str("from typing import Iterator, AsyncIterator\n");
    } else {
        code.push_str("from typing import Iterator\n");
    }
    code.push('\n');
    // Provenance parity with the Rust/Go targets (CONV-GP-2.2).
    code.push_str(&format!("TRADING_YAML_VERSION = {:?}\n", config.metadata.version));
    code.push_str(&format!("TRADING_YAML_SHA256 = {:?}\n\n", config.content_sha256));
    for c in &config.constants {
        code.push_str(&format!("{} = {}\n", c.name, c.value));
    }
    if !config.constants.is_empty() {
        code.push('\n');
    }

    // enums
    for en in &config.enums {
        code.push_str(&format!("class {}(Enum):\n", en.name));
        if let Some(desc) = &en.description {
            code.push_str(&format!("\t\"\"\"{}\"\"\"\n", desc));
        }
        for (i, value) in en.values.iter().enumerate() {
            code.push_str(&format!("\t{} = {}\n", value.name, i + 1));
        }
        code.push('\n');
    }

    // structs
    for st in &config.structs {
        code.push_str(&format!("class {}:\n", st.name));
        code.push_str(&format!("\t\"\"\"{}\"\"\"\n", st.description));
        if !st.tuple.is_empty() {
            code.push_str("\tdef __init__(self, value):\n\t\tself.value = value\n\n");
            continue;
        }
        code.push_str("\tdef __init__(self");
        let mut field_definitions = String::new();
        let mut init_body = String::new();
        for field in &st.values {
            field_definitions.push_str(&format!(
                ", {}: {}",
                field.name,
                field.value_type.to_string(ProgrammingLanguage::Python)
            ));
            init_body.push_str(&format!("\t\tself.{} = {}\n", field.name, field.name));
        }

        code.push_str(&format!("{}):\n", field_definitions));
        code.push_str(&init_body);
        code.push('\n');
    }

    // traits
    for tr in &config.traits {
        let bases: Vec<&str> = tr
            .supertraits
            .iter()
            .map(|s| s.as_str())
            .filter(|s| *s != "Send" && *s != "Sync")
            .collect();
        if bases.is_empty() {
            code.push_str(&format!("class {}(ABC):\n", tr.name));
        } else {
            code.push_str(&format!("class {}({}):\n", tr.name, bases.join(", ")));
        }
        if let Some(description) = &tr.description {
            code.push_str(&format!("\t\"\"\"{}\"\"\"\n", description));
        }
        for method in &tr.methods {
            let mut args: Vec<String> = vec!["self".to_string()];
            args.extend(method.args.iter().map(|arg| {
                format!(
                    "{}: {}",
                    arg.name,
                    arg.arg_type.to_string_async(language, tr.r#async)
                )
            }));
            let args_str = args.join(", ");

            code.push_str("\t@abstractmethod\n");
            let def_keyword = if method.r#async.unwrap_or(tr.r#async) {
                "async def"
            } else {
                "def"
            };
            code.push_str(&format!(
                "\t{} {}({}) -> {}:\n",
                def_keyword,
                method.name,
                args_str,
                method.return_type.to_string_async(language, tr.r#async)
            ));
            if let Some(description) = &method.description {
                code.push_str(&format!("\t\t\"\"\"{}\"\"\"\n", description));
            }
            code.push_str("\t\tpass\n\n");
        }

        code.push('\n');
    }

    code
}

// ---- Go + Python type sanitizers (CONV-GP-2.1 / 2.2) ----
// trading.yaml custom types carry Rust syntax (Result<T, String>,
// Option<Decimal>, &[u8; 32], Arc<dyn Exchange>, ...). Both targets
// parse that syntax recursively instead of printing it verbatim.

/// Inner text of `Name<...>` when `s` is exactly that generic form.
fn strip_generic<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    s.strip_prefix(name)?.strip_prefix('<')?.strip_suffix('>')
}

/// Split generic arguments on top-level commas: `Vec<Position>, String`
/// -> ["Vec<Position>", "String"].
fn split_top_level_args(s: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut rest = s;
    while let Some(pos) = find_top_level_comma(rest) {
        args.push(rest[..pos].trim().to_string());
        rest = &rest[pos + 1..];
    }
    args.push(rest.trim().to_string());
    args
}

/// snake_case / SCREAMING_SNAKE -> PascalCase, with Go initialisms.
fn pascal_case(s: &str) -> String {
    let mut out = String::new();
    for part in s.split('_').filter(|p| !p.is_empty()) {
        match part {
            "id" => out.push_str("ID"),
            "oi" => out.push_str("OI"),
            _ => {
                let mut chars = part.chars();
                if let Some(first) = chars.next() {
                    out.extend(first.to_uppercase());
                    let rest: String = chars.collect();
                    // SCREAMING parts (constants) fold to Capitalized.
                    if rest.chars().all(|c| !c.is_ascii_lowercase()) {
                        out.push_str(&rest.to_lowercase());
                    } else {
                        out.push_str(&rest);
                    }
                }
            }
        }
    }
    out
}

/// snake_case -> camelCase for Go parameter names; keywords get `_`.
fn camel_case(s: &str) -> String {
    let pascal = pascal_case(s);
    let mut chars = pascal.chars();
    let camel = match chars.next() {
        Some(first) => first.to_lowercase().collect::<String>() + chars.as_str(),
        None => pascal,
    };
    const GO_KEYWORDS: [&str; 25] = [
        "break", "case", "chan", "const", "continue", "default", "defer",
        "else", "fallthrough", "for", "func", "go", "goto", "if", "import",
        "interface", "map", "package", "range", "return", "select", "struct",
        "switch", "type", "var",
    ];
    if GO_KEYWORDS.contains(&camel.as_str()) {
        format!("{}_", camel)
    } else {
        camel
    }
}

/// One `// Name: description` doc comment (description flattened to one
/// line); empty when there is no description.
fn go_doc(indent: &str, name: &str, description: Option<&str>) -> String {
    match description {
        Some(desc) if !desc.trim().is_empty() => {
            format!("{}// {}: {}\n", indent, name, desc.split_whitespace().collect::<Vec<_>>().join(" "))
        }
        _ => String::new(),
    }
}

/// Rust type string -> Go type. Mapping: Decimal -> string (exact
/// decimal text, never float), Option<T> -> *T (nil = absent),
/// Vec<T>/&[T] -> []T, HashMap/BTreeMap -> map, &str -> string,
/// usize -> uint64, [u8; N] -> [N]byte, Arc<dyn T>/dyn T -> T.
/// Result<T, E> in a nested position (e.g. streamed) -> Result[T];
/// a direct method return is unwrapped by `go_return_type` instead.
/// i128/u128 have no Go counterpart and map to string like Decimal.
fn go_type_str(s: &str) -> String {
    let s = s.trim();
    if let Some(rest) = s.strip_prefix('&') {
        // &str, &[T], &[u8; 32], &'static str, &T: Go takes the value;
        // Option<&T> re-adds the pointer in the Option branch below.
        let rest = rest.trim();
        let rest = match rest.strip_prefix('\'') {
            Some(after_lifetime) => after_lifetime
                .split_once(char::is_whitespace)
                .map(|(_, tail)| tail.trim())
                .unwrap_or(rest),
            None => rest,
        };
        return go_type_str(rest);
    }
    if let Some(inner) = strip_generic(s, "Option") {
        return format!("*{}", go_type_str(inner));
    }
    if let Some(inner) = strip_generic(s, "Vec") {
        // Vec<u8> is []byte, the Go byte-slice idiom.
        return if inner.trim() == "u8" {
            "[]byte".into()
        } else {
            format!("[]{}", go_type_str(inner))
        };
    }
    if let Some(inner) = strip_generic(s, "Stream") {
        return format!("<-chan {}", go_type_str(inner));
    }
    if let Some(inner) = strip_generic(s, "Iterator") {
        return format!("func() ({}, bool)", go_type_str(inner));
    }
    if let Some(inner) = strip_generic(s, "Result") {
        let args = split_top_level_args(inner);
        return format!("Result[{}]", go_type_str(&args[0]));
    }
    for map_name in ["HashMap", "BTreeMap"] {
        if let Some(inner) = strip_generic(s, map_name) {
            let args = split_top_level_args(inner);
            assert!(args.len() == 2, "{} needs key and value: {}", map_name, s);
            return format!("map[{}]{}", go_type_str(&args[0]), go_type_str(&args[1]));
        }
    }
    if let Some(inner) = strip_generic(s, "Arc") {
        return go_type_str(inner);
    }
    if let Some(inner) = strip_generic(s, "Box") {
        let inner = inner.trim();
        return if inner.starts_with("dyn ") {
            go_type_str(inner)
        } else {
            format!("*{}", go_type_str(inner))
        };
    }
    if let Some(rest) = s.strip_prefix("dyn ") {
        return go_type_str(rest);
    }
    if let Some(rest) = s.strip_prefix("impl ") {
        return go_type_str(rest);
    }
    if s.starts_with('[') && s.ends_with(']') {
        let inner = &s[1..s.len() - 1];
        if let Some((elem, len)) = inner.split_once(';') {
            // [u8; 32] -> [32]byte.
            let elem = if elem.trim() == "u8" { "byte".into() } else { go_type_str(elem) };
            return format!("[{}]{}", len.trim(), elem);
        }
        return if inner.trim() == "u8" {
            "[]byte".into()
        } else {
            format!("[]{}", go_type_str(inner))
        };
    }
    match s {
        "i8" => "int8".into(),
        "i16" => "int16".into(),
        "i32" => "int32".into(),
        "i64" => "int64".into(),
        "u8" => "uint8".into(),
        "u16" => "uint16".into(),
        "u32" => "uint32".into(),
        "u64" => "uint64".into(),
        "f32" => "float32".into(),
        "f64" => "float64".into(),
        "bool" => "bool".into(),
        "i128" | "u128" | "Decimal" | "String" | "str" => "string".into(),
        "char" => "rune".into(),
        "usize" => "uint64".into(),
        "isize" => "int64".into(),
        "()" => "struct{}".into(),
        other => other.to_string(),
    }
}

fn go_value_type(vt: &ValueType) -> String {
    match vt {
        ValueType::I8 => "int8".into(),
        ValueType::I16 => "int16".into(),
        ValueType::I32 => "int32".into(),
        ValueType::I64 => "int64".into(),
        ValueType::I128 => "string".into(),
        ValueType::U8 => "uint8".into(),
        ValueType::U16 => "uint16".into(),
        ValueType::U32 => "uint32".into(),
        ValueType::U64 => "uint64".into(),
        ValueType::U128 => "string".into(),
        ValueType::F32 => "float32".into(),
        ValueType::F64 => "float64".into(),
        ValueType::Decimal => "string".into(),
        ValueType::Bool => "bool".into(),
        ValueType::Char => "rune".into(),
        ValueType::String => "string".into(),
        ValueType::Unit => "struct{}".into(),
        ValueType::Stream(inner) => format!("<-chan {}", go_value_type(inner)),
        ValueType::Iter(inner) => format!("func() ({}, bool)", go_value_type(inner)),
        ValueType::List(inner) => {
            if matches!(**inner, ValueType::U8) {
                "[]byte".into()
            } else {
                format!("[]{}", go_value_type(inner))
            }
        }
        ValueType::Map { key_type, value_type } => {
            format!("map[{}]{}", go_value_type(key_type), go_value_type(value_type))
        }
        ValueType::CustomType(type_str) => go_type_str(type_str),
    }
}

/// Go return clause for an interface method: `()` -> nothing,
/// `Result<T, E>` -> `(T, error)` (`Result<(), E>` -> `error`; the
/// error value carries E, e.g. ExchangeError, which implements error),
/// anything else is the plain mapped type (Stream<T> -> `<-chan T`).
fn go_return_type(vt: &ValueType) -> String {
    match vt {
        ValueType::Unit => String::new(),
        ValueType::CustomType(s) => match strip_generic(s.trim(), "Result") {
            Some(inner) => {
                let args = split_top_level_args(inner);
                assert!(args.len() == 2, "Result needs value and error: {}", s);
                if args[0] == "()" {
                    "error".into()
                } else {
                    format!("({}, error)", go_type_str(&args[0]))
                }
            }
            None => go_type_str(s),
        },
        other => go_value_type(other),
    }
}

/// Rust type string -> Python annotation. Result<T, E> -> T (errors
/// raise, Python-style), Option<T> -> `T | None`, Decimal -> str.
fn py_type_str(s: &str) -> String {
    let s = s.trim();
    if let Some(rest) = s.strip_prefix('&') {
        let rest = rest.trim();
        let rest = match rest.strip_prefix('\'') {
            Some(after_lifetime) => after_lifetime
                .split_once(char::is_whitespace)
                .map(|(_, tail)| tail.trim())
                .unwrap_or(rest),
            None => rest,
        };
        return py_type_str(rest);
    }
    if let Some(inner) = strip_generic(s, "Option") {
        return format!("{} | None", py_type_str(inner));
    }
    if let Some(inner) = strip_generic(s, "Vec") {
        return format!("list[{}]", py_type_str(inner));
    }
    if let Some(inner) = strip_generic(s, "Stream") {
        return format!("AsyncIterator[{}]", py_type_str(inner));
    }
    if let Some(inner) = strip_generic(s, "Iterator") {
        return format!("Iterator[{}]", py_type_str(inner));
    }
    if let Some(inner) = strip_generic(s, "Result") {
        let args = split_top_level_args(inner);
        return py_type_str(&args[0]);
    }
    for map_name in ["HashMap", "BTreeMap"] {
        if let Some(inner) = strip_generic(s, map_name) {
            let args = split_top_level_args(inner);
            assert!(args.len() == 2, "{} needs key and value: {}", map_name, s);
            return format!("dict[{}, {}]", py_type_str(&args[0]), py_type_str(&args[1]));
        }
    }
    for wrapper in ["Arc", "Box"] {
        if let Some(inner) = strip_generic(s, wrapper) {
            return py_type_str(inner);
        }
    }
    if let Some(rest) = s.strip_prefix("dyn ") {
        return py_type_str(rest);
    }
    if let Some(rest) = s.strip_prefix("impl ") {
        return py_type_str(rest);
    }
    if s.starts_with('[') && s.ends_with(']') {
        let inner = &s[1..s.len() - 1];
        if let Some((elem, _len)) = inner.split_once(';') {
            return if elem.trim() == "u8" {
                "bytes".into()
            } else {
                format!("list[{}]", py_type_str(elem))
            };
        }
        return format!("list[{}]", py_type_str(inner));
    }
    match s {
        "i8" | "i16" | "i32" | "i64" | "i128" | "u8" | "u16" | "u32" | "u64" | "u128"
        | "usize" | "isize" => "int".into(),
        "f32" | "f64" => "float".into(),
        "Decimal" | "String" | "str" | "char" => "str".into(),
        "bool" => "bool".into(),
        "()" => "None".into(),
        other => other.to_string(),
    }
}

/// Struct field lines, gofmt-aligned: names padded to one column,
/// types padded to the tag column when tags are present.
/// Fields are (name, type, json tag or empty).
fn go_struct_fields(fields: &[(String, String, String)]) -> String {
    let name_width = fields.iter().map(|f| f.0.len()).max().unwrap_or(0);
    let type_width = fields.iter().map(|f| f.1.len()).max().unwrap_or(0);
    let mut out = String::new();
    for (name, ty, tag) in fields {
        if tag.is_empty() {
            out.push_str(&format!("\t{:<name_width$} {}\n", name, ty));
        } else {
            out.push_str(&format!("\t{:<name_width$} {:<type_width$} `{}`\n", name, ty, tag));
        }
    }
    out
}

fn codegen_str_go(config: YamlConfig) -> String {
    let mut code = String::new();
    code.push_str("// Code generated from abstraction/trading.yaml by abstraction/codegen. DO NOT EDIT.\n\n");
    code.push_str("// Package guilderabstraction is the Go form of the Guilder trading\n");
    code.push_str("// abstraction defined in abstraction/trading.yaml, the only source.\n");
    code.push_str("//\n");
    code.push_str("// Type mapping: Decimal is string (exact decimal text, never float),\n");
    code.push_str("// Option<T> is *T (nil means absent), Stream<T> is <-chan T, and a\n");
    code.push_str("// method returning Result<T, E> returns (T, error); streamed results\n");
    code.push_str("// arrive as Result[T] values on the channel.\n");
    code.push_str("package guilderabstraction\n\n");

    // Provenance (CONV-GP-2.2), same values as the Rust/Python targets.
    let provenance = [
        ("TradingYamlVersion", config.metadata.version.clone()),
        ("TradingYamlSha256", config.content_sha256.clone()),
    ];
    let width = provenance.iter().map(|(name, _)| name.len()).max().unwrap_or(0);
    code.push_str("// Provenance of this generated package: the trading.yaml it was\n");
    code.push_str("// generated from. Verify TradingYamlSha256 when pinning a version.\n");
    code.push_str("const (\n");
    for (name, value) in &provenance {
        code.push_str(&format!("\t{:<width$} = {:?}\n", name, value));
    }
    code.push_str(")\n\n");

    // constants
    for c in &config.constants {
        let name = pascal_case(&c.name);
        code.push_str(&go_doc("", &name, c.description.as_deref()));
        code.push_str(&format!("const {} {} = {}\n\n", name, go_type_str(&c.const_type), c.value));
    }

    // Streamed Result<T, E> element type (direct returns unwrap to
    // (T, error) instead; see go_return_type).
    code.push_str("// Result is one streamed outcome: Value on success, Err on failure.\n");
    code.push_str("type Result[T any] struct {\n");
    code.push_str(&go_struct_fields(&[
        ("Value".into(), "T".into(), String::new()),
        ("Err".into(), "error".into(), String::new()),
    ]));
    code.push_str("}\n\n");

    // enums: plain enums are typed string consts; an enum whose
    // variants carry fields (ExchangeError) becomes a struct with a
    // Kind discriminator plus the union of variant fields, and an
    // Error() method so it can travel as a Go error value.
    let type_names: Vec<&str> = config
        .enums
        .iter()
        .map(|e| e.name.as_str())
        .chain(config.structs.iter().map(|s| s.name.as_str()))
        .collect();
    for en in &config.enums {
        let has_fields = en.values.iter().any(|v| !v.fields.is_empty());
        if !has_fields {
            code.push_str(&go_doc("", &en.name, en.description.as_deref()));
            code.push_str(&format!("type {} string\n\n", en.name));
            let consts: Vec<(String, String)> = en
                .values
                .iter()
                .map(|v| (format!("{}{}", en.name, v.name), v.name.clone()))
                .collect();
            let width = consts.iter().map(|(name, _)| name.len()).max().unwrap_or(0);
            code.push_str("const (\n");
            for (name, value) in &consts {
                code.push_str(&format!("\t{:<width$} {} = {:?}\n", name, en.name, value));
            }
            code.push_str(")\n\n");
            continue;
        }
        let kind_name = format!("{}Kind", en.name);
        assert!(
            !type_names.contains(&kind_name.as_str()),
            "generated kind type {} collides with a trading.yaml type",
            kind_name
        );
        code.push_str(&format!("// {} discriminates {} variants.\n", kind_name, en.name));
        code.push_str(&format!("type {} string\n\n", kind_name));
        let consts: Vec<(String, String)> = en
            .values
            .iter()
            .map(|v| (format!("{}{}", kind_name, v.name), v.name.clone()))
            .collect();
        let width = consts.iter().map(|(name, _)| name.len()).max().unwrap_or(0);
        code.push_str("const (\n");
        for (name, value) in &consts {
            code.push_str(&format!("\t{:<width$} {} = {:?}\n", name, kind_name, value));
        }
        code.push_str(")\n\n");

        let mut fields: Vec<(String, String, String)> =
            vec![("Kind".into(), kind_name.clone(), "json:\"kind\"".into())];
        let mut seen: Vec<String> = Vec::new();
        let mut has_message = false;
        for value in &en.values {
            for f in &value.fields {
                if seen.contains(&f.name) {
                    continue;
                }
                seen.push(f.name.clone());
                has_message |= f.name == "message";
                let ty = go_value_type(&f.value_type);
                let omitempty = if ty.starts_with('*') { ",omitempty" } else { "" };
                fields.push((
                    pascal_case(&f.name),
                    ty,
                    format!("json:\"{}{}\"", f.name, omitempty),
                ));
            }
        }
        code.push_str(&go_doc("", &en.name, en.description.as_deref()));
        code.push_str(&format!("type {} struct {{\n", en.name));
        code.push_str(&go_struct_fields(&fields));
        code.push_str("}\n\n");
        code.push_str(&format!("// Error implements the error interface for {}.\n", en.name));
        code.push_str(&format!("func (e {}) Error() string {{\n", en.name));
        if has_message {
            code.push_str("\tif e.Message != \"\" {\n");
            code.push_str("\t\treturn string(e.Kind) + \": \" + e.Message\n");
            code.push_str("\t}\n");
        }
        code.push_str("\treturn string(e.Kind)\n");
        code.push_str("}\n\n");
    }

    // structs: exported fields, json tags keep the trading.yaml names.
    for st in &config.structs {
        code.push_str(&go_doc("", &st.name, Some(&st.description)));
        let mut fields: Vec<(String, String, String)> = Vec::new();
        if !st.tuple.is_empty() {
            // Tuple struct (newtype/handle): exported Value field(s).
            for (i, ty) in st.tuple.iter().enumerate() {
                let (name, json_name) = if i == 0 {
                    ("Value".to_string(), "value".to_string())
                } else {
                    (format!("Value{}", i), format!("value{}", i))
                };
                fields.push((name, go_type_str(ty), format!("json:\"{}\"", json_name)));
            }
        } else {
            for value in &st.values {
                let ty = go_value_type(&value.value_type);
                let omitempty = if ty.starts_with('*') { ",omitempty" } else { "" };
                fields.push((
                    pascal_case(&value.name),
                    ty,
                    format!("json:\"{}{}\"", value.name, omitempty),
                ));
            }
        }
        if fields.is_empty() {
            code.push_str(&format!("type {} struct{{}}\n\n", st.name));
        } else {
            code.push_str(&format!("type {} struct {{\n", st.name));
            code.push_str(&go_struct_fields(&fields));
            code.push_str("}\n\n");
        }
    }

    // traits -> interfaces; supertraits embed (Send/Sync have no Go form).
    for tr in &config.traits {
        code.push_str(&go_doc("", &tr.name, tr.description.as_deref()));
        code.push_str(&format!("type {} interface {{\n", tr.name));
        for supertrait in tr.supertraits.iter().filter(|s| *s != "Send" && *s != "Sync") {
            code.push_str(&format!("\t{}\n", supertrait));
        }
        for method in &tr.methods {
            let name = pascal_case(&method.name);
            code.push_str(&go_doc("\t", &name, method.description.as_deref()));
            let args: Vec<String> = method
                .args
                .iter()
                .map(|arg| format!("{} {}", camel_case(&arg.name), go_value_type(&arg.arg_type)))
                .collect();
            let ret = go_return_type(&method.return_type);
            if ret.is_empty() {
                code.push_str(&format!("\t{}({})\n", name, args.join(", ")));
            } else {
                code.push_str(&format!("\t{}({}) {}\n", name, args.join(", "), ret));
            }
        }
        code.push_str("}\n\n");
    }

    // gofmt: exactly one trailing newline.
    let mut code = code.trim_end().to_string();
    code.push('\n');
    code
}

fn collect_custom_types(vt: &ValueType, out: &mut Vec<String>) {
    match vt {
        ValueType::CustomType(s) => {
            if !out.contains(s) {
                out.push(s.clone());
            }
        }
        ValueType::List(inner) | ValueType::Stream(inner) | ValueType::Iter(inner) => {
            collect_custom_types(inner, out)
        }
        ValueType::Map {
            key_type,
            value_type,
        } => {
            collect_custom_types(key_type, out);
            collect_custom_types(value_type, out);
        }
        _ => {}
    }
}

fn codegen_client_rust(struct_name: &str, config: &YamlConfig) -> String {
    let language = ProgrammingLanguage::Rust;
    let mut code = String::new();

    // collect custom types used across all traits
    let mut custom_types: Vec<String> = Vec::new();
    for tr in config.traits.iter().filter(|t| t.template) {
        for method in &tr.methods {
            collect_custom_types(&method.return_type, &mut custom_types);
            for arg in &method.args {
                collect_custom_types(&arg.arg_type, &mut custom_types);
            }
        }
    }

    // imports: custom_types hold verbatim type strings (e.g.
    // "Result<Vec<Position>, String>"); import only the bare
    // abstraction type names inside them, root-only (0.1.30).
    let mut import_types: Vec<String> = vec!["BoxStream".to_string()];
    for ty in &custom_types {
        for ident in ty.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
            if ident.is_empty()
                || !ident.chars().next().unwrap().is_ascii_uppercase()
                || matches!(
                    ident,
                    "Result" | "Option" | "Vec" | "HashMap" | "String" | "Decimal"
                )
                || import_types.iter().any(|x| x == ident)
            {
                continue;
            }
            import_types.push(ident.to_string());
        }
    }
    code.push_str(&format!(
        "use guilder_abstraction::{{self, {}}};\n",
        import_types.join(", ")
    ));
    code.push_str("use async_trait::async_trait;\n");
    code.push_str("use rust_decimal::Decimal;\n");
    code.push_str("use std::collections::HashMap;\n");
    let has_stream = config.traits.iter().any(|tr| {
        tr.r#async
            && tr
                .methods
                .iter()
                .any(|m| matches!(m.return_type, ValueType::Stream(_)))
    });
    if has_stream {
        code.push_str("use futures_util::stream;\n");
    }
    code.push_str("use reqwest::Client;\n\n");

    // struct definition
    code.push_str(&format!(
        "#[allow(dead_code)]\npub struct {} {{\n    client: Client,\n}}\n\n",
        struct_name
    ));

    // new() constructor
    code.push_str(&format!(
        "impl {} {{\n    pub fn new() -> Self {{\n        {} {{ client: Client::new() }}\n    }}\n}}\n\n",
        struct_name, struct_name
    ));

    // trait impl stubs
    for tr in config.traits.iter().filter(|t| t.template) {
        let allow = if tr.r#async {
            "#[allow(unused_variables)]\n#[async_trait]\n"
        } else {
            "#[allow(unused_variables)]\n"
        };
        code.push_str(&format!(
            "{}impl guilder_abstraction::{} for {} {{\n",
            allow, tr.name, struct_name
        ));
        for method in &tr.methods {
            let mut args: Vec<String> = vec!["&self".to_string()];
            args.extend(method.args.iter().map(|a| {
                format!(
                    "{}: {}",
                    a.name,
                    a.arg_type.to_string_async(language, tr.r#async)
                )
            }));
            let args_str = args.join(", ");
            let is_streaming = matches!(method.return_type, ValueType::Stream(_));
            let fn_keyword = if tr.r#async && !is_streaming {
                "async fn"
            } else {
                "fn"
            };
            let body = if is_streaming {
                "Box::pin(stream::empty())"
            } else if matches!(method.return_type, ValueType::Unit) {
                ""
            } else {
                "Err(\"not implemented\".to_string())"
            };
            code.push_str(&format!(
                "    {} {}({}) -> {} {{\n        {}\n    }}\n\n",
                fn_keyword,
                method.name,
                args_str,
                method.return_type.to_string_async(language, tr.r#async),
                body
            ));
        }
        code.push_str("}\n\n");
    }

    code
}

fn codegen_template_cargo_toml() -> String {
    r#"[package]
name = "guilder-client-<exchange>"
version = "0.1.0"
edition = "2021"

[dependencies]
guilder-abstraction = { version = "0.2.0" }
async-trait = "0.1"
rust_decimal = "1"
reqwest = { version = "0.12", features = ["json"] }
futures-core = "0.3"
futures-util = "0.3"
serde = { version = "1", features = ["derive"] }
serde_json = "1"
tokio = { version = "1", features = ["rt-multi-thread", "macros"] }
"#
    .to_string()
}

fn codegen_template(config: &YamlConfig, output_base: &str) {
    let dir = format!("{}/guilder-client-template", output_base);
    let src_dir = format!("{}/src", dir);

    if let Err(e) = std::fs::create_dir_all(&src_dir) {
        println!("error creating template dir: {e}");
        return;
    }

    let cargo_path = format!("{}/Cargo.toml", dir);
    if let Err(e) = std::fs::write(&cargo_path, codegen_template_cargo_toml()) {
        println!("error writing {cargo_path}: {e}");
    } else {
        println!("generated {cargo_path}");
    }

    let client_path = format!("{}/src/client.rs", dir);
    let code = codegen_client_rust("ExchangeClient", config);
    if let Err(e) = std::fs::write(&client_path, code) {
        println!("error writing {client_path}: {e}");
    } else {
        println!("generated {client_path}");
    }
}

fn codegen(
    config: YamlConfig,
    language: ProgrammingLanguage,
    output_path: impl AsRef<std::path::Path>,
) -> Result<(), std::io::Error> {
    let base = output_path.as_ref().to_path_buf();
    let codegen_str = match language {
        ProgrammingLanguage::Rust => codegen_str_rust(config),
        ProgrammingLanguage::Python => codegen_str_python(config),
        ProgrammingLanguage::Go => codegen_str_go(config),
    };
    let output_path = match language {
        ProgrammingLanguage::Rust => format!(
            "{}/{}/src/guilder_abstraction.{}",
            output_path.as_ref().display(),
            language.alias(),
            language.file_extension()
        ),
        ProgrammingLanguage::Python | ProgrammingLanguage::Go => format!(
            "{}/{}/guilder_abstraction.{}",
            output_path.as_ref().display(),
            language.alias(),
            language.file_extension()
        ),
    };

    if language.alias() == "rust" {
        let lib_path = format!("{}/rust/src/lib.rs", base.display());
        let lib = "//! GENERATED from abstraction/trading.yaml by abstraction/codegen.
//! Do not edit: trading.yaml is the only source; there are no
//! hand-written modules beside the generated file.
//!
//! ROOT-ONLY UNIFORMITY: every public item is flat at the crate
//! root. No submodules by design (the 0.1.29 `exchange::` /
//! `liquidation::` paths are gone and must not be restored).

pub mod guilder_abstraction;
pub use guilder_abstraction::*;
";
        if let Err(e) = std::fs::write(&lib_path, lib) {
            println!("error writing {lib_path}: {e}");
        }
    }
    let output_path = std::path::Path::new(&output_path);
    if let Some(parent) = output_path.parent() {
        if !parent.exists() {
            std::fs::create_dir_all(parent)?;
        }
    }
    if !output_path.exists() {
        std::fs::File::create(output_path)?;
    }
    std::fs::write(output_path, codegen_str)
}

fn main() {
    let config = parse_yaml("../trading.yaml").merged();
    let output_path = "../target";
    let languages = [
        ProgrammingLanguage::Rust,
        ProgrammingLanguage::Python,
        ProgrammingLanguage::Go,
    ];
    // let languages = [ProgrammingLanguage::Python];
    for language in languages {
        if let Err(e) = codegen(config.clone(), language, output_path) {
            println!("error: {e}");
        }
    }
    codegen_template(&config, "../../client");
}
