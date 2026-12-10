//! Runtime evaluation of a parsed program against state, query data and host functions
//! (language.md §3, §5, §6).

use crate::ast::{BinOp, Expr, UnOp};
use crate::builtins::{builtin_kind, call_function, CallKind};
use crate::library::{Checked, Checker, Library};
use crate::parser::{Issue, IssueCode, ParseResult, Source};
use crate::value::{ActionPlan, ActionStep, Binding, Element, Value};
use std::borrow::Cow;

/// A host implementation of a library function; it receives the named arguments as an object.
pub type HostFn = fn(&Value) -> Value;

/// What expressions evaluate against. Borrows the runtime's store, so building one is free.
pub struct Env<'a> {
    pub library: &'a Library,
    pub state: Cow<'a, [(String, Value)]>,
    /// Current values of `Query`/`Mutation` statements.
    pub refs: Cow<'a, [(String, Value)]>,
    pub functions: &'a [(&'a str, HostFn)],
}

impl<'a> Env<'a> {
    /// The environment before anything has run: declared state, queries showing their
    /// defaults and idle mutations.
    pub fn initial(result: &'a ParseResult, library: &'a Library, functions: &'a [(&'a str, HostFn)]) -> Env<'a> {
        let mut env = Env {
            library,
            state: Cow::Borrowed(&result.state),
            refs: Cow::Owned(Vec::new()),
            functions,
        };
        for q in &result.queries {
            let data = q.defaults().map_or(Value::Null, |d| env.eval(d));
            env.refs.to_mut().push((q.id.clone(), data));
        }
        for m in &result.mutations {
            env.refs
                .to_mut()
                .push((m.id.clone(), mutation_status("idle", Value::Null, Value::Null)));
        }
        env
    }

    fn state_of(&self, name: &str) -> Value {
        lookup(&self.state, name)
    }

    /// The rendered tree, plus runtime issues (a root expression that is not a component).
    pub fn eval_root(&self, result: &ParseResult) -> (Option<Element>, Vec<Issue>) {
        if let Some(root) = &result.root {
            return (Some(self.element(root)), Vec::new());
        }
        let Some(expr) = &result.root_expression else {
            return (None, Vec::new());
        };
        match self.eval(expr) {
            Value::Element(el) => (Some(*el), Vec::new()),
            _ => {
                let issue = Issue {
                    source: Source::Runtime,
                    code: IssueCode::NoRoot,
                    statement_id: Some("root".to_string()),
                    component: self.library.root.clone(),
                    path: String::new(),
                };
                (None, vec![issue])
            }
        }
    }

    fn element(&self, el: &Element) -> Element {
        let sig = self.library.component(&el.type_name);
        let bindable = |key: &str| sig.is_some_and(|s| s.params.iter().any(|p| p.name == key && p.bindable));
        Element {
            type_name: el.type_name.clone(),
            props: el
                .props
                .iter()
                .map(|(k, v)| (k.clone(), self.prop(v, bindable(k))))
                .collect(),
            statement_id: el.statement_id.clone(),
        }
    }

    fn prop(&self, value: &Value, bindable: bool) -> Value {
        match value {
            Value::Deferred(expr) => self.arg(expr, bindable, &[]),
            Value::Arr(items) => Value::Arr(items.iter().map(|v| self.prop(v, bindable)).collect()),
            Value::Obj(entries) => Value::Obj(
                entries
                    .iter()
                    .map(|(k, v)| (k.clone(), self.prop(v, bindable)))
                    .collect(),
            ),
            Value::Element(el) => Value::Element(Box::new(self.element(el))),
            other => other.clone(),
        }
    }

    /// A component argument: `$state` on a bindable prop binds, elsewhere it reads.
    fn arg(&self, expr: &Expr, bindable: bool, scope: &[(String, Value)]) -> Value {
        if let (Expr::State(name), true) = (expr, bindable) {
            return Value::Binding(Binding::direct(name));
        }
        match self.eval_in(expr, scope) {
            Value::Binding(b) if !bindable => self.state_of(&b.target),
            other => other,
        }
    }

    pub fn eval(&self, expr: &Expr) -> Value {
        self.eval_in(expr, &[])
    }

    fn eval_in(&self, expr: &Expr, scope: &[(String, Value)]) -> Value {
        let ev = |e: &Expr| self.eval_in(e, scope);
        match expr {
            Expr::Str(s) => Value::Str(s.clone()),
            Expr::Num(n) => Value::Num(*n),
            Expr::Bool(b) => Value::Bool(*b),
            Expr::Null | Expr::Placeholder(_) => Value::Null,
            Expr::Arr(items) => Value::Arr(items.iter().map(ev).collect()),
            Expr::Obj(entries) => Value::Obj(entries.iter().map(|(k, v)| (k.clone(), ev(v))).collect()),
            Expr::Ref(name) => match scope.iter().rev().find(|(k, _)| k == name) {
                Some((_, v)) => v.clone(),
                None => panic!("reference `{name}` reached the evaluator unresolved"),
            },
            Expr::State(name) => match scope.iter().rev().find(|(k, _)| k == name) {
                Some((_, v)) => v.clone(),
                None => self.state_of(name),
            },
            Expr::RuntimeRef { name, .. } => lookup(&self.refs, name),
            Expr::Call { name, args, .. } => self.call(name, args, scope),
            Expr::Bin {
                op: BinOp::And,
                left,
                right,
            } => {
                let l = ev(left);
                if l.truthy() {
                    ev(right)
                } else {
                    l
                }
            }
            Expr::Bin {
                op: BinOp::Or,
                left,
                right,
            } => {
                let l = ev(left);
                if l.truthy() {
                    l
                } else {
                    ev(right)
                }
            }
            Expr::Bin { op, left, right } => binary(*op, &ev(left), &ev(right)),
            Expr::Unary { op: UnOp::Not, operand } => Value::Bool(!ev(operand).truthy()),
            Expr::Unary { op: UnOp::Neg, operand } => Value::Num(-ev(operand).to_number()),
            Expr::Ternary { cond, then, otherwise } => {
                if ev(cond).truthy() {
                    ev(then)
                } else {
                    ev(otherwise)
                }
            }
            Expr::Member { obj, field } => member(ev(obj), field),
            Expr::Index { obj, index } => index_value(ev(obj), ev(index)),
            Expr::Assign { target, value } => Value::Binding(Binding {
                target: target.clone(),
                expr: (**value).clone(),
            }),
        }
    }

    fn call(&self, name: &str, args: &[Expr], scope: &[(String, Value)]) -> Value {
        let ev = |e: &Expr| self.eval_in(e, scope);
        let arg = |i: usize| args.get(i).map_or(Value::Null, ev);
        match builtin_kind(name) {
            Some(CallKind::Function) if name == "Each" => return self.each(args, scope),
            Some(CallKind::Function) => {
                let values: Vec<Value> = args.iter().map(ev).collect();
                return call_function(name, &values);
            }
            Some(CallKind::Action) => {
                return Value::Plan(ActionPlan {
                    steps: self.steps(name, args, scope),
                })
            }
            None => {}
        }
        if let Some((kind, sig)) = self.library.call(name) {
            let named: Vec<(String, Value)> = sig
                .params
                .iter()
                .enumerate()
                .map(|(i, p)| (p.name.clone(), arg(i)))
                .collect();
            return match kind {
                CallKind::Action => Value::Plan(ActionPlan {
                    steps: vec![ActionStep::Custom {
                        name: name.to_string(),
                        params: named,
                    }],
                }),
                CallKind::Function => self.host_call(name, sig, named),
            };
        }
        let Some(sig) = self.library.component(name) else {
            return Value::Null;
        };
        let props = sig
            .params
            .iter()
            .zip(args)
            .map(|(p, a)| (p.name.clone(), self.arg(a, p.bindable, scope)))
            .collect();
        Value::Element(Box::new(Element {
            type_name: name.to_string(),
            props,
            statement_id: None,
        }))
    }

    /// Runtime arguments are checked like literal ones; a call that cannot run is null.
    fn host_call(&self, name: &str, sig: &crate::library::Signature, named: Vec<(String, Value)>) -> Value {
        let mut checker = Checker {
            library: self.library,
            partial: false,
            violations: Vec::new(),
        };
        for (p, (_, v)) in sig.params.iter().zip(&named) {
            if v.is_null() && p.required {
                return Value::Null;
            }
            if checker
                .check(v, &p.schema, "")
                .or_default(p.required, p.default.as_ref())
                == Checked::Invalid
            {
                return Value::Null;
            }
        }
        let Some((_, host)) = self.functions.iter().find(|(n, _)| *n == name) else {
            panic!("library function `{name}` has no host implementation");
        };
        host(&Value::Obj(named))
    }

    fn each(&self, args: &[Expr], scope: &[(String, Value)]) -> Value {
        let (Some(list), Some(Expr::Ref(var) | Expr::Str(var)), Some(template)) =
            (args.first(), args.get(1), args.get(2))
        else {
            return Value::Arr(Vec::new());
        };
        let Value::Arr(items) = self.eval_in(list, scope) else {
            return Value::Arr(Vec::new());
        };
        let mut inner = scope.to_vec();
        inner.push((var.clone(), Value::Null));
        let slot = inner.len() - 1;
        items
            .into_iter()
            .map(|item| {
                inner[slot].1 = item;
                self.eval_in(template, &inner)
            })
            .collect::<Vec<_>>()
            .into()
    }

    fn steps(&self, name: &str, args: &[Expr], scope: &[(String, Value)]) -> Vec<ActionStep> {
        let arg = |i: usize| args.get(i).map_or(Value::Null, |e| self.eval_in(e, scope));
        let text = |v: Value| {
            if v.is_null() {
                String::new()
            } else {
                v.to_js_string()
            }
        };
        match name {
            "ToAssistant" => {
                let context = arg(1);
                vec![ActionStep::ToAssistant {
                    message: text(arg(0)),
                    context: (!context.is_null()).then_some(context),
                }]
            }
            "OpenUrl" => vec![ActionStep::OpenUrl { url: text(arg(0)) }],
            "Set" => match args.first() {
                Some(Expr::State(target)) => {
                    vec![ActionStep::Set {
                        target: target.clone(),
                        value: args.get(1).cloned().unwrap_or(Expr::Null),
                    }]
                }
                _ => Vec::new(),
            },
            "Reset" => vec![ActionStep::Reset {
                targets: args
                    .iter()
                    .filter_map(|a| match a {
                        Expr::State(n) => Some(n.clone()),
                        _ => None,
                    })
                    .collect(),
            }],
            "Run" => match args.first() {
                Some(Expr::RuntimeRef { name, kind }) => {
                    vec![ActionStep::Run {
                        statement_id: name.clone(),
                        kind: *kind,
                    }]
                }
                _ => Vec::new(),
            },
            "Action" => {
                let mut steps = Vec::new();
                let mut take = |v: Value| {
                    if let Value::Plan(p) = v {
                        steps.extend(p.steps);
                    }
                };
                match arg(0) {
                    Value::Arr(items) => items.into_iter().for_each(&mut take),
                    other => take(other),
                }
                steps
            }
            other => panic!("`{other}` is not a built-in action step"),
        }
    }
}

