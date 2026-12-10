//! Runtime values. Arithmetic and comparison follow the reference evaluator, which follows
//! JavaScript (language.md §3.3), so the coercion helpers below spell those rules out.

use crate::ast::Expr;
use serde_json::{Map, Number, Value as Json};

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Value>),
    /// Insertion-ordered; [`Value::set`] replaces a key in place.
    Obj(Vec<(String, Value)>),
    Element(Box<Element>),
    Plan(ActionPlan),
    /// A two-way binding on a bindable prop: writes go to `target` through `expr`
    /// (`$value` stands for the written value).
    Binding(Binding),
    /// A lowered expression still waiting for runtime evaluation (state, queries, functions).
    Deferred(Box<Expr>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Element {
    pub type_name: String,
    pub props: Vec<(String, Value)>,
    /// The statement this element was defined by, when it has one.
    pub statement_id: Option<String>,
}

impl Element {
    pub fn prop(&self, key: &str) -> Option<&Value> {
        self.props.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Binding {
    pub target: String,
    pub expr: Expr,
}

impl Binding {
    /// The plain `$name` binding: the written value is stored as is.
    pub fn direct(target: &str) -> Binding {
        Binding {
            target: target.to_string(),
            expr: Expr::State("$value".to_string()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefKind {
    Query,
    Mutation,
}

/// One step of an action plan (language.md §6).
#[derive(Debug, Clone, PartialEq)]
pub enum ActionStep {
    ToAssistant {
        message: String,
        context: Option<Value>,
    },
    OpenUrl {
        url: String,
    },
    /// The value is evaluated when the step runs, so it sees the state at that moment.
    Set {
        target: String,
        value: Expr,
    },
    Reset {
        targets: Vec<String>,
    },
    Run {
        statement_id: String,
        kind: RefKind,
    },
    Custom {
        name: String,
        params: Vec<(String, Value)>,
    },
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ActionPlan {
    pub steps: Vec<ActionStep>,
}

impl Value {
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Obj(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    /// Inserts or replaces `key` in an object. Panics on a non-object: callers build objects.
    pub fn set(&mut self, key: &str, value: Value) {
        let Value::Obj(entries) = self else {
            panic!("Value::set on a non-object: {self:?}");
        };
        match entries.iter_mut().find(|(k, _)| k == key) {
            Some(slot) => slot.1 = value,
            None => entries.push((key.to_string(), value)),
        }
    }

    /// JavaScript truthiness.
    pub fn truthy(&self) -> bool {
        match self {
            Value::Null => false,
            Value::Bool(b) => *b,
            Value::Num(n) => *n != 0.0 && !n.is_nan(),
            Value::Str(s) => !s.is_empty(),
            _ => true,
        }
    }

    /// The reference `toNumber`: numbers, numeric strings and booleans; anything else is 0.
    pub fn to_number(&self) -> f64 {
        match self {
            Value::Num(n) => *n,
            Value::Str(s) => {
                let n = js_string_to_number(s);
                if n.is_nan() {
                    0.0
                } else {
                    n
                }
            }
            Value::Bool(b) => f64::from(u8::from(*b)),
            _ => 0.0,
        }
    }

    /// JavaScript `String(value)`.
    pub fn to_js_string(&self) -> String {
        match self {
            Value::Null => "null".to_string(),
            Value::Bool(b) => b.to_string(),
            Value::Num(n) => js_number_string(*n),
            Value::Str(s) => s.clone(),
            Value::Arr(items) => items
                .iter()
                .map(|v| match v {
                    Value::Null => String::new(),
                    v => v.to_js_string(),
                })
                .collect::<Vec<_>>()
                .join(","),
            _ => "[object Object]".to_string(),
        }
    }

    /// JavaScript `==`. Two objects compare by content: the evaluator never shares identity.
    pub fn loose_eq(&self, other: &Value) -> bool {
        use Value::*;
        match (self, other) {
            (Null, Null) => true,
            (Null, _) | (_, Null) => false,
            (Num(a), Num(b)) => a == b,
            (Str(a), Str(b)) => a == b,
            (Bool(a), Bool(b)) => a == b,
            (Num(a), Str(s)) | (Str(s), Num(a)) => *a == js_string_to_number(s),
            (Bool(b), other) | (other, Bool(b)) => {
                Num(f64::from(u8::from(*b))).loose_eq(other)
            }
            (Num(_) | Str(_), obj) | (obj, Num(_) | Str(_)) => {
                let prim = Str(obj.to_js_string());
                let scalar = if matches!(self, Num(_) | Str(_)) { self } else { other };
                scalar.loose_eq(&prim)
            }
            (a, b) => a == b,
        }
    }

    pub fn from_json(json: &Json) -> Value {
        match json {
            Json::Null => Value::Null,
            Json::Bool(b) => Value::Bool(*b),
            Json::Number(n) => Value::Num(n.as_f64().unwrap_or(f64::NAN)),
            Json::String(s) => Value::Str(s.clone()),
            Json::Array(items) => Value::Arr(items.iter().map(Value::from_json).collect()),
            Json::Object(map) => Value::Obj(
                map.iter()
                    .map(|(k, v)| (k.clone(), Value::from_json(v)))
                    .collect(),
            ),
        }
    }

    /// Plain data as JSON. Elements, plans, bindings and deferred expressions are not data:
    /// render them with [`crate::eval::Env`] or turn them back into source with [`crate::serialize`].
    pub fn to_json(&self) -> Json {
        match self {
            Value::Null => Json::Null,
            Value::Bool(b) => Json::Bool(*b),
            Value::Num(n) => num_json(*n),
            Value::Str(s) => Json::String(s.clone()),
            Value::Arr(items) => Json::Array(items.iter().map(Value::to_json).collect()),
            Value::Obj(entries) => Json::Object(
                entries
                    .iter()
                    .map(|(k, v)| (k.clone(), v.to_json()))
                    .collect::<Map<_, _>>(),
            ),
            Value::Element(_) | Value::Plan(_) | Value::Binding(_) | Value::Deferred(_) => {
                panic!("to_json on a non-data value: {self:?}")
            }
        }
    }
}

/// A JSON number for an f64: integers print without a fraction, NaN and infinities are null
/// (as `JSON.stringify` does).
pub fn num_json(n: f64) -> Json {
    if !n.is_finite() {
        return Json::Null;
    }
    if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        // -0 prints as 0 in JSON.
        return Json::Number(Number::from(n as i64));
    }
    Number::from_f64(n).map_or(Json::Null, Json::Number)
}

/// JavaScript `Number(string)`.
pub fn js_string_to_number(s: &str) -> f64 {
    let t = s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if t.is_empty() {
        return 0.0;
    }
    let radix = |p: &str, r: u32| {
        t.strip_prefix(p)
            .or_else(|| t.strip_prefix(&p.to_uppercase()))
            .map(|d| {
                if d.is_empty() {
                    f64::NAN
                } else {
                    u64::from_str_radix(d, r).map_or(f64::NAN, |v| v as f64)
                }
            })
    };
    if let Some(v) = radix("0x", 16).or_else(|| radix("0o", 8)).or_else(|| radix("0b", 2)) {
        return v;
    }
    let (sign, body) = match t.as_bytes()[0] {
        b'-' => (-1.0, &t[1..]),
        b'+' => (1.0, &t[1..]),
        _ => (1.0, t),
    };
    if body == "Infinity" {
        return sign * f64::INFINITY;
    }
    // Rust accepts "inf"/"nan" spellings that JavaScript rejects; only digits, '.', 'e' pass.
    let valid = body
        .bytes()
        .all(|c| c.is_ascii_digit() || matches!(c, b'.' | b'e' | b'E' | b'+' | b'-'))
        && body.bytes().any(|c| c.is_ascii_digit());
    if !valid {
        return f64::NAN;
    }
    body.parse::<f64>().map_or(f64::NAN, |v| sign * v)
}

/// JavaScript `Number.prototype.toString()` for base 10.
pub fn js_number_string(n: f64) -> String {
    if n.is_nan() {
        return "NaN".to_string();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity" } else { "-Infinity" }.to_string();
    }
    if n == 0.0 {
        return "0".to_string();
    }
    let sign = if n < 0.0 { "-" } else { "" };
    // `{:e}` gives the shortest round-trip digits, as JavaScript uses.
    let sci = format!("{:e}", n.abs());
    let (mantissa, exp) = sci.split_once('e').expect("{:e} always has an exponent");
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let exp: i32 = exp.parse().expect("{:e} exponent is an integer");
    let k = digits.len() as i32;
    let point = exp + 1;
    let body = if k <= point && point <= 21 {
        format!("{digits}{}", "0".repeat((point - k) as usize))
    } else if 0 < point && point <= 21 {
        format!("{}.{}", &digits[..point as usize], &digits[point as usize..])
    } else if -6 < point && point <= 0 {
        format!("0.{}{digits}", "0".repeat((-point) as usize))
    } else {
        let e = point - 1;
        let e = if e >= 0 { format!("+{e}") } else { e.to_string() };
        if k == 1 {
            format!("{digits}e{e}")
        } else {
            format!("{}.{}e{e}", &digits[..1], &digits[1..])
        }
    };
    format!("{sign}{body}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_strings_match_javascript() {
        assert_eq!(js_number_string(5.0), "5");
        assert_eq!(js_number_string(-1.5), "-1.5");
        assert_eq!(js_number_string(0.1 + 0.2), "0.30000000000000004");
        assert_eq!(js_number_string(1e21), "1e+21");
        assert_eq!(js_number_string(1e-7), "1e-7");
        assert_eq!(js_number_string(123e-7), "0.0000123");
    }

    #[test]
    fn string_to_number() {
        assert_eq!(js_string_to_number(" 12 "), 12.0);
        assert_eq!(js_string_to_number(""), 0.0);
        assert_eq!(js_string_to_number("0x1F"), 31.0);
        assert!(js_string_to_number("inf").is_nan());
        assert!(js_string_to_number("12abc").is_nan());
    }

    #[test]
    fn loose_equality() {
        let s = |x: &str| Value::Str(x.into());
        assert!(Value::Num(5.0).loose_eq(&s("5")));
        assert!(s("").loose_eq(&Value::Num(0.0)));
        assert!(!Value::Null.loose_eq(&Value::Num(0.0)));
        assert!(Value::Bool(true).loose_eq(&Value::Num(1.0)));
    }
}
