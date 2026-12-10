//! Built-in functions and action steps (language.md §5–§6).

use crate::value::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallKind {
    Function,
    Action,
}

const FUNCTIONS: [&str; 14] = [
    "Count", "First", "Last", "Sum", "Avg", "Min", "Max", "Sort", "Filter", "Round", "Abs",
    "Floor", "Ceil", "Each",
];

const STEPS: [&str; 6] = ["Run", "ToAssistant", "OpenUrl", "Set", "Reset", "Action"];

/// The kind of a built-in call, `None` for anything else.
pub fn builtin_kind(name: &str) -> Option<CallKind> {
    if FUNCTIONS.contains(&name) {
        Some(CallKind::Function)
    } else if STEPS.contains(&name) {
        Some(CallKind::Action)
    } else {
        None
    }
}

pub fn is_builtin(name: &str) -> bool {
    builtin_kind(name).is_some()
}

/// `Query` and `Mutation` are statement-level calls, neither components nor builtins.
pub fn is_reserved(name: &str) -> bool {
    name == "Query" || name == "Mutation"
}

/// Parameter names of the eager built-in functions, in positional order.
pub fn function_params(name: &str) -> &'static [&'static str] {
    match name {
        "Count" | "First" | "Last" => &["array"],
        "Sum" | "Avg" | "Min" | "Max" => &["numbers"],
        "Sort" => &["array", "field", "direction"],
        "Filter" => &["array", "field", "operator", "value"],
        "Round" => &["number", "decimals"],
        "Abs" | "Floor" | "Ceil" => &["number"],
        "Each" => &["array", "varName", "template"],
        "Run" => &["ref"],
        "ToAssistant" => &["message", "context"],
        "OpenUrl" => &["url"],
        "Set" => &["variable", "value"],
        "Reset" => &["variable"],
        "Action" => &["steps"],
        other => panic!("function_params: {other} is not a builtin"),
    }
}

/// `obj.a.b` path lookup used by Sort and Filter.
fn resolve_field<'a>(obj: &'a Value, path: &str) -> Option<&'a Value> {
    let mut cur = obj;
    for part in path.split('.') {
        cur = match cur {
            Value::Arr(items) => items.get(part.parse::<usize>().ok()?)?,
            v => v.get(part)?,
        };
    }
    Some(cur)
}

/// Base letter and accent rank of a Latin character; accented forms fold onto their base.
fn fold(c: char) -> (char, u8) {
    const ACCENTED: [(char, &str); 12] = [
        ('a', "àáâãäåāăą"),
        ('c', "çćĉċč"),
        ('d', "ď"),
        ('e', "èéêëēĕėęě"),
        ('g', "ĝğġģ"),
        ('i', "ìíîïĩīĭį"),
        ('l', "ĺļľł"),
        ('n', "ñńņň"),
        ('o', "òóôõöøōŏő"),
        ('s', "śŝşš"),
        ('u', "ùúûüũūŭůűų"),
        ('y', "ýÿŷ"),
    ];
    let lower = c.to_lowercase().next().unwrap_or(c);
    for (base, forms) in ACCENTED {
        if let Some(rank) = forms.chars().position(|f| f == lower) {
            return (base, rank as u8 + 1);
        }
    }
    (lower, 0)
}

/// `String.prototype.localeCompare` order (ICU root collation levels, Latin subset):
/// base letters first, then accents, then lowercase before uppercase.
pub fn locale_compare(a: &str, b: &str) -> std::cmp::Ordering {
    let primary = |s: &str| s.chars().map(|c| fold(c).0).collect::<Vec<_>>();
    let secondary = |s: &str| s.chars().map(|c| fold(c).1).collect::<Vec<_>>();
    let tertiary = |s: &str| s.chars().map(|c| c.is_uppercase()).collect::<Vec<_>>();
    primary(a)
        .cmp(&primary(b))
        .then_with(|| secondary(a).cmp(&secondary(b)))
        .then_with(|| tertiary(a).cmp(&tertiary(b)))
        .then_with(|| a.cmp(b))
}

fn is_numeric(v: &Value) -> bool {
    match v {
        Value::Num(_) => true,
        Value::Str(s) => !s.is_empty() && !crate::value::js_string_to_number(s).is_nan(),
        _ => false,
    }
}

fn elementwise(v: &Value, f: &dyn Fn(f64) -> f64) -> Value {
    match v {
        Value::Arr(items) => Value::Arr(items.iter().map(|i| elementwise(i, f)).collect()),
        v => Value::Num(f(v.to_number())),
    }
}