impl From<Vec<Value>> for Value {
    fn from(items: Vec<Value>) -> Value {
        Value::Arr(items)
    }
}

/// The value a `Mutation` statement shows: `{status, data, error}`.
pub fn mutation_status(status: &str, data: Value, error: Value) -> Value {
    Value::Obj(vec![
        ("status".to_string(), Value::Str(status.to_string())),
        ("data".to_string(), data),
        ("error".to_string(), error),
    ])
}

/// Replaces `name`'s value, appending it when absent.
pub fn upsert(pairs: &mut Vec<(String, Value)>, name: &str, value: Value) {
    match pairs.iter_mut().find(|(k, _)| k == name) {
        Some((_, slot)) => *slot = value,
        None => pairs.push((name.to_string(), value)),
    }
}

pub(crate) fn lookup(pairs: &[(String, Value)], name: &str) -> Value {
    pairs
        .iter()
        .find(|(k, _)| k == name)
        .map_or(Value::Null, |(_, v)| v.clone())
}

fn binary(op: BinOp, l: &Value, r: &Value) -> Value {
    let (a, b) = (l.to_number(), r.to_number());
    match op {
        BinOp::Add if matches!(l, Value::Str(_)) || matches!(r, Value::Str(_)) => {
            let s = |v: &Value| {
                if v.is_null() {
                    String::new()
                } else {
                    v.to_js_string()
                }
            };
            Value::Str(s(l) + &s(r))
        }
        BinOp::Add => Value::Num(a + b),
        BinOp::Sub => Value::Num(a - b),
        BinOp::Mul => Value::Num(a * b),
        BinOp::Div => Value::Num(if b == 0.0 { 0.0 } else { a / b }),
        BinOp::Rem => Value::Num(if b == 0.0 { 0.0 } else { a % b }),
        BinOp::Eq => Value::Bool(l.loose_eq(r)),
        BinOp::Ne => Value::Bool(!l.loose_eq(r)),
        BinOp::Gt => Value::Bool(a > b),
        BinOp::Lt => Value::Bool(a < b),
        BinOp::Ge => Value::Bool(a >= b),
        BinOp::Le => Value::Bool(a <= b),
        BinOp::And | BinOp::Or => unreachable!("short-circuit operators are evaluated lazily"),
    }
}

