//! Built-in functions and action steps (language.md §5–§6).

use crate::value::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallKind {
    Function,
    Action,
}

const FUNCTIONS: [&str; 16] = [
    "Count", "First", "Last", "Sum", "Avg", "Min", "Max", "Sort", "Filter", "Round", "Abs", "Floor", "Ceil", "Sin", "Cos",
    "Each",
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

/// `Query` and `Mutation` are statement-level calls, neither components nor builtins.
pub fn is_reserved(name: &str) -> bool {
    name == "Query" || name == "Mutation"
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
pub(crate) fn locale_compare(a: &str, b: &str) -> std::cmp::Ordering {
    a.chars()
        .map(|c| fold(c).0)
        .cmp(b.chars().map(|c| fold(c).0))
        .then_with(|| a.chars().map(|c| fold(c).1).cmp(b.chars().map(|c| fold(c).1)))
        .then_with(|| a.chars().map(char::is_uppercase).cmp(b.chars().map(char::is_uppercase)))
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
        Some(Value::Arr(items)) if !items.is_empty() => Some(items.iter().map(Value::to_number).collect()),
        _ => None,
    }
}

/// Runs an eager built-in function on evaluated positional args.
pub(crate) fn call_function<'a>(name: &str, args: &'a [Value]) -> Value {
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
            let pick = |v: &'a Value| -> &'a Value {
                if field.is_empty() {
                    v
                } else {
                    resolve_field(v, &field).unwrap_or(&Value::Null)
                }
            };
            let mut keyed: Vec<(&Value, &Value)> = items.iter().map(|v| (pick(v), v)).collect();
            keyed.sort_by(|(av, _), (bv, _)| {
                let ord = if is_numeric(av) && is_numeric(bv) {
                    av.to_number().total_cmp(&bv.to_number())
                } else {
                    locale_compare(&nullish_text(av), &nullish_text(bv))
                };
                if desc {
                    ord.reverse()
                } else {
                    ord
                }
            });
            Value::Arr(keyed.into_iter().map(|(_, v)| v.clone()).collect())
        }
        "Filter" => {
            let Some(items) = array() else {
                return Value::Arr(Vec::new());
            };
            let field = text_arg(arg(1), "");
            // The parser reports a literal unknown operator; a computed one keeps nothing.
            let Some(op) = FilterOp::parse(&text_arg(arg(2), "==")) else {
                return Value::Arr(Vec::new());
            };
            let value = arg(3);
            let keep = |item: &Value| {
                let v = if field.is_empty() {
                    item
                } else {
                    resolve_field(item, &field).unwrap_or(&Value::Null)
                };
                op.test(v, value)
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
        // Radians; with `$t` they drive waves and orbits on a Canvas.
        "Sin" => elementwise(arg(0), &f64::sin),
        "Cos" => elementwise(arg(0), &f64::cos),
        other => panic!("call_function: {other} is not an eager builtin function"),
    }
}

/// A `Filter` comparison operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FilterOp {
    Eq,
    Ne,
    Gt,
    Lt,
    Ge,
    Le,
    Contains,
}

impl FilterOp {
    pub(crate) fn parse(op: &str) -> Option<FilterOp> {
        Some(match op {
            "==" => FilterOp::Eq,
            "!=" => FilterOp::Ne,
            ">" => FilterOp::Gt,
            "<" => FilterOp::Lt,
            ">=" => FilterOp::Ge,
            "<=" => FilterOp::Le,
            "contains" => FilterOp::Contains,
            _ => return None,
        })
    }

    fn test(self, v: &Value, value: &Value) -> bool {
        match self {
            FilterOp::Eq => v.loose_eq(value),
            FilterOp::Ne => !v.loose_eq(value),
            FilterOp::Gt => v.to_number() > value.to_number(),
            FilterOp::Lt => v.to_number() < value.to_number(),
            FilterOp::Ge => v.to_number() >= value.to_number(),
            FilterOp::Le => v.to_number() <= value.to_number(),
            FilterOp::Contains => nullish_text(v).contains(&nullish_text(value)),
        }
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

    #[test]
    fn sin_and_cos_are_builtins_in_radians() {
        assert_eq!(builtin_kind("Sin"), Some(CallKind::Function));
        assert_eq!(builtin_kind("Cos"), Some(CallKind::Function));
        let half_pi = Value::Num(std::f64::consts::FRAC_PI_2);
        assert!((call_function("Sin", std::slice::from_ref(&half_pi)).to_number() - 1.0).abs() < 1e-12);
        assert!(call_function("Cos", &[half_pi]).to_number().abs() < 1e-12);
    }
}
