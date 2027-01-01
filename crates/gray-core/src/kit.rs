use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value};

use crate::agent::ToolOutput;
use crate::message::ToolDef;

pub const NAME: &str = "kit";
pub const LEGACY_NAME: &str = "toolbox";
const BUILTIN: &str = "bash";

pub const LINE_BYTES: usize = 100;
pub const MAX_MENU_BYTES: usize = 32 * 1024;
const DEFAULT_LIMIT: usize = 5;
const MAX_LIMIT: usize = 20;

pub fn is_kit_name(name: &str) -> bool {
    name == NAME || name == LEGACY_NAME
}

pub fn request_tools(all: &[ToolDef]) -> Vec<ToolDef> {
    all.iter()
        .find(|t| t.name == BUILTIN)
        .cloned()
        .into_iter()
        .collect()
}

pub fn hidden(all: &[ToolDef]) -> impl Iterator<Item = &ToolDef> {
    all.iter()
        .filter(|t| t.name != BUILTIN && !is_kit_name(&t.name))
}

fn short_line(name: &str, description: &str) -> String {
    let budget = LINE_BYTES.saturating_sub(name.len() + 4);
    let end = description
        .match_indices(". ")
        .map(|(i, _)| i)
        .find(|&i| {
            let word = description[..i]
                .rsplit(char::is_whitespace)
                .next()
                .unwrap_or("");
            let word = word.trim_start_matches(|c: char| !c.is_alphanumeric());
            !word.contains('.') && !matches!(word, "etc" | "vs" | "approx")
        })
        .unwrap_or(description.len());
    let first = description[..end]
        .trim()
        .trim_end_matches('.')
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let text = if first.len() <= budget {
        first
    } else {
        let mut cut = first.floor_char_boundary(budget.saturating_sub(1));
        if let Some(sp) = first[..cut].rfind(' ') {
            cut = sp;
        }
        format!("{}…", &first[..cut])
    };
    if text.is_empty() {
        format!("- {name}")
    } else {
        format!("- {name}: {text}")
    }
}

fn call_name(all: &[ToolDef], t: &ToolDef) -> String {
    let short = t
        .name
        .strip_prefix("mcp__")
        .and_then(|rest| rest.split_once("__"))
        .filter(|(server, tool)| {
            !matches!(*server, "list" | "search" | "help" | "open")
                && resolve_target(all, &[server.to_string(), tool.to_string()])
                    .is_some_and(|(name, _)| name == t.name)
        });
    match short {
        Some((server, tool)) => format!("{server} {tool}"),
        None => t.name.clone(),
    }
}

fn lines<'a>(all: &[ToolDef], defs: impl Iterator<Item = &'a ToolDef>) -> String {
    let mut out = String::new();
    for t in defs {
        let line = short_line(&call_name(all, t), &t.description);
        if out.len() + line.len() + 1 > MAX_MENU_BYTES {
            out.push_str("- … more: run `kit search <query>`\n");
            break;
        }
        out.push_str(&line);
        out.push('\n');
    }
    out
}

pub fn list_text(all: &[ToolDef]) -> String {
    let items: Vec<&ToolDef> = hidden(all).collect();
    if items.is_empty() {
        return "No kit tools available.".to_string();
    }
    lines(all, items.into_iter())
}

pub fn search_text(all: &[ToolDef], query: &str, limit: usize) -> String {
    let limit = limit.clamp(1, MAX_LIMIT);
    let words: Vec<String> = query
        .split_whitespace()
        .map(|w| w.to_ascii_lowercase())
        .collect();
    let mut scored: Vec<(usize, &ToolDef)> = hidden(all)
        .map(|t| {
            let name = t.name.to_ascii_lowercase();
            let desc = t.description.to_ascii_lowercase();
            let score = words
                .iter()
                .map(|w| {
                    3 * usize::from(name.contains(w.as_str()))
                        + usize::from(desc.contains(w.as_str()))
                })
                .sum();
            (score, t)
        })
        .filter(|(s, _)| *s > 0 || words.is_empty())
        .collect();
    scored.sort_by_key(|s| std::cmp::Reverse(s.0));
    if scored.is_empty() {
        return format!("No tools match '{query}'.");
    }
    lines(all, scored.into_iter().take(limit).map(|(_, t)| t))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum TypeKind {
    Null,
    Boolean,
    Integer,
    Number,
    String,
    Array,
    Object,
}

impl TypeKind {
    fn name(self) -> &'static str {
        match self {
            Self::Null => "null",
            Self::Boolean => "boolean",
            Self::Integer => "integer",
            Self::Number => "number",
            Self::String => "string",
            Self::Array => "array",
            Self::Object => "object",
        }
    }
}

#[derive(Clone, Debug, Default)]
struct Shape {
    types: Option<BTreeSet<TypeKind>>,
    choices: Option<Vec<Value>>,
    properties: BTreeMap<String, Shape>,
    required: BTreeSet<String>,
    items: Option<Box<Shape>>,
    additional: Option<Box<Shape>>,
    additional_closed: bool,
    description: Option<String>,
    default: Option<Value>,
}

const MAX_SHAPE_DEPTH: usize = 8;
const MAX_REF_DEPTH: usize = 16;

fn type_kind(name: &str) -> Option<TypeKind> {
    match name {
        "null" => Some(TypeKind::Null),
        "boolean" => Some(TypeKind::Boolean),
        "integer" => Some(TypeKind::Integer),
        "number" => Some(TypeKind::Number),
        "string" => Some(TypeKind::String),
        "array" => Some(TypeKind::Array),
        "object" => Some(TypeKind::Object),
        _ => None,
    }
}

fn same_json(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => {
            if a.as_i64().is_some()
                || a.as_u64().is_some()
                || b.as_i64().is_some()
                || b.as_u64().is_some()
            {
                a == b
            } else {
                a.as_f64() == b.as_f64()
            }
        }
        _ => a == b,
    }
}

fn choice_intersection(old: Option<Vec<Value>>, new: Vec<Value>) -> Option<Vec<Value>> {
    match old {
        None => Some(new),
        Some(existing) => Some(
            existing
                .into_iter()
                .filter(|v| new.iter().any(|n| same_json(v, n)))
                .collect(),
        ),
    }
}

fn union_choices(a: Option<Vec<Value>>, b: Option<Vec<Value>>) -> Option<Vec<Value>> {
    match (a, b) {
        (Some(mut values), Some(other)) => {
            for v in other {
                if !values.iter().any(|old| same_json(old, &v)) {
                    values.push(v);
                }
            }
            Some(values)
        }
        _ => None,
    }
}

fn intersect_choices(a: Option<Vec<Value>>, b: Option<Vec<Value>>) -> Option<Vec<Value>> {
    match (a, b) {
        (Some(values), None) | (None, Some(values)) => Some(values),
        (Some(a), Some(b)) => Some(
            a.into_iter()
                .filter(|v| b.iter().any(|n| same_json(v, n)))
                .collect(),
        ),
        (None, None) => None,
    }
}

