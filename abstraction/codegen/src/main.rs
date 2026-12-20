use serde::{de, Deserialize, Deserializer, Serialize};
use std::fmt::{self};

#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
enum ProgrammingLanguage {
    Rust,
    Python,
}
impl ProgrammingLanguage {
    pub fn file_extension(&self) -> &'static str {
        match self {
            Self::Rust => "rs",
            Self::Python => "py",
        }
    }
    pub fn alias(&self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::Python => "python",
        }
    }
}

#[derive(Deserialize, Debug, Clone)]
struct YamlConfig {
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
    // Public module paths re-exported in the generated lib.rs
    // (exchange::/liquidation::, as in 0.1.29). Items are defined
    // once in the single generated file; modules only re-export.
    #[serde(default)]
    modules: Vec<Module>,
}

#[derive(Deserialize, Debug, Clone)]
struct Module {
    name: String,
    description: Option<String>,
    items: Vec<String>,
}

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
                Self::CustomType(type_str) => match type_str.as_str() {
                    "&str" | "&'static str" => "str".into(),
                    "usize" => "int".into(),
                    "[u8; 32]" | "&[u8; 32]" => "bytes".into(),
                    other if other.starts_with("BTreeMap<") => {
                        format!("dict[{}]", &other[9..other.len() - 1])
                    }
                    other if other.starts_with("Option<") => {
                        format!("{} | None", &other[7..other.len() - 1])
                    }
                    other if other.starts_with("&[") => {
                        format!("list[{}]", &other[2..other.len() - 1])
                    }
                    other if other.starts_with('&') => other[1..].to_string(),
                    other => other.to_string(),
                },
            },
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
    let config: YamlConfig = serde_yaml::from_str(&file_content).expect("Failed to parse YAML");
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

    // Import the necessary ABC modules at the top
    code.push_str("from abc import ABC, abstractmethod\n");
    code.push_str("from enum import Enum\n");
    if has_async {
        code.push_str("from typing import Iterator, AsyncIterator\n");
    } else {
        code.push_str("from typing import Iterator\n");
    }
    code.push('\n');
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

    // imports
    if custom_types.is_empty() {
        code.push_str("use guilder_abstraction;\n");
    } else {
        code.push_str(&format!(
            "use guilder_abstraction::{{self, {}}};\n",
            custom_types.join(", ")
        ));
    }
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
            "#[allow(unused_variables)]\n#[allow(async_fn_in_trait)]\n"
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
guilder-abstraction = { version = "0.1" }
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

/// Generated lib.rs: flat re-export at crate root plus one inline
/// re-export module per yaml `modules:` entry, so module paths
/// (`exchange::Exchange`, `liquidation::LiquidationMap`) resolve
/// exactly as they did when those were hand-written files, with no
/// hand-written module beside the generated file. Fails loud if a
/// module lists an item the yaml does not declare.
fn codegen_lib_rust(config: &YamlConfig) -> String {
    let mut declared: Vec<&str> = Vec::new();
    declared.extend(config.traits.iter().map(|t| t.name.as_str()));
    declared.extend(config.structs.iter().map(|s| s.name.as_str()));
    declared.extend(config.enums.iter().map(|e| e.name.as_str()));
    declared.extend(config.constants.iter().map(|c| c.name.as_str()));
    // Free functions/constants defined in rust_impls verbatim blocks.
    let impl_code: String = config
        .rust_impls
        .iter()
        .map(|r| r.code.as_str())
        .collect::<Vec<_>>()
        .join("\n");

    let mut lib = String::from(
        "//! GENERATED from abstraction/trading.yaml by abstraction/codegen.\n\
         //! Do not edit: trading.yaml is the only source; there are no\n\
         //! hand-written modules beside the generated file. The\n\
         //! `exchange`/`liquidation` modules below are generated\n\
         //! re-exports of the single generated file, restoring the\n\
         //! 0.1.29 module paths with no hand-written code.\n\
         \n\
         pub mod guilder_abstraction;\n\
         pub use guilder_abstraction::*;\n",
    );
    for module in &config.modules {
        let mut seen: Vec<&str> = Vec::new();
        for item in &module.items {
            assert!(
                !seen.contains(&item.as_str()),
                "trading.yaml modules: duplicate item {item} in module {}",
                module.name
            );
            seen.push(item.as_str());
            let in_impls = impl_code.contains(&format!("pub fn {item}("))
                || impl_code.contains(&format!("pub const {item}"));
            assert!(
                declared.contains(&item.as_str()) || in_impls,
                "trading.yaml modules: item {item} in module {} is not declared in trading.yaml",
                module.name
            );
        }
        lib.push('\n');
        if let Some(description) = &module.description {
            lib.push_str(&format!("/// {description}\n"));
        }
        lib.push_str(&format!("pub mod {} {{\n", module.name));
        lib.push_str("    pub use crate::guilder_abstraction::{\n");
        for item in &module.items {
            lib.push_str(&format!("        {item},\n"));
        }
        lib.push_str("    };\n}\n");
    }
    lib
}

fn codegen(
    config: YamlConfig,
    language: ProgrammingLanguage,
    output_path: impl AsRef<std::path::Path>,
) -> Result<(), std::io::Error> {
    let base = output_path.as_ref().to_path_buf();
    let lib_rs = codegen_lib_rust(&config);
    let codegen_str = match language {
        ProgrammingLanguage::Rust => codegen_str_rust(config),
        ProgrammingLanguage::Python => codegen_str_python(config),
    };
    let output_path = match language {
        ProgrammingLanguage::Rust => format!(
            "{}/{}/src/guilder_abstraction.{}",
            output_path.as_ref().display(),
            language.alias(),
            language.file_extension()
        ),
        ProgrammingLanguage::Python => format!(
            "{}/{}/guilder_abstraction.{}",
            output_path.as_ref().display(),
            language.alias(),
            language.file_extension()
        ),
    };

    if language.alias() == "rust" {
        let lib_path = format!("{}/rust/src/lib.rs", base.display());
        if let Err(e) = std::fs::write(&lib_path, lib_rs) {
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
    let languages = [ProgrammingLanguage::Rust, ProgrammingLanguage::Python];
    // let languages = [ProgrammingLanguage::Python];
    for language in languages {
        if let Err(e) = codegen(config.clone(), language, output_path) {
            println!("error: {e}");
        }
    }
    codegen_template(&config, "../../client");
}
