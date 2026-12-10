//! A component library loaded from its `library.json` form, and the schema checks the
//! parser applies to literal arguments (language.md §4).

use crate::builtins::CallKind;
use crate::value::Value;
use serde_json::{Map, Value as Json};

#[derive(Debug, Clone, PartialEq)]
pub struct Param {
    pub name: String,
    pub required: bool,
    pub default: Option<Value>,
    /// The JSON schema with data definitions inlined; component `$ref`s are kept.
    pub schema: Json,
    /// Declared as `$binding<…>`: a `$state` argument binds two-way instead of being read.
    pub bindable: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Signature {
    pub name: String,
    pub params: Vec<Param>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Library {
    pub root: String,
    pub components: Vec<Signature>,
    pub functions: Vec<Signature>,
    pub actions: Vec<Signature>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LibraryError(pub String);

impl std::fmt::Display for LibraryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "invalid library: {}", self.0)
    }
}

impl std::error::Error for LibraryError {}

fn err<T>(msg: impl Into<String>) -> Result<T, LibraryError> {
    Err(LibraryError(msg.into()))
}

fn object<'a>(json: &'a Json, what: &str) -> Result<&'a Map<String, Json>, LibraryError> {
    json.as_object()
        .ok_or_else(|| LibraryError(format!("{what} must be an object")))
}

static NO_FIELDS: std::sync::LazyLock<Map<String, Json>> = std::sync::LazyLock::new(Map::new);

impl Library {
    /// Loads `{root, schema: {$defs, properties, functions, actions}, components}`.
    pub fn from_json(json: &Json) -> Result<Library, LibraryError> {
        let top = object(json, "library")?;
        let Some(root) = top.get("root").and_then(Json::as_str) else {
            return err("missing string `root`");
        };
        let schema = object(top.get("schema").unwrap_or(&Json::Null), "schema")?;
        let defs = object(schema.get("$defs").unwrap_or(&Json::Null), "schema.$defs")?;
        let signatures = match top.get("components") {
            Some(c) => object(c, "components")?,
            None => &NO_FIELDS,
        };
        // Data definitions (action shapes) are inlined; a definition is a component when the
        // schema lists it under `properties`, or, lacking that list, when it is not an action.
        let actions = match schema.get("actions") {
            Some(a) => object(a, "schema.actions")?,
            None => &NO_FIELDS,
        };
        let listed = schema.get("properties").and_then(Json::as_object);
        let is_component = |name: &str| match listed {
            Some(props) => props.contains_key(name),
            None => !BUILTIN_ACTION_DEFS.contains(&name) && !actions.contains_key(name),
        };
        let inliner = Inliner { defs, is_component: &is_component };

        let mut components = Vec::new();
        for (name, def) in defs {
            if name.starts_with("__schema") || !is_component(name) {
                continue;
            }
            let signature = signatures
                .get(name)
                .and_then(|c| c.get("signature"))
                .and_then(Json::as_str)
                .unwrap_or("");
            let bindable = binding_props(signature);
            let mut params = compile_params(def, &inliner, name)?;
            for p in &mut params {
                p.bindable = bindable.contains(&p.name.as_str());
            }
            components.push(Signature { name: name.clone(), params });
        }

        let calls = |key: &str| -> Result<Vec<Signature>, LibraryError> {
            let Some(entries) = schema.get(key) else {
                return Ok(Vec::new());
            };
            object(entries, key)?
                .iter()
                .map(|(name, def)| {
                    let params = compile_params(def.get("params").unwrap_or(&Json::Null), &inliner, name)?;
                    Ok(Signature { name: name.clone(), params })
                })
                .collect()
        };
        Ok(Library {
            root: root.to_string(),
            components,
            functions: calls("functions")?,
            actions: calls("actions")?,
        })
    }

    pub fn component(&self, name: &str) -> Option<&Signature> {
        self.components.iter().find(|c| c.name == name)
    }

    /// A library function or action.
    pub fn call(&self, name: &str) -> Option<(CallKind, &Signature)> {
        let find = |list: &'_ [Signature]| list.iter().position(|s| s.name == name);
        if let Some(i) = find(&self.functions) {
            return Some((CallKind::Function, &self.functions[i]));
        }
        find(&self.actions).map(|i| (CallKind::Action, &self.actions[i]))
    }
}

/// The step definitions every library schema carries next to its components.
const BUILTIN_ACTION_DEFS: [&str; 2] = ["ActionExpression", "OpenUrl"];