/// JavaScript `Math.round`: halves round towards +infinity.
fn js_round(n: f64) -> f64 {
    (n + 0.5).floor()
}

fn numbers(args: &[Value]) -> Option<Vec<f64>> {
    match args.first() {
        Some(Value::Arr(items)) if !items.is_empty() => {
            Some(items.iter().map(Value::to_number).collect())
        }
        _ => None,
    }
}

/// Runs an eager built-in function on evaluated positional args.
pub fn call_function(name: &str, args: &[Value]) -> Value {
    let arg = |i: usize| args.get(i).unwrap_or(&Value::Null);
    let array = || match arg(0) {
        Value::Arr(items) => Some(items),
        _ => None,
    };
    match name {
        "Count" => Value::Num(array().map_or(0.0, |a| a.len() as f64)),
        "First" => array().and_then(|a| a.first().cloned()).unwrap_or(Value::Null),
        "Last" => array().and_then(|a| a.last().cloned()).unwrap_or(Value::Null),
        "Sum" => Value::Num(numbers(args).map_or(0.0, |n| n.iter().sum())),
        "Avg" => Value::Num(numbers(args).map_or(0.0, |n| n.iter().sum::<f64>() / n.len() as f64)),
        "Min" => Value::Num(numbers(args).map_or(0.0, |n| n.iter().copied().fold(n[0], f64::min))),
        "Max" => Value::Num(numbers(args).map_or(0.0, |n| n.iter().copied().fold(n[0], f64::max))),
        "Sort" => {
            let Some(items) = array() else {
                return arg(0).clone();
            };
            let field = text_arg(arg(1), "");
            let desc = text_arg(arg(2), "asc") == "desc";
            let pick = |v: &Value| -> Value {
                if field.is_empty() {
                    v.clone()
                } else {
                    resolve_field(v, &field).cloned().unwrap_or(Value::Null)
                }
            };
            let mut out = items.clone();
            out.sort_by(|a, b| {
                let (av, bv) = (pick(a), pick(b));
                let ord = if is_numeric(&av) && is_numeric(&bv) {
                    av.to_number().total_cmp(&bv.to_number())
                } else {
                    locale_compare(&nullish_text(&av), &nullish_text(&bv))
                };
                if desc {
                    ord.reverse()
                } else {
                    ord
                }
            });
            Value::Arr(out)
        }
        "Filter" => {
            let Some(items) = array() else {
                return Value::Arr(Vec::new());
            };
            let field = text_arg(arg(1), "");
            let op = text_arg(arg(2), "==");
            let value = arg(3);
            let keep = |item: &Value| {
                let v = if field.is_empty() {
                    item.clone()
                } else {
                    resolve_field(item, &field).cloned().unwrap_or(Value::Null)
                };
                match op.as_str() {
                    "==" => v.loose_eq(value),
                    "!=" => !v.loose_eq(value),
                    ">" => v.to_number() > value.to_number(),
                    "<" => v.to_number() < value.to_number(),
                    ">=" => v.to_number() >= value.to_number(),
                    "<=" => v.to_number() <= value.to_number(),
                    "contains" => nullish_text(&v).contains(&nullish_text(value)),
                    _ => false,
                }
            };
            Value::Arr(items.iter().filter(|i| keep(i)).cloned().collect())
        }
        "Round" => {
            let d = if arg(1).is_null() { 0.0 } else { arg(1).to_number() };
            let factor = 10f64.powf(d);
            elementwise(arg(0), &|n| js_round(n * factor) / factor)
        }
        "Abs" => elementwise(arg(0), &f64::abs),
        "Floor" => elementwise(arg(0), &f64::floor),
        "Ceil" => elementwise(arg(0), &f64::ceil),
        other => panic!("call_function: {other} is not an eager builtin function"),
    }
}

/// `String(v ?? fallback)`.
fn text_arg(v: &Value, fallback: &str) -> String {
    match v {
        Value::Null => fallback.to_string(),
        v => v.to_js_string(),
    }
}

fn nullish_text(v: &Value) -> String {
    text_arg(v, "")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounds_like_javascript() {
        assert_eq!(js_round(2.5), 3.0);
        assert_eq!(js_round(-2.5), -2.0);
        assert_eq!(js_round(-2.6), -3.0);
        assert_eq!(js_round(1.4), 1.0);
    }
}