fn union_types(
    a: Option<BTreeSet<TypeKind>>,
    b: Option<BTreeSet<TypeKind>>,
) -> Option<BTreeSet<TypeKind>> {
    match (a, b) {
        (None, _) | (_, None) => None,
        (Some(mut a), Some(b)) => {
            a.extend(b);
            Some(a)
        }
    }
}

fn intersect_types(
    a: Option<BTreeSet<TypeKind>>,
    b: Option<BTreeSet<TypeKind>>,
) -> Option<BTreeSet<TypeKind>> {
    match (a, b) {
        (None, types) | (types, None) => types,
        (Some(a), Some(b)) => Some(a.intersection(&b).copied().collect()),
    }
}

fn union_additional(a: Option<Box<Shape>>, b: Option<Box<Shape>>) -> Option<Box<Shape>> {
    match (a, b) {
        (Some(a), Some(b)) => Some(Box::new(union_shapes(*a, *b))),
        _ => None,
    }
}

fn intersect_additional(a: Option<Box<Shape>>, b: Option<Box<Shape>>) -> Option<Box<Shape>> {
    match (a, b) {
        (Some(a), Some(b)) => Some(Box::new(intersect_shapes(*a, *b))),
        (Some(shape), None) | (None, Some(shape)) => Some(shape),
        (None, None) => None,
    }
}

fn union_shapes(a: Shape, b: Shape) -> Shape {
    let mut properties = BTreeMap::new();
    for (key, left) in &a.properties {
        if let Some(right) = b.properties.get(key) {
            properties.insert(key.clone(), union_shapes(left.clone(), right.clone()));
        } else {
            properties.insert(key.clone(), left.clone());
        }
    }
    for (key, right) in &b.properties {
        if !a.properties.contains_key(key) {
            properties.insert(key.clone(), right.clone());
        }
    }
    let required = a.required.intersection(&b.required).cloned().collect();
    let items = match (a.items, b.items) {
        (Some(a), Some(b)) => Some(Box::new(union_shapes(*a, *b))),
        _ => None,
    };
    Shape {
        types: union_types(a.types, b.types),
        choices: union_choices(a.choices, b.choices),
        properties,
        required,
        items,
        additional: union_additional(a.additional, b.additional),
        additional_closed: a.additional_closed && b.additional_closed,
        description: a.description.or(b.description),
        default: a.default.or(b.default),
    }
}

fn intersect_shapes(a: Shape, b: Shape) -> Shape {
    let mut properties = BTreeMap::new();
    for (key, left) in &a.properties {
        if let Some(right) = b.properties.get(key) {
            properties.insert(key.clone(), intersect_shapes(left.clone(), right.clone()));
        } else {
            properties.insert(key.clone(), left.clone());
        }
    }
    for (key, right) in &b.properties {
        if !a.properties.contains_key(key) {
            properties.insert(key.clone(), right.clone());
        }
    }
    let mut required = a.required.clone();
    required.extend(b.required);
    let items = match (a.items, b.items) {
        (Some(a), Some(b)) => Some(Box::new(intersect_shapes(*a, *b))),
        (Some(items), None) | (None, Some(items)) => Some(items),
        (None, None) => None,
    };
    Shape {
        types: intersect_types(a.types, b.types),
        choices: intersect_choices(a.choices, b.choices),
        properties,
        required,
        items,
        additional: intersect_additional(a.additional, b.additional),
        additional_closed: a.additional_closed || b.additional_closed,
        description: a.description.or(b.description),
        default: a.default.or(b.default),
    }
}

fn ref_part(part: &str) -> String {
    part.replace("~1", "/").replace("~0", "~")
}

fn local_ref_target<'a>(root: &'a Value, reference: &str) -> Option<&'a Value> {
    if reference == "#" {
        return Some(root);
    }
    let path = reference.strip_prefix("#/")?;
    let mut current = root;
    for part in path.split('/') {
        let part = ref_part(part);
        if let Some(items) = current.as_array() {
            let index = part.parse::<usize>().ok()?;
            current = items.get(index)?;
        } else {
            current = current.get(&part)?;
        }
    }
    Some(current)
}

fn direct_shape(root: &Value, spec: &Value, depth: usize, refs: &mut Vec<String>) -> Shape {
    let mut out = Shape::default();
    let Some(obj) = spec.as_object() else {
        return out;
    };
    if let Some(type_value) = obj.get("type") {
        let mut kinds = BTreeSet::new();
        match type_value {
            Value::String(name) => {
                if let Some(kind) = type_kind(name) {
                    kinds.insert(kind);
                }
            }
            Value::Array(names) => {
                for name in names.iter().filter_map(Value::as_str) {
                    if let Some(kind) = type_kind(name) {
                        kinds.insert(kind);
                    }
                }
            }
            _ => {}
        }
        if !kinds.is_empty() {
            out.types = Some(kinds);
        }
    }
    if obj.get("nullable").and_then(Value::as_bool) == Some(true)
        && let Some(types) = out.types.as_mut()
    {
        types.insert(TypeKind::Null);
    }
    if let Some(value) = obj.get("const") {
        out.choices = choice_intersection(out.choices, vec![value.clone()]);
    }
    if let Some(values) = obj.get("enum").and_then(Value::as_array) {
        out.choices = choice_intersection(out.choices, values.clone());
    }
    if let Some(props) = obj.get("properties").and_then(Value::as_object) {
        for (key, child) in props {
            out.properties
                .insert(key.clone(), resolve_spec(root, child, depth + 1, refs));
        }
    }
    if let Some(required) = obj.get("required").and_then(Value::as_array) {
        out.required.extend(
            required
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string),
        );
    }
    if let Some(items) = obj.get("items").filter(|v| v.is_object() || v.is_boolean()) {
        out.items = Some(Box::new(resolve_spec(root, items, depth + 1, refs)));
    }
    match obj.get("additionalProperties") {
        Some(Value::Bool(false)) => out.additional_closed = true,
        Some(additional) if additional.is_object() => {
            out.additional = Some(Box::new(resolve_spec(root, additional, depth + 1, refs)));
        }
        _ => {}
    }
    if let Some(description) = obj.get("description").and_then(Value::as_str) {
        out.description = Some(description.to_string());
    }
    if let Some(default) = obj.get("default") {
        out.default = Some(default.clone());
    }
    out
}

fn resolve_spec(root: &Value, spec: &Value, depth: usize, refs: &mut Vec<String>) -> Shape {
    if depth >= MAX_SHAPE_DEPTH || !spec.is_object() {
        return Shape::default();
    }
    let mut out = direct_shape(root, spec, depth, refs);
    if let Some(reference) = spec.get("$ref").and_then(Value::as_str)
        && refs.len() < MAX_REF_DEPTH
        && !refs.iter().any(|seen| seen == reference)
        && let Some(target) = local_ref_target(root, reference)
    {
        refs.push(reference.to_string());
        let resolved = resolve_spec(root, target, depth + 1, refs);
        refs.pop();
        out = intersect_shapes(out, resolved);
    }
    if let Some(parts) = spec.get("allOf").and_then(Value::as_array) {
        for part in parts {
            out = intersect_shapes(out, resolve_spec(root, part, depth + 1, refs));
        }
    }
    for key in ["anyOf", "oneOf"] {
        if let Some(parts) = spec.get(key).and_then(Value::as_array) {
            let mut unioned: Option<Shape> = None;
            for part in parts {
                let next = resolve_spec(root, part, depth + 1, refs);
                unioned = Some(match unioned {
                    None => next,
                    Some(previous) => union_shapes(previous, next),
                });
            }
            if let Some(unioned) = unioned {
                out = intersect_shapes(out, unioned);
            }
        }
    }
    out
}

