//! Form field validation rules (`parseStructuredRules` + `validate`).

use crate::value::{js_string_to_number, Value};
use regex::Regex;

#[derive(Debug, Clone)]
pub enum Rule {
    Required,
    Email,
    Url,
    Numeric,
    Min(f64),
    Max(f64),
    MinLength(f64),
    MaxLength(f64),
    Pattern(Regex),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleError(pub String);

impl std::fmt::Display for RuleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RuleError {}

/// Rules from a `{ rule: true | arg }` object, in key order; `false`/`null` entries are off.
pub fn parse_structured_rules(rules: &Value) -> Result<Vec<Rule>, RuleError> {
    let Value::Obj(entries) = rules else {
        return Err(RuleError(format!("validation rules must be an object, got {}", rules.to_json())));
    };
    entries
        .iter()
        .filter(|(_, v)| !matches!(v, Value::Null | Value::Bool(false)))
        .map(|(k, v)| rule(k, (!matches!(v, Value::Bool(true))).then_some(v)))
        .collect()
}

fn rule(name: &str, arg: Option<&Value>) -> Result<Rule, RuleError> {
    let number = || match arg {
        Some(Value::Num(n)) => Ok(*n),
        Some(Value::Str(s)) if !js_string_to_number(s).is_nan() => Ok(js_string_to_number(s)),
        other => Err(RuleError(format!("rule {name} needs a numeric argument, got {other:?}"))),
    };
    Ok(match name {
        "required" => Rule::Required,
        "email" => Rule::Email,
        "url" => Rule::Url,
        "numeric" => Rule::Numeric,
        "min" => Rule::Min(number()?),
        "max" => Rule::Max(number()?),
        "minLength" => Rule::MinLength(number()?),
        "maxLength" => Rule::MaxLength(number()?),
        "pattern" => match arg {
            Some(Value::Str(p)) => Rule::Pattern(js_regex(p)?),
            other => return Err(RuleError(format!("rule pattern needs a string argument, got {other:?}"))),
        },
        other => return Err(RuleError(format!("unknown validation rule {other:?}"))),
    })
}

/// Compiles a JavaScript `RegExp` source (no flags). Perl classes are rewritten to JS's ASCII
/// meaning; syntax the two engines read differently (empty classes) is rejected, and anything
/// the `regex` crate lacks (lookaround, backreferences) fails to compile.
pub fn js_regex(src: &str) -> Result<Regex, RuleError> {
    let reject = |why: &str| Err(RuleError(format!("unsupported JS regex {src:?}: {why}")));
    let mut out = String::new();
    let mut in_class = false;
    let mut chars = src.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                let Some(e) = chars.next() else { return reject("trailing backslash") };
                out.push_str(match (e, in_class) {
                    ('d', _) => "[0-9]",
                    ('D', _) => "[^0-9]",
                    ('w', _) => "[0-9A-Za-z_]",
                    ('W', _) => "[^0-9A-Za-z_]",
                    ('b', false) => r"(?-u:\b)",
                    ('B', false) => r"(?-u:\B)",
                    ('b', true) => r"\x08",
                    _ => {
                        out.push('\\');
                        out.push(e);
                        continue;
                    }
                });
            }
            '[' if !in_class => {
                in_class = true;
                out.push('[');
                if chars.peek() == Some(&'^') {
                    out.push(chars.next().expect("peeked"));
                }
                if chars.peek() == Some(&']') {
                    return reject("empty character class");
                }
            }
            ']' if in_class => {
                in_class = false;
                out.push(']');
            }
            '[' => out.push_str(r"\["),
            c => out.push(c),
        }
    }
    Regex::new(&out).map_err(|e| RuleError(format!("invalid regex {src:?}: {e}")))
}

fn is_empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::Str(s) => s.is_empty(),
        Value::Arr(items) => items.is_empty(),
        Value::Obj(entries) => entries.is_empty() || v.get("value").is_some_and(is_empty),
        _ => false,
    }
}

/// JavaScript `parseFloat`: the longest numeric prefix after leading whitespace.
fn parse_float(s: &str) -> f64 {
    let t = s.trim_start_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    let body = t.strip_prefix(['+', '-']).unwrap_or(t);
    if body.starts_with("Infinity") {
        return if t.starts_with('-') { f64::NEG_INFINITY } else { f64::INFINITY };
    }
    let b = t.as_bytes();
    let mut end = t.len() - body.len();
    let digits = |from: usize| from + b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    let int_end = digits(end);
    let mut seen = int_end > end;
    end = int_end;
    if b.get(end) == Some(&b'.') {
        let frac_end = digits(end + 1);
        if frac_end > end + 1 || seen {
            seen |= frac_end > end + 1;
            end = frac_end;
        }
    }
    if !seen {
        return f64::NAN;
    }
    if matches!(b.get(end), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(b.get(end + 1), Some(b'+' | b'-')));
        let exp_end = digits(end + 1 + sign);
        if exp_end > end + 1 + sign {
            end = exp_end;
        }
    }
    t[..end].parse().expect("scanned a numeric prefix")
}

fn js_whitespace(c: char) -> bool {
    c.is_whitespace() || c == '\u{feff}'
}

