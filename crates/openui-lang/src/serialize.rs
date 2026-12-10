//! Element tree → OpenUI Lang source (`jsonToOpenUI`), the inverse of parse + evaluate.

use crate::ast::{Expr, UnOp, PREC_ATOM, PREC_MEMBER, PREC_TERNARY, PREC_UNARY};
use crate::builtins::builtin_kind;
use crate::library::Library;
use crate::value::{js_number_string, ActionStep, Binding, Element, Value};

/// Converts a rendered tree back to source text: the root statement first, then every element
/// that came from its own statement (children before parents), then non-null `state` declarations.
pub fn json_to_openui(root: &Element, library: &Library, state: &[(String, Value)]) -> String {
    let mut out = Serializer { library, statements: Vec::new() };
    let root_expr = out.element_expr(root);
    let root_id = root.statement_id.as_deref().unwrap_or("root");
    let mut lines = vec![format!("{root_id} = {root_expr}")];
    lines.extend(out.statements.into_iter().filter(|(id, _)| id != root_id).map(|(_, text)| text));
    let mut decls = Serializer { library, statements: Vec::new() };
    for (name, value) in state.iter().filter(|(_, v)| !v.is_null()) {
        lines.push(format!("{name} = {}", decls.value(value)));
    }
    lines.join("\n")
}

/// An expression in source form; `@`-prefixes library and built-in calls except `Action`.
pub fn serialize_expr(e: &Expr, library: &Library) -> String {
    match e {
        Expr::Str(s) => quote(s),
        Expr::Num(n) => js_number_string(*n),
        Expr::Bool(b) => b.to_string(),
        Expr::Null => "null".into(),
        Expr::Ref(n) | Expr::State(n) | Expr::Placeholder(n) | Expr::RuntimeRef { name: n, .. } => n.clone(),
        Expr::Arr(items) => format!("[{}]", join(items.iter().map(|i| serialize_expr(i, library)))),
        Expr::Obj(entries) => {
            format!("{{{}}}", join(entries.iter().map(|(k, v)| format!("{}: {}", key(k), serialize_expr(v, library)))))
        }
        Expr::Bin { op, left, right } => {
            // Left-associative: a right operand that binds no tighter needs parens.
            let p = op.precedence();
            format!("{} {} {}", operand(left, p, library), op.symbol(), operand(right, p + 1, library))
        }
        Expr::Unary { op, operand: inner } => {
            let sym = match op {
                UnOp::Not => "!",
                UnOp::Neg => "-",
            };
            format!("{sym}{}", operand(inner, PREC_UNARY, library))
        }
        Expr::Ternary { cond, then, otherwise } => format!(
            "{} ? {} : {}",
            operand(cond, 2, library),
            operand(then, 2, library),
            operand(otherwise, 2, library)
        ),
        Expr::Member { obj, field } => format!("{}.{field}", operand(obj, PREC_MEMBER, library)),
        Expr::Index { obj, index } => {
            format!("{}[{}]", operand(obj, PREC_MEMBER, library), serialize_expr(index, library))
        }
        Expr::Assign { target, value } => format!("{target} = {}", serialize_expr(value, library)),
        Expr::Call { name, args, .. } => call(name, args.iter().map(|a| serialize_expr(a, library)), library),
    }
}

fn operand(e: &Expr, min: u8, library: &Library) -> String {
    let prec = match e {
        Expr::Ternary { .. } => PREC_TERNARY,
        Expr::Bin { op, .. } => op.precedence(),
        Expr::Unary { .. } => PREC_UNARY,
        _ => PREC_ATOM,
    };
    let inner = serialize_expr(e, library);
    if prec < min {
        format!("({inner})")
    } else {
        inner
    }
}

fn call(name: &str, args: impl Iterator<Item = String>, library: &Library) -> String {
    let at = name != "Action" && (builtin_kind(name).is_some() || library.call(name).is_some());
    format!("{}{name}({})", if at { "@" } else { "" }, join(args))
}

fn join(parts: impl Iterator<Item = String>) -> String {
    parts.collect::<Vec<_>>().join(", ")
}

fn quote(s: &str) -> String {
    serde_json::to_string(s).expect("strings serialize")
}