fn resolve_shape(root: &Value, spec: &Value) -> Shape {
    resolve_spec(root, spec, 0, &mut Vec::new())
}

fn type_allows(shape: &Shape, kind: TypeKind) -> bool {
    shape
        .types
        .as_ref()
        .is_none_or(|types| types.is_empty() || types.contains(&kind))
}

fn valid_integer_json(value: &Value) -> bool {
    if value.as_i64().is_some() || value.as_u64().is_some() {
        return true;
    }
    let Some(number) = value.as_f64() else {
        return false;
    };
    number.is_finite() && number.fract() == 0.0 && number.abs() <= 9_007_199_254_740_992.0
}

fn type_matches(kind: TypeKind, value: &Value) -> bool {
    match kind {
        TypeKind::Null => value.is_null(),
        TypeKind::Boolean => value.is_boolean(),
        TypeKind::Integer => value.is_number() && valid_integer_json(value),
        TypeKind::Number => value.is_number(),
        TypeKind::String => value.is_string(),
        TypeKind::Array => value.is_array(),
        TypeKind::Object => value.is_object(),
    }
}

fn scalar_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

fn types_text(shape: &Shape) -> String {
    let Some(types) = shape.types.as_ref().filter(|types| !types.is_empty()) else {
        return "value".to_string();
    };
    types
        .iter()
        .map(|kind| kind.name())
        .collect::<Vec<_>>()
        .join("|")
}

fn expectation(shape: &Shape) -> String {
    if let Some(choices) = shape.choices.as_ref().filter(|choices| !choices.is_empty()) {
        let mut words: Vec<String> = choices.iter().take(6).map(scalar_text).collect();
        if choices.len() > 6 {
            words.push("…".into());
        }
        return format!("one of: {}", words.join(", "));
    }
    types_text(shape)
}

fn integer_literal_overflow(raw: &str) -> bool {
    let (negative, digits) = match raw.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, raw.strip_prefix('+').unwrap_or(raw)),
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    let limit = if negative {
        "9223372036854775808"
    } else {
        "18446744073709551615"
    };
    digits.len() > limit.len() || (digits.len() == limit.len() && digits > limit)
}

fn json_number_syntax(raw: &str) -> bool {
    let text = raw.strip_prefix('-').unwrap_or(raw);
    if text.is_empty() {
        return false;
    }
    let bytes = text.as_bytes();
    let mut index = 0;
    if bytes[index] == b'0' {
        index += 1;
    } else if bytes[index].is_ascii_digit() {
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
    } else {
        return false;
    }
    if index < bytes.len() && bytes[index] == b'.' {
        index += 1;
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == start {
            return false;
        }
    }
    if index < bytes.len() && matches!(bytes[index], b'e' | b'E') {
        index += 1;
        if index < bytes.len() && matches!(bytes[index], b'+' | b'-') {
            index += 1;
        }
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == start {
            return false;
        }
    }
    index == bytes.len()
}

fn parse_number_literal(raw: &str) -> Result<Value, String> {
    if integer_literal_overflow(raw) {
        return Err("integer out of range".into());
    }
    if !json_number_syntax(raw) {
        return Err("invalid number".into());
    }
    if let Ok(value) = serde_json::from_str::<Value>(raw) {
        if !value.is_number() {
            return Err("invalid number".into());
        }
        if value.as_f64().is_some_and(|n| !n.is_finite()) {
            return Err("number out of range".into());
        }
        return Ok(value);
    }
    if raw.parse::<f64>().is_ok_and(|n| n.is_infinite()) {
        return Err("number out of range".into());
    }
    Err("invalid number".into())
}

fn parse_integer_literal(raw: &str) -> Result<Value, String> {
    if integer_literal_overflow(raw) {
        return Err("integer out of range".into());
    }
    let digits = raw
        .strip_prefix('-')
        .or_else(|| raw.strip_prefix('+'))
        .unwrap_or(raw);
    if !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) {
        if raw.starts_with('-') {
            return raw
                .parse::<i64>()
                .map(Value::from)
                .map_err(|_| "integer out of range".to_string());
        }
        return digits
            .parse::<u64>()
            .map(Value::from)
            .map_err(|_| "integer out of range".to_string());
    }
    let value = serde_json::from_str::<Value>(raw).map_err(|_| "invalid integer".to_string())?;
    if value.is_number() && valid_integer_json(&value) {
        if let Some(number) = value.as_f64() {
            return Ok(Value::from(number as i64));
        }
        return Ok(value);
    }
    Err("invalid integer".into())
}

fn parse_json_number(raw: &str) -> Option<Value> {
    if integer_literal_overflow(raw) {
        return None;
    }
    let value = serde_json::from_str::<Value>(raw).ok()?;
    (value.is_number() && value.as_f64().is_some_and(|n| n.is_finite())).then_some(value)
}

fn number_allowed(shape: &Shape, value: &Value) -> bool {
    type_allows(shape, TypeKind::Number)
        || (type_allows(shape, TypeKind::Integer) && valid_integer_json(value))
}

fn bool_literal(raw: &str) -> Option<bool> {
    match raw.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" => Some(true),
        "false" | "0" | "no" => Some(false),
        _ => None,
    }
}

fn infer_untyped(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap_or_else(|_| Value::String(raw.to_string()))
}

fn type_listed(shape: &Shape, kind: TypeKind) -> bool {
    shape
        .types
        .as_ref()
        .is_some_and(|types| types.contains(&kind))
}

fn boolean_switch(shape: &Shape) -> bool {
    type_listed(shape, TypeKind::Boolean)
        && shape.types.as_ref().is_some_and(|types| {
            types
                .iter()
                .all(|kind| matches!(kind, TypeKind::Boolean | TypeKind::Null))
        })
}