/// `^[^\s@]+@[^\s@]+\.[^\s@]+$`
fn is_email(s: &str) -> bool {
    let Some((local, domain)) = s.split_once('@') else { return false };
    let plain = |p: &str| !p.contains('@') && !p.chars().any(js_whitespace);
    let dotted = domain.char_indices().any(|(i, c)| c == '.' && i > 0 && i + 1 < domain.len());
    !local.is_empty() && plain(local) && plain(domain) && dotted
}

/// Whether `new URL(s)` accepts `s`: a scheme, and for special schemes a non-empty, valid host.
fn is_url(s: &str) -> bool {
    let s = s.trim_matches(|c: char| c <= ' ');
    let Some((scheme, rest)) = s.split_once(':') else { return false };
    let mut sc = scheme.chars();
    if !sc.next().is_some_and(|c| c.is_ascii_alphabetic()) || !sc.all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) {
        return false;
    }
    if !["http", "https", "ws", "wss", "ftp"].contains(&scheme.to_ascii_lowercase().as_str()) {
        return true;
    }
    let authority = rest.trim_start_matches(['/', '\\']);
    let authority = authority.split(['/', '\\', '?', '#']).next().unwrap_or("");
    let host_port = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = match host_port.rsplit_once(':') {
        Some((h, port)) if port.chars().all(|c| c.is_ascii_digit()) && !h.starts_with('[') => h,
        _ => host_port,
    };
    !host.is_empty() && !host.chars().any(|c| c.is_whitespace() || "<>^|%".contains(c) || c.is_control())
}

fn measured(v: &Value) -> f64 {
    match v {
        Value::Num(n) => *n,
        other => parse_float(&other.to_js_string()),
    }
}

fn check(rule: &Rule, v: &Value) -> Option<String> {
    if !matches!(rule, Rule::Required) && is_empty(v) {
        return None;
    }
    let utf16_len = |s: &str| s.encode_utf16().count() as f64;
    match (rule, v) {
        (Rule::Required, _) if is_empty(v) => Some("This field is required".into()),
        (Rule::Required, Value::Obj(entries)) => {
            let all_off = entries.iter().all(|(_, x)| matches!(x, Value::Bool(false)));
            all_off.then(|| "At least one option is required".into())
        }
        (Rule::Required, _) => None,
        (Rule::Email, Value::Str(s)) if is_email(s) => None,
        (Rule::Email, _) => Some("Please enter a valid email".into()),
        (Rule::Url, Value::Str(s)) if is_url(s) => None,
        (Rule::Url, _) => Some("Please enter a valid URL".into()),
        (Rule::Numeric, Value::Num(n)) if !n.is_nan() => None,
        (Rule::Numeric, Value::Str(s)) if !parse_float(s).is_nan() && !s.trim().is_empty() => None,
        (Rule::Numeric, _) => Some("Must be a number".into()),
        (Rule::Min(min), _) => {
            let n = measured(v);
            (!n.is_nan() && n < *min).then(|| format!("Must be at least {}", crate::value::js_number_string(*min)))
        }
        (Rule::Max(max), _) => {
            let n = measured(v);
            (!n.is_nan() && n > *max).then(|| format!("Must be no more than {}", crate::value::js_number_string(*max)))
        }
        (Rule::MinLength(min), Value::Str(s)) => {
            (utf16_len(s) < *min).then(|| format!("Must be at least {} characters", crate::value::js_number_string(*min)))
        }
        (Rule::MaxLength(max), Value::Str(s)) => {
            (utf16_len(s) > *max).then(|| format!("Must be no more than {} characters", crate::value::js_number_string(*max)))
        }
        (Rule::MinLength(_) | Rule::MaxLength(_), _) => None,
        (Rule::Pattern(re), Value::Str(s)) => (!re.is_match(s)).then(|| "Invalid format".into()),
        (Rule::Pattern(_), _) => None,
    }
}

/// The first failing rule's message, `None` when `value` passes every rule.
pub fn validate(value: &Value, rules: &[Rule]) -> Option<String> {
    rules.iter().find_map(|r| check(r, value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_float_takes_the_numeric_prefix() {
        for (s, want) in [("12abc", 12.0), ("  -3.5e2x", -350.0), (".5", 0.5), ("5.", 5.0), ("1e", 1.0), ("-Infinityx", f64::NEG_INFINITY)] {
            assert_eq!(parse_float(s), want, "{s}");
        }
        for s in ["abc", "", ".", "-", "e5"] {
            assert!(parse_float(s).is_nan(), "{s}");
        }
    }

    #[test]
    fn js_regex_uses_ascii_classes_and_rejects_divergent_syntax() {
        assert!(js_regex(r"^\d+$").expect("compiles").is_match("123"));
        assert!(!js_regex(r"^\d+$").expect("compiles").is_match("١٢٣"));
        assert!(js_regex(r"^[\w-]+\b").expect("compiles").is_match("a-b c"));
        assert!(js_regex("[]a]").is_err());
        assert!(js_regex(r"(?<=a)b").is_err());
        assert!(js_regex(r"(a)\1").is_err());
    }

    #[test]
    fn urls_need_a_scheme_and_host() {
        assert!(is_url("https://openui.com/x"));
        assert!(is_url("mailto:a@b.c"));
        assert!(!is_url("openui.com"));
        assert!(!is_url("https://"));
        assert!(!is_url("https://a b"));
    }
}