fn member(base: Value, field: &str) -> Value {
    match base {
        Value::Arr(items) if field == "length" => Value::Num(items.len() as f64),
        // A field of a list plucks that field from every row.
        Value::Arr(items) => Value::Arr(items.iter().map(|i| property(i, field)).collect()),
        other => property(&other, field),
    }
}

/// JS property access: digit fields index lists, `length` measures strings.
fn property(base: &Value, field: &str) -> Value {
    match base {
        Value::Arr(items) => field
            .parse::<usize>()
            .ok()
            .and_then(|i| items.get(i))
            .cloned()
            .unwrap_or(Value::Null),
        Value::Str(s) if field == "length" => Value::Num(s.encode_utf16().count() as f64),
        other => other.get(field).cloned().unwrap_or(Value::Null),
    }
}

fn index_value(base: Value, index: Value) -> Value {
    if base.is_null() || index.is_null() {
        return Value::Null;
    }
    match base {
        Value::Arr(items) => {
            let n = index.to_number();
            if n >= 0.0 && n.fract() == 0.0 {
                items.get(n as usize).cloned().unwrap_or(Value::Null)
            } else {
                Value::Null
            }
        }
        other => other.get(&index.to_js_string()).cloned().unwrap_or(Value::Null),
    }
}

/// A state declaration's initial value: only expressions over built-in functions run at
/// declaration time; anything needing the runtime starts as null.
pub fn state_default(value: Value, declared: &[(String, Value)], library: &Library) -> Value {
    match value {
        Value::Deferred(expr) => {
            let mut pure = true;
            expr.walk(&mut |e| {
                if let Expr::Call { name, .. } = e {
                    pure &= builtin_kind(name) == Some(CallKind::Function);
                }
            });
            if !pure {
                return Value::Null;
            }
            let env = Env {
                library,
                state: Cow::Borrowed(declared),
                refs: Cow::Borrowed(&[]),
                functions: &[],
            };
            env.eval(&expr)
        }
        Value::Arr(items) => Value::Arr(items.into_iter().map(|v| state_default(v, declared, library)).collect()),
        Value::Obj(entries) => Value::Obj(
            entries
                .into_iter()
                .map(|(k, v)| (k, state_default(v, declared, library)))
                .collect(),
        ),
        other => other,
    }
}