fn coerce_text(raw: &str, schema: Option<&Shape>) -> Result<Value, String> {
    let Some(shape) = schema else {
        return Ok(infer_untyped(raw));
    };
    if shape
        .choices
        .as_ref()
        .is_some_and(|choices| choices.iter().any(|v| v.as_str() == Some(raw)))
    {
        return Ok(Value::String(raw.to_string()));
    }
    if shape.types.as_ref().is_none_or(|types| types.is_empty()) {
        return Ok(infer_untyped(raw));
    }
    let string = type_allows(shape, TypeKind::String);
    let integer = type_allows(shape, TypeKind::Integer);
    let number = type_allows(shape, TypeKind::Number);
    if (type_allows(shape, TypeKind::Array) || type_allows(shape, TypeKind::Object))
        && (raw.starts_with('{') || raw.starts_with('['))
        && let Ok(value) = serde_json::from_str::<Value>(raw)
        && ((value.is_array() && type_allows(shape, TypeKind::Array))
            || (value.is_object() && type_allows(shape, TypeKind::Object)))
    {
        return Ok(value);
    }
    if string && (integer || number) {
        if let Some(value) = parse_json_number(raw)
            && number_allowed(shape, &value)
        {
            let printed = value.to_string();
            if printed == raw {
                return Ok(value);
            }
        }
        return Ok(Value::String(raw.to_string()));
    }
    if string {
        return Ok(Value::String(raw.to_string()));
    }
    if raw == "null" && type_allows(shape, TypeKind::Null) {
        return Ok(Value::Null);
    }
    if type_allows(shape, TypeKind::Boolean) {
        if let Some(value) = bool_literal(raw) {
            return Ok(Value::Bool(value));
        }
        if boolean_switch(shape) {
            return Err(if raw.is_empty() {
                "empty boolean value".into()
            } else {
                "invalid boolean value".into()
            });
        }
    }
    if integer && !number {
        return parse_integer_literal(raw);
    }
    if number {
        return parse_number_literal(raw);
    }
    if type_allows(shape, TypeKind::Object) && raw.starts_with('{') {
        return serde_json::from_str(raw).map_err(|_| "invalid object".to_string());
    }
    if type_allows(shape, TypeKind::Array) && raw.starts_with('[') {
        return serde_json::from_str(raw).map_err(|_| "invalid array".to_string());
    }
    if shape.types.is_some() {
        Ok(Value::String(raw.to_string()))
    } else {
        Ok(infer_untyped(raw))
    }
}

fn coerce_json_item(value: &Value, schema: Option<&Shape>) -> Result<Value, String> {
    let Some(shape) = schema else {
        return Ok(value.clone());
    };
    match value {
        Value::String(text) => coerce_text(text, Some(shape)),
        Value::Number(number)
            if type_listed(shape, TypeKind::String)
                && !type_allows(shape, TypeKind::Number)
                && !(type_allows(shape, TypeKind::Integer) && valid_integer_json(value)) =>
        {
            Ok(Value::String(number.to_string()))
        }
        Value::Bool(value)
            if type_listed(shape, TypeKind::String) && !type_allows(shape, TypeKind::Boolean) =>
        {
            Ok(Value::String(value.to_string()))
        }
        Value::Number(_)
            if type_allows(shape, TypeKind::Integer) && !type_allows(shape, TypeKind::Number) =>
        {
            if valid_integer_json(value) {
                Ok(value.clone())
            } else {
                Err("invalid integer array item".into())
            }
        }
        Value::Array(items) if type_allows(shape, TypeKind::Array) => {
            let item_schema = shape.items.as_deref();
            items
                .iter()
                .map(|item| coerce_json_item(item, item_schema))
                .collect::<Result<Vec<_>, _>>()
                .map(Value::Array)
        }
        Value::Object(map) if type_allows(shape, TypeKind::Object) => {
            let mut out = Map::new();
            for (key, child) in map {
                let child_schema = shape.properties.get(key).or(shape.additional.as_deref());
                out.insert(key.clone(), coerce_json_item(child, child_schema)?);
            }
            Ok(Value::Object(out))
        }
        _ => Ok(value.clone()),
    }
}

fn array_leaf(shape: &Shape) -> bool {
    type_allows(shape, TypeKind::Array)
        && !type_allows(shape, TypeKind::String)
        && !type_allows(shape, TypeKind::Object)
        && !type_allows(shape, TypeKind::Boolean)
        && !type_allows(shape, TypeKind::Integer)
        && !type_allows(shape, TypeKind::Number)
}

fn array_item_error(error: String) -> String {
    if error.contains("array item") {
        error
    } else {
        format!("{error} array item")
    }
}

fn push_array_value(obj: &mut Map<String, Value>, key: String, item: Value) {
    match obj.get_mut(&key) {
        Some(Value::Array(items)) => items.push(item),
        _ => {
            obj.insert(key, Value::Array(vec![item]));
        }
    }
}

fn insert_flag(
    obj: &mut Map<String, Value>,
    key: String,
    raw: &str,
    schema: Option<&Shape>,
) -> Result<(), String> {
    if let Some(shape) = schema.filter(|shape| array_leaf(shape)) {
        let item_schema = shape.items.as_deref();
        if let Ok(Value::Array(items)) = serde_json::from_str::<Value>(raw) {
            for item in &items {
                let item = coerce_json_item(item, item_schema).map_err(array_item_error)?;
                push_array_value(obj, key.clone(), item);
            }
            if items.is_empty() && !matches!(obj.get(&key), Some(Value::Array(_))) {
                obj.insert(key, Value::Array(Vec::new()));
            }
            return Ok(());
        }
        let item = match item_schema {
            Some(item_shape)
                if type_allows(item_shape, TypeKind::Object)
                    && !type_allows(item_shape, TypeKind::String) =>
            {
                if !raw.starts_with('{') {
                    return Err("invalid object array item".into());
                }
                coerce_json_item(
                    &serde_json::from_str::<Value>(raw)
                        .map_err(|_| "invalid object array item".to_string())?,
                    Some(item_shape),
                )?
            }
            Some(item_shape)
                if type_allows(item_shape, TypeKind::Array)
                    && !type_allows(item_shape, TypeKind::String) =>
            {
                if !raw.starts_with('[') {
                    return Err("invalid array item".into());
                }
                coerce_json_item(
                    &serde_json::from_str::<Value>(raw)
                        .map_err(|_| "invalid array item".to_string())?,
                    Some(item_shape),
                )?
            }
            _ => coerce_text(raw, item_schema).map_err(array_item_error)?,
        };
        push_array_value(obj, key, item);
        return Ok(());
    }
    if let Some(shape) = schema
        && type_allows(shape, TypeKind::Array)
        && raw.starts_with('[')
        && let Ok(Value::Array(items)) = serde_json::from_str::<Value>(raw)
    {
        let item_schema = shape.items.as_deref();
        for item in &items {
            let item = coerce_json_item(item, item_schema).map_err(array_item_error)?;
            push_array_value(obj, key.clone(), item);
        }
        if items.is_empty() && !matches!(obj.get(&key), Some(Value::Array(_))) {
            obj.insert(key, Value::Array(Vec::new()));
        }
        return Ok(());
    }
    obj.insert(key, coerce_text(raw, schema)?);
    Ok(())
}

fn decorate_flag_error(path: &[String], schema: Option<&Shape>, error: String) -> String {
    if error.starts_with("--") || error.contains("conflicts with an existing") {
        return error;
    }
    let Some(shape) = schema else {
        return error;
    };
    let expected = expectation(shape);
    if expected == "value" {
        return error;
    }
    format!("--{} must be {} ({})", path.join("."), expected, error)
}

fn insert_flag_path(
    obj: &mut Map<String, Value>,
    path: &[String],
    raw: &str,
    schema: Option<&Shape>,
) -> Result<(), String> {
    insert_path_value(obj, path, raw, schema)
        .map_err(|error| decorate_flag_error(path, schema, error))
}