fn key(k: &str) -> String {
    let mut chars = k.chars();
    let ident = chars.next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '$')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$');
    if ident {
        k.to_string()
    } else {
        quote(k)
    }
}

struct Serializer<'a> {
    library: &'a Library,
    /// `(statement id, full statement text)` in depth-first post-order.
    statements: Vec<(String, String)>,
}

impl Serializer<'_> {
    fn value(&mut self, v: &Value) -> String {
        match v {
            Value::Null => "null".into(),
            Value::Bool(b) => b.to_string(),
            Value::Num(n) => js_number_string(*n),
            Value::Str(s) => quote(s),
            Value::Arr(items) => format!("[{}]", join(items.iter().map(|i| self.value(i)))),
            Value::Obj(entries) => {
                format!("{{{}}}", join(entries.iter().map(|(k, v)| format!("{}: {}", key(k), self.value(v)))))
            }
            Value::Element(el) => match &el.statement_id {
                Some(id) => {
                    if !self.statements.iter().any(|(s, _)| s == id) {
                        let expr = self.element_expr(el);
                        self.statements.push((id.clone(), format!("{id} = {expr}")));
                    }
                    id.clone()
                }
                None => self.element_expr(el),
            },
            Value::Plan(plan) => call(
                "Action",
                std::iter::once(format!("[{}]", join(plan.steps.iter().map(|s| self.step(s))))),
                self.library,
            ),
            Value::Binding(b) => self.binding(b),
            Value::Deferred(e) => serialize_expr(e, self.library),
        }
    }

    fn binding(&self, b: &Binding) -> String {
        if *b == Binding::direct(&b.target) {
            b.target.clone()
        } else {
            format!("{} = {}", b.target, serialize_expr(&b.expr, self.library))
        }
    }

    fn step(&mut self, step: &ActionStep) -> String {
        let lib = self.library;
        match step {
            ActionStep::ToAssistant { message, context } => {
                let mut args = vec![quote(message)];
                args.extend(context.iter().map(|c| self.value(c)));
                call("ToAssistant", args.into_iter(), lib)
            }
            ActionStep::OpenUrl { url } => call("OpenUrl", std::iter::once(quote(url)), lib),
            ActionStep::Set { target, value } => {
                call("Set", [target.clone(), serialize_expr(value, lib)].into_iter(), lib)
            }
            ActionStep::Reset { targets } => call("Reset", targets.iter().cloned(), lib),
            ActionStep::Run { statement_id, .. } => call("Run", std::iter::once(statement_id.clone()), lib),
            ActionStep::Custom { name, params } => {
                let order: Vec<String> = match lib.call(name) {
                    Some((_, sig)) => sig.params.iter().map(|p| p.name.clone()).collect(),
                    None => params.iter().map(|(k, _)| k.clone()).collect(),
                };
                let args: Vec<String> = order
                    .iter()
                    .map(|k| params.iter().find(|(p, _)| p == k).map_or("null".into(), |(_, v)| self.value(v)))
                    .collect();
                call(name, args.into_iter(), lib)
            }
        }
    }

    fn element_expr(&mut self, el: &Element) -> String {
        let Some(sig) = self.library.component(&el.type_name) else {
            let args: Vec<String> = el.props.iter().map(|(_, v)| self.value(v)).collect();
            return format!("{}({})", el.type_name, args.join(", "));
        };
        let mut args: Vec<String> =
            sig.params.iter().map(|p| el.prop(&p.name).map_or("null".into(), |v| self.value(v))).collect();
        while args.last().is_some_and(|a| a == "null") && !sig.params[args.len() - 1].required {
            args.pop();
        }
        format!("{}({})", el.type_name, args.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expr::parse_expression;
    use crate::lexer::tokenize;

    #[test]
    fn expressions_round_trip_with_minimal_parens() {
        let library =
            Library::from_json(&serde_json::json!({"root": "Stack", "schema": {"$defs": {}}})).expect("library");
        for src in [
            "a - (b - c) * -d",
            "!(x && y) || z",
            "c ? (d ? 1 : 2) : obj.k[0]",
            "{a: 1, \"b c\": [\"s\", null]}",
            "@Count(xs) + $n",
        ] {
            let e = parse_expression(&tokenize(src));
            assert_eq!(serialize_expr(&e, &library), src);
        }
    }
}