/// Prop names declared `name: $binding<…>` or `name?: $binding<…>` in a signature.
fn binding_props(signature: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = signature;
    while let Some(at) = rest.find(": $binding<") {
        let head = rest[..at].strip_suffix('?').unwrap_or(&rest[..at]);
        let start = head
            .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .map_or(0, |i| i + 1);
        if start < head.len() {
            out.push(&head[start..]);
        }
        rest = &rest[at + 1..];
    }
    out
}

struct Inliner<'a> {
    defs: &'a Map<String, Json>,
    is_component: &'a dyn Fn(&str) -> bool,
}

impl Inliner<'_> {
    fn inline(&self, schema: &Json, depth: usize) -> Result<Json, LibraryError> {
        if depth > 64 {
            return err("data definitions reference themselves");
        }
        Ok(match schema {
            Json::Object(map) => {
                if let Some(name) = map.get("$ref").and_then(Json::as_str).and_then(ref_name) {
                    if !(self.is_component)(name) {
                        let Some(def) = self.defs.get(name) else {
                            return err(format!("unknown $ref {name}"));
                        };
                        return self.inline(def, depth + 1);
                    }
                }
                let mut out = Map::new();
                for (k, v) in map {
                    out.insert(k.clone(), self.inline(v, depth + 1)?);
                }
                Json::Object(out)
            }
            Json::Array(items) => Json::Array(
                items
                    .iter()
                    .map(|i| self.inline(i, depth + 1))
                    .collect::<Result<_, _>>()?,
            ),
            other => other.clone(),
        })
    }
}

pub fn ref_name(r: &str) -> Option<&str> {
    r.strip_prefix("#/$defs/")
}

fn compile_params(def: &Json, inliner: &Inliner, owner: &str) -> Result<Vec<Param>, LibraryError> {
    let props = match def.get("properties") {
        Some(p) => object(p, &format!("{owner}.properties"))?,
        None => &NO_FIELDS,
    };
    let required: Vec<&str> = def
        .get("required")
        .and_then(Json::as_array)
        .map(|r| r.iter().filter_map(Json::as_str).collect())
        .unwrap_or_default();
    props
        .iter()
        .map(|(name, schema)| {
            let schema = inliner.inline(schema, 0)?;
            Ok(Param {
                name: name.clone(),
                required: required.contains(&name.as_str()),
                default: schema.get("default").map(Value::from_json),
                schema,
                bindable: false,
            })
        })
        .collect()
}

/// The outcome of checking a value against a schema.
#[derive(Debug, Clone, PartialEq)]
pub enum Checked {
    Valid(Value),
    /// Invalid and optional without a default: the argument is dropped.
    Absent,
    /// Invalid and required without a default: the owner is dropped.
    Invalid,
}

impl Checked {
    /// Replaces an invalid value by the default, or marks it absent/invalid.
    pub fn or_default(self, required: bool, default: Option<&Value>) -> Checked {
        match (self, default) {
            (Checked::Invalid, Some(d)) => Checked::Valid(d.clone()),
            (Checked::Invalid, None) if !required => Checked::Absent,
            (other, _) => other,
        }
    }
}

/// A schema violation found while checking: `path` is a JSON pointer below the argument.
#[derive(Debug, Clone, PartialEq)]
pub struct Violation {
    pub code: ViolationCode,
    pub path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViolationCode {
    TypeMismatch,
    MissingRequired,
    NullRequired,
}

pub struct Checker<'a> {
    pub library: &'a Library,
    /// Incomplete input: required fields and enums are not checked yet.
    pub partial: bool,
    pub violations: Vec<Violation>,
}

fn is_composite(s: &Map<String, Json>) -> bool {
    s.contains_key("anyOf") || s.contains_key("oneOf") || s.contains_key("allOf") || s.contains_key("$ref")
}

fn type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Num(_) => "number",
        Value::Str(_) => "string",
        Value::Arr(_) => "array",
        _ => "object",
    }
}