fn insert_path_value(
    obj: &mut Map<String, Value>,
    path: &[String],
    raw: &str,
    schema: Option<&Shape>,
) -> Result<(), String> {
    let Some((key, rest)) = path.split_first() else {
        return Ok(());
    };
    if rest.is_empty() {
        return insert_flag(obj, key.clone(), raw, schema);
    }
    let entry = obj
        .entry(key.clone())
        .or_insert_with(|| Value::Object(Map::new()));
    if entry.is_null() {
        *entry = Value::Object(Map::new());
    }
    let Some(child) = entry.as_object_mut() else {
        return Err(format!(
            "--{} conflicts with an existing non-object value",
            path.join(".")
        ));
    };
    insert_path_value(child, rest, raw, schema)
}

fn normalize_prop_key(key: &str) -> String {
    key.chars()
        .filter(|c| !matches!(c, '-' | '_'))
        .flat_map(char::to_lowercase)
        .collect()
}

fn flag_spelling(key: &str) -> String {
    key.replace('_', "-")
}

fn match_named_key(
    props: &BTreeMap<String, Shape>,
    raw_key: &str,
) -> Result<Option<String>, String> {
    if props.contains_key(raw_key) {
        return Ok(Some(raw_key.to_string()));
    }
    let wanted = normalize_prop_key(raw_key);
    let matches: Vec<&String> = props
        .keys()
        .filter(|key| normalize_prop_key(key) == wanted)
        .collect();
    match matches.len() {
        0 => Ok(None),
        1 => Ok(Some(matches[0].clone())),
        _ => Err(format!(
            "--{} is ambiguous: use {}",
            raw_key,
            matches
                .iter()
                .map(|key| format!("--{}", flag_spelling(key)))
                .collect::<Vec<_>>()
                .join(" or ")
        )),
    }
}

fn known_flags(props: &BTreeMap<String, Shape>) -> String {
    let mut flags: Vec<String> = props
        .keys()
        .take(10)
        .map(|key| format!("--{}", flag_spelling(key)))
        .collect();
    if props.len() > 10 {
        flags.push("…".into());
    }
    flags.join(" ")
}

fn unknown_flag_error(raw_key: &str, props: &BTreeMap<String, Shape>, tool: &str) -> String {
    format!(
        "unknown flag --{}; {} takes: {}",
        flag_spelling(raw_key),
        tool,
        known_flags(props)
    )
}

fn flag_path<'a>(
    root: &'a Shape,
    raw_key: &str,
    tool: &str,
) -> Result<(Vec<String>, Option<&'a Shape>), String> {
    if let Some(key) = match_named_key(&root.properties, raw_key)? {
        return Ok((vec![key.clone()], root.properties.get(&key)));
    }
    if !raw_key.contains('.') {
        if root.additional_closed {
            return Err(unknown_flag_error(raw_key, &root.properties, tool));
        }
        return Ok((vec![raw_key.to_string()], root.additional.as_deref()));
    }
    let parts: Vec<&str> = raw_key.split('.').collect();
    let Some(first) = parts.first().copied() else {
        return Ok((vec![raw_key.to_string()], root.additional.as_deref()));
    };
    let Some(first_key) = match_named_key(&root.properties, first)? else {
        if root.additional_closed {
            return Err(unknown_flag_error(raw_key, &root.properties, tool));
        }
        return Ok((
            parts.iter().map(|part| (*part).to_string()).collect(),
            root.additional.as_deref(),
        ));
    };
    let mut path = vec![first_key.clone()];
    let mut shape = root.properties.get(&first_key).unwrap();
    for index in 1..parts.len() {
        let part = parts[index];
        match match_named_key(&shape.properties, part)? {
            Some(key) => {
                path.push(key.clone());
                shape = shape.properties.get(&key).unwrap();
            }
            None => {
                if shape.additional_closed {
                    return Err(format!(
                        "unknown flag --{}; {} takes: {}",
                        raw_key,
                        path.join("."),
                        known_flags(&shape.properties)
                    ));
                }
                let leaf = shape.additional.as_deref();
                for rest in &parts[index..] {
                    path.push((*rest).to_string());
                }
                return Ok((path, leaf));
            }
        }
    }
    Ok((path, Some(shape)))
}

fn path_label(parent: &str, key: &str) -> String {
    if parent.is_empty() {
        key.to_string()
    } else {
        format!("{parent}.{key}")
    }
}

fn validate_object(shape: &Shape, obj: &Map<String, Value>, path: &str) -> Result<(), String> {
    for required in &shape.required {
        if !obj.contains_key(required) {
            let full = path_label(path, required);
            let leaf = shape.properties.get(required);
            return Err(format!(
                "--{full} is required ({})",
                leaf.map(expectation).unwrap_or_else(|| "value".into())
            ));
        }
    }
    for (key, value) in obj {
        if let Some(child) = shape.properties.get(key) {
            validate_value(child, value, &path_label(path, key))?;
        } else if shape.additional_closed {
            return Err(format!("unknown property '{}'", path_label(path, key)));
        } else if let Some(additional) = shape.additional.as_deref() {
            validate_value(additional, value, &path_label(path, key))?;
        }
    }
    Ok(())
}

fn validate_value(shape: &Shape, value: &Value, path: &str) -> Result<(), String> {
    if let Some(types) = shape.types.as_ref().filter(|types| !types.is_empty())
        && !types.iter().any(|kind| type_matches(*kind, value))
    {
        return Err(format!("--{path} must be {}", expectation(shape)));
    }
    if let Some(choices) = shape.choices.as_ref().filter(|choices| !choices.is_empty())
        && !choices.iter().any(|choice| same_json(choice, value))
    {
        return Err(format!("--{path} must be {}", expectation(shape)));
    }
    match value {
        Value::Object(map) => validate_object(shape, map, path),
        Value::Array(items) => {
            if let Some(item_shape) = shape.items.as_deref() {
                for (index, item) in items.iter().enumerate() {
                    validate_value(item_shape, item, &format!("{path}.{index}"))?;
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn type_label(shape: &Shape, depth: usize) -> String {
    if let Some(choices) = shape.choices.as_ref().filter(|choices| !choices.is_empty()) {
        let mut words: Vec<String> = choices.iter().take(5).map(scalar_text).collect();
        if choices.len() > 5 {
            words.push("…".into());
        }
        return words.join("|");
    }
    let Some(types) = shape.types.as_ref().filter(|types| !types.is_empty()) else {
        return "value".into();
    };
    types
        .iter()
        .map(|kind| match kind {
            TypeKind::Object if depth < 2 && !shape.properties.is_empty() => {
                let mut parts: Vec<String> = shape
                    .properties
                    .iter()
                    .take(4)
                    .map(|(key, child)| {
                        let mark = if shape.required.contains(key) {
                            "!"
                        } else {
                            ""
                        };
                        format!("{key}: {}{mark}", type_label(child, depth + 1))
                    })
                    .collect();
                if shape.properties.len() > 4 {
                    parts.push("…".into());
                }
                format!("{{{}}}", parts.join(", "))
            }
            TypeKind::Array if depth < 2 => {
                let item = shape
                    .items
                    .as_deref()
                    .map(|item| type_label(item, depth + 1))
                    .unwrap_or_else(|| "value".into());
                format!("{item}[]")
            }
            _ => kind.name().to_string(),
        })
        .collect::<Vec<_>>()
        .join("|")
}

fn flag_usage(key: &str, spec: &Shape) -> String {
    let flag = key.replace('_', "-");
    let ph = type_label(spec, 0);
    if ph == "boolean" {
        format!("--{flag}")
    } else {
        format!("--{flag} <{ph}>")
    }
}

fn first_paragraph(text: &str) -> String {
    text.split("\n\n")
        .next()
        .unwrap_or("")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn brief_text(text: &str, budget: usize) -> String {
    let text = first_paragraph(text);
    if text.len() <= budget {
        return text;
    }
    let mut cut = text.floor_char_boundary(budget.saturating_sub(1));
    if let Some(space) = text[..cut].rfind(' ') {
        cut = space;
    }
    format!("{}…", &text[..cut])
}

fn shell_quote(text: &str) -> String {
    if !text.is_empty()
        && text.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/' | ':' | '@' | '+' | '%')
        })
    {
        return text.to_string();
    }
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn shell_value(value: &Value) -> String {
    match value {
        Value::String(text) => shell_quote(text),
        Value::Array(_) | Value::Object(_) => shell_quote(&value.to_string()),
        other => other.to_string(),
    }
}

fn example_value(shape: &Shape) -> Value {
    if let Some(choice) = shape.choices.as_ref().and_then(|choices| choices.first()) {
        return choice.clone();
    }
    let types = shape.types.as_ref();
    let has = |kind| types.is_none_or(|types| types.contains(&kind));
    if has(TypeKind::String) {
        return Value::String("text".into());
    }
    if has(TypeKind::Integer) {
        return Value::from(1);
    }
    if has(TypeKind::Number) {
        return Value::from(1);
    }
    if has(TypeKind::Boolean) {
        return Value::Bool(true);
    }
    if has(TypeKind::Object) {
        let mut object = Map::new();
        for key in &shape.required {
            let child = shape.properties.get(key);
            object.insert(
                key.clone(),
                child
                    .map(example_value)
                    .unwrap_or_else(|| Value::String("text".into())),
            );
        }
        return Value::Object(object);
    }
    if has(TypeKind::Array) {
        let item = shape
            .items
            .as_deref()
            .map(example_value)
            .unwrap_or_else(|| Value::String("text".into()));
        return Value::Array(vec![item]);
    }
    Value::Null
}

fn example_command(root: &Shape, t: &ToolDef, all: &[ToolDef]) -> String {
    let mut command = format!("kit {}", call_name(all, t));
    for key in &root.required {
        let Some(shape) = root.properties.get(key) else {
            continue;
        };
        let value = example_value(shape);
        let flag = format!("--{}", key.replace('_', "-"));
        command.push(' ');
        command.push_str(&flag);
        if value != Value::Bool(true) {
            command.push(' ');
            command.push_str(&shell_value(&value));
        }
    }
    command
}

fn has_nested_shape(shape: &Shape, depth: usize) -> bool {
    depth < 3
        && (shape.properties.values().any(|child| {
            type_allows(child, TypeKind::Object)
                || type_allows(child, TypeKind::Array)
                || has_nested_shape(child, depth + 1)
        }) || shape
            .items
            .as_deref()
            .is_some_and(|item| has_nested_shape(item, depth + 1)))
}

pub fn format_help(all: &[ToolDef], t: &ToolDef) -> String {
    let name = call_name(all, t);
    let root = resolve_shape(&t.parameters, &t.parameters);
    let required: Vec<&str> = root.required.iter().map(String::as_str).collect();
    let props = &root.properties;
    let owns_json = match_named_key(props, "json").ok().flatten().is_some();
    let whole_flag = if owns_json { "--args-json" } else { "--json" };
    let mut usage = format!("kit {name}");
    for key in &required {
        if let Some(spec) = props.get(*key) {
            usage.push(' ');
            usage.push_str(&flag_usage(key, spec));
        }
    }
    if props.keys().any(|k| !required.contains(&k.as_str())) {
        usage.push_str(" [options]");
    }
    let mut out = format!(
        "{name}\n\n{}\n\nUsage: {usage}\n",
        brief_text(t.description.trim(), 700)
    );
    for (title, want_required) in [("Required", true), ("Options", false)] {
        let rows: Vec<(&String, &Shape)> = props
            .iter()
            .filter(|(k, _)| required.contains(&k.as_str()) == want_required)
            .collect();
        if rows.is_empty() {
            continue;
        }
        out.push_str(&format!("\n{title}:\n"));
        for (key, spec) in rows {
            let mut notes: Vec<String> = Vec::new();
            if let Some(description) = spec.description.as_deref().map(|d| brief_text(d, 240))
                && !description.is_empty()
            {
                notes.push(description);
            }
            if type_allows(spec, TypeKind::Object) {
                notes.push("JSON object; dotted flags fill known properties".into());
            } else if type_allows(spec, TypeKind::Array) {
                if spec.items.as_deref().is_some_and(|item| {
                    type_allows(item, TypeKind::Object) || type_allows(item, TypeKind::Array)
                }) {
                    notes.push("a JSON list".into());
                } else {
                    notes.push("repeat the flag once per item, or pass a JSON list".into());
                }
            }
            if boolean_switch(spec) {
                let flag = key.replace('_', "-");
                let inverse = format!("no-{flag}");
                if match_named_key(props, &inverse).ok().flatten().is_none() {
                    notes.push(format!("on/off switch; --{inverse} turns it off"));
                } else {
                    notes.push("on/off switch".into());
                }
            }
            if let Some(default) = spec.default.as_ref().filter(|d| !d.is_null()) {
                notes.push(format!("default {}", scalar_text(default)));
            }
            let head = format!("  {}", flag_usage(key, spec));
            if notes.is_empty() {
                out.push_str(&format!("{head}\n"));
            } else {
                out.push_str(&format!("{head}\n      {}\n", notes.join("; ")));
            }
        }
    }
    if props.values().any(|shape| has_nested_shape(shape, 0)) {
        out.push_str("\nNested input: objects and arrays accept JSON; dotted flags fill known object properties (for example, --filter.q text). ! marks a required property in a compact shape.\n");
    }
    if owns_json {
        out.push_str("\nThis tool has its own --json flag, so whole-object input is --args-json. A JSON object on stdin also works.\n");
    } else {
        out.push_str(&format!(
            "\nWhole input: {whole_flag} '{{...}}'; a JSON object on stdin also works.\n"
        ));
    }
    out.push_str(&format!(
        "\nExample:\n  {}\n",
        example_command(&root, t, all)
    ));
    out
}

fn cut_chars(text: &str, limit: usize) -> String {
    text.chars().take(limit).collect()
}

pub fn schema_owns(def: &ToolDef, key: &str) -> bool {
    let root = resolve_shape(&def.parameters, &def.parameters);
    match_named_key(&root.properties, key)
        .ok()
        .flatten()
        .is_some()
}

pub fn sanitise_name(text: &str) -> String {
    text.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn pair_candidates(first: &str, second: &str) -> Vec<String> {
    let server = sanitise_name(first);
    let tool = sanitise_name(second);
    let mut out = Vec::new();
    for base in [
        format!("mcp__{first}__{second}"),
        format!("mcp__{server}__{tool}"),
        format!("{first}_{second}"),
        format!("{server}_{tool}"),
    ] {
        for n in 1..=12usize {
            let suffix = if n == 1 {
                String::new()
            } else {
                format!("_{n}")
            };
            let keep = 64usize.saturating_sub(suffix.len());
            let mut name = cut_chars(&base, keep);
            name.push_str(&suffix);
            if !out.contains(&name) {
                out.push(name);
            }
        }
    }
    out
}

pub fn resolve_target(all: &[ToolDef], argv: &[String]) -> Option<(String, usize)> {
    let first = argv.first()?;
    if all.iter().any(|t| t.name == *first) {
        return Some((first.clone(), 1));
    }
    let first_under = first.replace('-', "_");
    if all.iter().any(|t| t.name == first_under) {
        return Some((first_under, 1));
    }
    let second = argv.get(1)?;
    if let Some(name) = resolve_mcp_original(all, first, second) {
        return Some((name, 2));
    }
    for candidate in pair_candidates(first, second) {
        if all.iter().any(|t| t.name == candidate) {
            return Some((candidate, 2));
        }
    }
    resolve_mcp_alias(all, first, second).map(|name| (name, 2))
}

fn resolve_mcp_original(all: &[ToolDef], first: &str, second: &str) -> Option<String> {
    let server = sanitise_name(first);
    all.iter()
        .filter(|tool| mcp_server(&tool.name) == Some(server.as_str()))
        .find(|tool| {
            tool.cli_aliases
                .first()
                .is_some_and(|alias| alias == second)
        })
        .map(|tool| tool.name.clone())
}

fn resolve_mcp_alias(all: &[ToolDef], first: &str, second: &str) -> Option<String> {
    let server = sanitise_name(first);
    let wanted = sanitise_name(second);
    let mut best: Option<(usize, &ToolDef)> = None;
    for tool in all {
        let Some(flat_server) = mcp_server(&tool.name) else {
            continue;
        };
        if flat_server != server {
            continue;
        }
        let mut score = 0;
        for (index, alias) in tool.cli_aliases.iter().enumerate() {
            if second == alias {
                score = score.max(match index {
                    0 => 5,
                    1 => 4,
                    _ => 3,
                });
            } else if sanitise_name(alias) == wanted {
                score = score.max(2);
            }
        }
        if score > 0 && best.is_none_or(|(best_score, _)| score > best_score) {
            best = Some((score, tool));
        }
    }
    best.map(|(_, tool)| tool.name.clone())
}

pub fn resolve_target_with(
    argv: &[impl AsRef<str>],
    exists: impl Fn(&str) -> bool,
) -> Option<(String, usize)> {
    let first = argv.first()?.as_ref();
    if exists(first) {
        return Some((first.to_string(), 1));
    }
    let first_under = first.replace('-', "_");
    if exists(&first_under) {
        return Some((first_under, 1));
    }
    if let Some(second) = argv.get(1).map(|arg| arg.as_ref()) {
        for cand in pair_candidates(first, second) {
            if exists(&cand) {
                return Some((cand, 2));
            }
        }
    }
    None
}

fn merge_json_object(obj: &mut Map<String, Value>, raw: &str, flag: &str) -> Result<(), String> {
    let parsed: Value = serde_json::from_str(raw).map_err(|e| format!("invalid {flag}: {e}"))?;
    let map = parsed
        .as_object()
        .ok_or_else(|| format!("{flag} value must be a JSON object"))?;
    for (key, value) in map {
        obj.insert(key.clone(), value.clone());
    }
    Ok(())
}

pub fn parse_cli_args(
    def: &ToolDef,
    args: &[String],
    stdin_json: Option<&str>,
) -> Result<Value, String> {
    let root = resolve_shape(&def.parameters, &def.parameters);
    let mut obj = Map::new();
    if let Some(raw) = stdin_json.map(str::trim).filter(|s| !s.is_empty()) {
        let parsed: Value =
            serde_json::from_str(raw).map_err(|e| format!("invalid JSON on stdin: {e}"))?;
        let map = parsed
            .as_object()
            .ok_or_else(|| "stdin JSON must be an object".to_string())?;
        for (key, value) in map {
            obj.insert(key.clone(), value.clone());
        }
    }
    let owns_json = match_named_key(&root.properties, "json")
        .ok()
        .flatten()
        .is_some();
    let whole_flag = if owns_json { "--args-json" } else { "--json" };
    let whole_equals = format!("{whole_flag}=");
    let mut i = 0;
    let mut positionals: Vec<String> = Vec::new();
    while i < args.len() {
        let arg = &args[i];
        if arg == whole_flag {
            let next = args
                .get(i + 1)
                .ok_or_else(|| format!("{whole_flag} requires a JSON object argument"))?;
            merge_json_object(&mut obj, next, whole_flag)?;
            i += 2;
            continue;
        }
        if let Some(raw) = arg.strip_prefix(&whole_equals) {
            merge_json_object(&mut obj, raw, whole_flag)?;
            i += 1;
            continue;
        }
        if let Some(rest) = arg.strip_prefix("--") {
            if rest.is_empty() {
                positionals.push(arg.clone());
                i += 1;
                continue;
            }
            if let Some((raw_key, raw_value)) = rest.split_once('=') {
                let (path, schema) = flag_path(&root, raw_key, &def.name)?;
                insert_flag_path(&mut obj, &path, raw_value, schema)?;
                i += 1;
                continue;
            }
            if let Some(no_rest) = rest.strip_prefix("no-")
                && match_named_key(&root.properties, rest)?.is_none()
            {
                match match_named_key(&root.properties, no_rest)? {
                    Some(key) if root.properties.get(&key).is_some_and(boolean_switch) => {
                        obj.insert(key, Value::Bool(false));
                        i += 1;
                        continue;
                    }
                    Some(key) => {
                        return Err(format!(
                            "--no-{}: negation only for boolean flags",
                            flag_spelling(&key)
                        ));
                    }
                    None => {
                        return Err(format!("--{rest}: negation only for boolean flags"));
                    }
                }
            }
            let (path, schema) = flag_path(&root, rest, &def.name)?;
            let is_bool = schema.is_some_and(boolean_switch);
            let typeless = schema.is_none_or(|shape| shape.types.is_none());
            match args.get(i + 1) {
                Some(next)
                    if is_bool
                        && (bool_literal(next).is_some()
                            || (next == "null"
                                && schema.is_some_and(|s| type_listed(s, TypeKind::Null)))) =>
                {
                    insert_flag_path(&mut obj, &path, next, schema)?;
                    i += 2;
                }
                Some(_) if is_bool => {
                    insert_flag_path(&mut obj, &path, "true", schema)?;
                    i += 1;
                }
                None if is_bool => {
                    insert_flag_path(&mut obj, &path, "true", schema)?;
                    i += 1;
                }
                Some(next) if !next.starts_with("--") => {
                    insert_flag_path(&mut obj, &path, next, schema)?;
                    i += 2;
                }
                _ if typeless => {
                    insert_flag_path(&mut obj, &path, "true", schema)?;
                    i += 1;
                }
                Some(_) => {
                    return Err(format!(
                        "--{rest} needs a value; use --{rest}=<value> for values that start with --"
                    ));
                }
                None => {
                    return Err(format!("--{rest} needs a value; use --{rest}=<value>"));
                }
            }
            continue;
        }
        positionals.push(arg.clone());
        i += 1;
    }
    if positionals.len() == 1
        && obj.is_empty()
        && positionals[0].trim().starts_with('{')
        && let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&positionals[0])
    {
        validate_object(&root, &map, "")?;
        return Ok(Value::Object(map));
    }
    if !positionals.is_empty() {
        if root.required.len() == 1
            && let Some(key) = root.required.iter().next()
            && !obj.contains_key(key)
        {
            let schema = root.properties.get(key);
            obj.insert(key.clone(), coerce_text(&positionals.join(" "), schema)?);
        } else {
            return Err(format!(
                "unexpected positional arguments: {} (use --flag value; `kit <tool> --help` lists the flags)",
                positionals.join(" ")
            ));
        }
    }
    validate_object(&root, &obj, "")?;
    Ok(Value::Object(obj))
}

fn menu<'a>(all: &[ToolDef], defs: impl Iterator<Item = &'a ToolDef>) -> String {
    let tools: Vec<_> = defs.collect();
    if tools.len() <= MAX_LIMIT {
        return lines(all, tools.into_iter());
    }
    let mut servers: Vec<(&str, usize)> = Vec::new();
    let mut plain = Vec::new();
    for t in tools {
        match mcp_server(&t.name) {
            Some(server) => match servers.iter_mut().find(|(s, _)| *s == server) {
                Some((_, n)) => *n += 1,
                None => servers.push((server, 1)),
            },
            None => plain.push(t),
        }
    }
    let mut families: Vec<(&str, Vec<&ToolDef>)> = Vec::new();
    for t in plain {
        let prefix = t.name.split_once('_').map_or(t.name.as_str(), |(p, _)| p);
        match families.iter_mut().find(|(p, _)| *p == prefix) {
            Some((_, ts)) => ts.push(t),
            None => families.push((prefix, vec![t])),
        }
    }
    let mut out = String::new();
    for (prefix, ts) in families {
        if ts.len() < 3 {
            out.push_str(&lines(all, ts.into_iter()));
            continue;
        }
        let rest: Vec<&str> = ts.iter().map(|t| &t.name[prefix.len() + 1..]).collect();
        out.push_str(&format!("- {prefix}_{{{}}}\n", rest.join(", ")));
    }
    for (server, n) in servers {
        out.push_str(&format!(
            "- {server} <tool>: {n} tool{} from an MCP server\n",
            if n == 1 { "" } else { "s" }
        ));
    }
    out
}

pub(crate) fn mcp_server(name: &str) -> Option<&str> {
    name.strip_prefix("mcp__")?.split_once("__").map(|(s, _)| s)
}

pub fn announcement(all: &[ToolDef], announced: &BTreeSet<String>) -> Option<String> {
    let now: BTreeSet<String> = hidden(all).map(|t| t.name.clone()).collect();
    if &now == announced {
        return None;
    }
    if announced.is_empty() {
        return Some(format!(
            "<kit>\n`kit search <words>` finds tools by description. Use `kit <name> --help` for flags, `kit <name> --flag value` to run, and `kit <server>` to list an MCP server's tools. When one of these covers the job, use it instead of a raw shell utility; images it returns are attached to the bash result.\n{}</kit>",
            menu(all, hidden(all))
        ));
    }
    let added = menu(all, hidden(all).filter(|t| !announced.contains(&t.name)));
    let removed: Vec<&str> = announced
        .iter()
        .filter(|n| !now.contains(*n))
        .map(String::as_str)
        .collect();
    let mut text = String::from("<kit-update>\n");
    if !added.is_empty() {
        text.push_str("Added:\n");
        text.push_str(&added);
    }
    if !removed.is_empty() {
        text.push_str(&format!("Removed: {}\n", removed.join(", ")));
    }
    text.push_str("</kit-update>");
    Some(text)
}

pub fn hidden_names(all: &[ToolDef]) -> BTreeSet<String> {
    hidden(all).map(|t| t.name.clone()).collect()
}

pub fn run_request(args: &Value) -> Option<(String, Value)> {
    if args.get("action").and_then(Value::as_str)? != "run" {
        return None;
    }
    let target = args
        .get("target")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())?;
    let inner = args
        .get("arguments")
        .cloned()
        .unwrap_or_else(|| Value::Object(Default::default()));
    Some((target.to_string(), inner))
}

pub fn run_target(all: &[ToolDef], args: &Value) -> Option<(String, Value)> {
    let (target, inner) = run_request(args)?;
    if !all.iter().any(|t| t.name == target) {
        return None;
    }
    Some((target, inner))
}

pub fn unresolved(all: &[ToolDef], argv: &[String]) -> Result<String, String> {
    let first = argv.first().map(String::as_str).unwrap_or("");
    let server = first.replace('-', "_");
    let tools: Vec<&ToolDef> = hidden(all)
        .filter(|t| mcp_server(&t.name).is_some_and(|s| s.eq_ignore_ascii_case(&server)))
        .collect();
    if tools.is_empty() {
        return Err(unknown_tool_message(first));
    }
    let asked = argv.get(1).filter(|a| !a.starts_with('-') && *a != "list");
    let listing = format!(
        "{}Run `kit {first} <tool> --flag value`; add `--help` for a tool's flags.",
        lines(all, tools.into_iter())
    );
    match asked {
        Some(tool) => Err(format!(
            "kit: {first} has no tool '{tool}'. It has:\n{listing}"
        )),
        None => Ok(listing),
    }
}

pub fn unknown_tool_message(target: &str) -> String {
    format!("kit: unknown tool '{target}' — run `kit search <query>` to find it.")
}

pub fn answer(all: &[ToolDef], args: &Value) -> ToolOutput {
    let action = args.get("action").and_then(Value::as_str).unwrap_or("");
    let target = args
        .get("target")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    match action {
        "open" => match all.iter().find(|t| t.name == target) {
            Some(t) => ToolOutput::ok(format_help(all, t)),
            None => ToolOutput::error(unknown_tool_message(target)),
        },
        "search" => {
            let limit = args
                .get("limit")
                .and_then(Value::as_u64)
                .map(|n| (n as usize).clamp(1, MAX_LIMIT))
                .unwrap_or(DEFAULT_LIMIT);
            ToolOutput::ok(search_text(all, target, limit))
        }
        "run" => ToolOutput::error(unknown_tool_message(target)),
        _ => ToolOutput::error("kit: action must be search, open or run".to_string()),
    }
}