impl Checker<'_> {
    fn flag(&mut self, code: ViolationCode, path: &str) -> Checked {
        self.violations.push(Violation { code, path: path.to_string() });
        Checked::Invalid
    }

    fn only_components(&self, s: &Map<String, Json>) -> bool {
        let refs: Vec<Option<&str>> = match s.get("anyOf").or_else(|| s.get("oneOf")) {
            Some(Json::Array(alts)) => alts.iter().map(|a| a.get("$ref").and_then(Json::as_str)).collect(),
            _ => vec![s.get("$ref").and_then(Json::as_str)],
        };
        !refs.is_empty()
            && refs.iter().all(|r| {
                r.and_then(ref_name)
                    .is_some_and(|n| self.library.component(n).is_some())
            })
    }

    /// Checks `value` against `schema`. Deferred values are checked when they run.
    pub fn check(&mut self, value: &Value, schema: &Json, path: &str) -> Checked {
        let Some(s) = schema.as_object() else {
            return Checked::Valid(value.clone());
        };
        match value {
            Value::Null | Value::Deferred(_) | Value::Plan(_) | Value::Binding(_) => {
                return Checked::Valid(value.clone())
            }
            Value::Element(_) => {
                let scalar = s.get("type").is_some_and(Json::is_string) || s.contains_key("enum") || s.contains_key("const");
                return if !is_composite(s) && scalar {
                    self.flag(ViolationCode::TypeMismatch, path)
                } else {
                    Checked::Valid(value.clone())
                };
            }
            _ => {}
        }
        if is_composite(s) {
            return if self.only_components(s) {
                self.flag(ViolationCode::TypeMismatch, path)
            } else {
                Checked::Valid(value.clone())
            };
        }
        match s.get("type").and_then(Json::as_str) {
            Some("object") => self.check_object(value, s, path),
            Some("array") => self.check_array(value, s, path),
            _ => self.check_leaf(value, s, path),
        }
    }

    fn check_object(&mut self, value: &Value, s: &Map<String, Json>, path: &str) -> Checked {
        let Value::Obj(entries) = value else {
            return self.flag(ViolationCode::TypeMismatch, path);
        };
        let props = s.get("properties").and_then(Json::as_object).unwrap_or(&NO_FIELDS);
        let required: Vec<&str> = s
            .get("required")
            .and_then(Json::as_array)
            .map(|r| r.iter().filter_map(Json::as_str).collect())
            .unwrap_or_default();
        let mut out = value.clone();
        let mut invalid = false;
        if !self.partial {
            for key in &required {
                let present = value.get(key);
                if present.is_none_or(Value::is_null) {
                    if let Some(d) = props.get(*key).and_then(|p| p.get("default")) {
                        out.set(key, Value::from_json(d));
                        continue;
                    }
                    let code = if present.is_some() { ViolationCode::NullRequired } else { ViolationCode::MissingRequired };
                    self.flag(code, &format!("{path}/{key}"));
                    invalid = true;
                }
            }
        }
        for (key, sub) in props {
            let Some((_, v)) = entries.iter().find(|(k, _)| k == key) else {
                continue;
            };
            let default = sub.get("default").map(Value::from_json);
            match self.check(v, sub, &format!("{path}/{key}")).or_default(required.contains(&key.as_str()), default.as_ref()) {
                Checked::Valid(next) => out.set(key, next),
                Checked::Absent => {
                    if let Value::Obj(e) = &mut out {
                        e.retain(|(k, _)| k != key);
                    }
                }
                Checked::Invalid => invalid = true,
            }
        }
        if invalid {
            Checked::Invalid
        } else {
            Checked::Valid(out)
        }
    }

    fn check_array(&mut self, value: &Value, s: &Map<String, Json>, path: &str) -> Checked {
        let Value::Arr(items) = value else {
            return self.flag(ViolationCode::TypeMismatch, path);
        };
        let Some(item_schema) = s.get("items").filter(|i| i.is_object()) else {
            return Checked::Valid(value.clone());
        };
        let mut out = Vec::with_capacity(items.len());
        for (i, item) in items.iter().enumerate() {
            if let Checked::Valid(v) = self.check(item, item_schema, &format!("{path}/{i}")) {
                out.push(v);
            }
        }
        Checked::Valid(Value::Arr(out))
    }

    fn check_leaf(&mut self, value: &Value, s: &Map<String, Json>, path: &str) -> Checked {
        let expected = s.get("type").and_then(Json::as_str);
        let wrong_type = match expected {
            Some("integer") => !matches!(value, Value::Num(n) if n.fract() == 0.0),
            Some(t) => type_name(value) != t,
            None => false,
        };
        let outside_enum = !self.partial
            && s.get("enum")
                .and_then(Json::as_array)
                .is_some_and(|opts| !opts.iter().any(|o| Value::from_json(o) == *value));
        if wrong_type || outside_enum {
            self.flag(ViolationCode::TypeMismatch, path)
        } else {
            Checked::Valid(value.clone())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binding_props_reads_signature() {
        let sig = "Input(name: string, value?: $binding<string>, other: $binding<number>)";
        assert_eq!(binding_props(sig), vec!["value", "other"]);
    }
}
