//! Whole-program parsing: statements, the entry point, reference resolution and argument
//! validation against the library (language.md §1, §4). Values that can only be known at
//! runtime (state, queries, functions, actions) stay as [`Value::Deferred`] expressions.

use crate::ast::{CallSyntax, Expr, UnOp};
use crate::builtins::{builtin_kind, is_reserved, CallKind};
use crate::eval::state_default;
use crate::expr::parse_expression;
use crate::lexer::tokenize_spanned;
use crate::library::{Checked, Checker, Library, Param, Signature, ViolationCode};
use crate::preprocess::preprocess;
use crate::statements::{auto_close, split, Lhs};
use crate::value::{Element, RefKind, Value};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueCode {
    UnknownComponent,
    UnknownFunction,
    InlineReserved,
    ExcessArgs,
    MissingRequired,
    NullRequired,
    TypeMismatch,
    NoRoot,
}

impl IssueCode {
    pub fn as_str(self) -> &'static str {
        match self {
            IssueCode::UnknownComponent => "unknown-component",
            IssueCode::UnknownFunction => "unknown-function",
            IssueCode::InlineReserved => "inline-reserved",
            IssueCode::ExcessArgs => "excess-args",
            IssueCode::MissingRequired => "missing-required",
            IssueCode::NullRequired => "null-required",
            IssueCode::TypeMismatch => "type-mismatch",
            IssueCode::NoRoot => "no-root",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Parser,
    Runtime,
}

impl Source {
    pub fn as_str(self) -> &'static str {
        match self {
            Source::Parser => "parser",
            Source::Runtime => "runtime",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Issue {
    pub source: Source,
    pub code: IssueCode,
    pub statement_id: Option<String>,
    /// The component or call the issue is about.
    pub component: String,
    /// JSON pointer to the offending argument, empty for the whole call.
    pub path: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolStatement {
    pub id: String,
    /// `Query(tool, args, defaults)` / `Mutation(tool, args)` arguments, references resolved.
    pub args: Vec<Expr>,
}

impl ToolStatement {
    /// The tool name; fails loudly when it is not a string literal.
    pub fn tool(&self) -> &str {
        match self.args.first() {
            Some(Expr::Str(name)) => name,
            other => panic!("`{}` names its tool with {other:?}, not a string", self.id),
        }
    }

    pub fn tool_args(&self) -> Option<&Expr> {
        self.args.get(1)
    }

    /// The data a query shows before it has run.
    pub fn defaults(&self) -> Option<&Expr> {
        self.args.get(2)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct ParseResult {
    pub root: Option<Element>,
    /// A root that only becomes a component at runtime (e.g. a ternary over state).
    pub root_expression: Option<Expr>,
    pub incomplete: bool,
    pub unresolved: Vec<String>,
    pub orphaned: Vec<String>,
    pub statement_count: usize,
    pub errors: Vec<Issue>,
    pub state: Vec<(String, Value)>,
    pub queries: Vec<ToolStatement>,
    pub mutations: Vec<ToolStatement>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Value,
    State,
    Query,
    Mutation,
}

#[derive(Clone)]
struct Statement {
    id: String,
    kind: Kind,
    expr: Expr,
}

fn reserved_call(expr: &Expr) -> Option<RefKind> {
    match expr {
        Expr::Call { name, .. } if name == "Query" => Some(RefKind::Query),
        Expr::Call { name, .. } if name == "Mutation" => Some(RefKind::Mutation),
        _ => None,
    }
}

fn classify(lhs: Lhs, expr: &Expr) -> Kind {
    match (reserved_call(expr), lhs) {
        (Some(RefKind::Query), _) => Kind::Query,
        (Some(RefKind::Mutation), _) => Kind::Mutation,
        (None, Lhs::State) => Kind::State,
        (None, Lhs::Name) => Kind::Value,
    }
}

/// Parses a complete (or truncated) program. Truncated input is auto-closed and reported as
/// `incomplete`.
pub fn parse(input: &str, library: &Library) -> ParseResult {
    let cleaned = preprocess(input);
    if cleaned.is_empty() {
        return ParseResult {
            incomplete: true,
            ..ParseResult::default()
        };
    }
    let (closed, incomplete) = auto_close(&cleaned);
    assemble(statements(&closed).into_iter().map(|(_, s)| s), incomplete, library)
}

/// The statements of `text`, each with the byte offset where it starts.
fn statements(text: &str) -> Vec<(usize, Statement)> {
    split(&tokenize_spanned(text))
        .into_iter()
        .map(|r| {
            let expr = parse_expression(&r.tokens);
            let stmt = Statement {
                kind: classify(r.lhs, &expr),
                id: r.id,
                expr,
            };
            (r.start, stmt)
        })
        .collect()
}

fn assemble(parsed: impl IntoIterator<Item = Statement>, incomplete: bool, library: &Library) -> ParseResult {
    let mut stmts: Vec<Statement> = Vec::new();
    let mut count = 0;
    for stmt in parsed {
        count += 1;
        // A redefinition replaces the earlier statement but keeps its position.
        match stmts.iter_mut().find(|s| s.id == stmt.id) {
            Some(slot) => *slot = stmt,
            None => stmts.push(stmt),
        }
    }
    if stmts.is_empty() {
        return ParseResult {
            incomplete,
            ..ParseResult::default()
        };
    }
    build(&stmts, library, incomplete, count)
}

/// Incremental parsing: statements behind a watermark are parsed once and reused, so each
/// chunk only re-lexes the statements still being written.
pub struct StreamParser<'a> {
    library: &'a Library,
    buffer: String,
    /// Preprocessed text up to the watermark, and the statements it holds.
    settled: String,
    settled_stmts: Vec<Statement>,
}

/// Statements kept above the watermark: the last may still grow, and the one before it is only
/// known to have ended once the last one's first line is complete.
const OPEN_STATEMENTS: usize = 2;

impl<'a> StreamParser<'a> {
    pub fn new(library: &'a Library) -> StreamParser<'a> {
        StreamParser {
            library,
            buffer: String::new(),
            settled: String::new(),
            settled_stmts: Vec::new(),
        }
    }

    /// `complete` marks the last chunk; until then the result is always incomplete.
    pub fn push(&mut self, chunk: &str, complete: bool) -> ParseResult {
        self.buffer.push_str(chunk);
        self.result(complete)
    }

    /// Replaces the whole text, for producers that resend the full message.
    pub fn set(&mut self, text: &str, complete: bool) -> ParseResult {
        self.buffer = text.to_string();
        self.result(complete)
    }

    pub fn result(&mut self, complete: bool) -> ParseResult {
        let cleaned = preprocess(&self.buffer);
        if cleaned.is_empty() {
            return ParseResult {
                incomplete: true,
                ..ParseResult::default()
            };
        }
        // Preprocessing can rewrite earlier text (a closing fence, a comment); start over then.
        if !cleaned.starts_with(&self.settled) {
            self.settled.clear();
            self.settled_stmts.clear();
        }
        let tail = &cleaned[self.settled.len()..];
        let (closed, incomplete) = auto_close(tail);
        let mut fresh = statements(&closed);
        if fresh.len() > OPEN_STATEMENTS {
            let keep = fresh.len() - OPEN_STATEMENTS;
            self.settled.push_str(&tail[..fresh[keep].0]);
            self.settled_stmts.extend(fresh.drain(..keep).map(|(_, s)| s));
        }
        let all = self.settled_stmts.iter().cloned().chain(fresh.into_iter().map(|(_, s)| s));
        let mut result = assemble(all, incomplete, self.library);
        result.incomplete |= !complete;
        result
    }
}

fn is_component_call(expr: &Expr, library: &Library) -> bool {
    matches!(expr, Expr::Call { name, syntax: CallSyntax::Plain, .. }
        if builtin_kind(name).is_none() && !is_reserved(name) && library.call(name).is_none())
}

/// `root` when defined; otherwise the first statement calling the library's root component.
fn pick_entry<'s>(stmts: &'s [Statement], library: &Library) -> Option<(&'s Statement, bool)> {
    if let Some(s) = stmts.iter().find(|s| s.id == "root") {
        return Some((s, false));
    }
    stmts
        .iter()
        .find(|s| {
            s.kind == Kind::Value
                && is_component_call(&s.expr, library)
                && matches!(&s.expr, Expr::Call { name, .. } if *name == library.root)
        })
        .map(|s| (s, true))
}

fn build(stmts: &[Statement], library: &Library, incomplete: bool, count: usize) -> ParseResult {
    let entry = pick_entry(stmts, library);
    let mut m = Materializer {
        library,
        stmts,
        visited: Vec::new(),
        unresolved: Vec::new(),
        errors: Vec::new(),
        partial: incomplete,
        current: entry.map(|(s, _)| s.id.clone()),
        unreached: stmts
            .iter()
            .filter(|s| s.kind == Kind::Value && Some(&s.id) != entry.map(|(e, _)| &e.id))
            .map(|s| s.id.clone())
            .collect(),
        memo_value: HashMap::new(),
        memo_expr: HashMap::new(),
    };
    let mut root = None;
    let mut root_expression = None;
    if let Some((e, _)) = entry {
        match m.value(&e.expr) {
            Value::Element(mut el) => {
                el.statement_id = Some(e.id.clone());
                root = Some(*el);
            }
            Value::Deferred(x) if contains_component(&x, library) => root_expression = Some(*x),
            _ => {}
        }
    }

    let mut state: Vec<(String, Value)> = Vec::new();
    let mut queries = Vec::new();
    let mut mutations = Vec::new();
    for s in stmts {
        m.current = Some(s.id.clone());
        match s.kind {
            Kind::Value => {}
            Kind::State => {
                let init = m.value(&s.expr);
                let v = state_default(init, &state, library);
                state.push((s.id.clone(), v));
            }
            Kind::Query | Kind::Mutation => {
                let Expr::Call { args, .. } = &s.expr else {
                    unreachable!("classified as a reserved call")
                };
                let stmt = ToolStatement {
                    id: s.id.clone(),
                    args: args.iter().map(|a| m.expr(a, &[])).collect(),
                };
                if s.kind == Kind::Query {
                    queries.push(stmt);
                } else {
                    mutations.push(stmt);
                }
            }
        }
    }

    // The store declares every `$name` a program reads, even without a declaration.
    for s in stmts {
        for name in s.expr.state_refs() {
            if !state.iter().any(|(k, _)| *k == name) {
                state.push((name, Value::Null));
            }
        }
    }

    m.current = entry.map(|(s, _)| s.id.clone());
    let root_name = library.root.clone();
    let no_root = match entry {
        None => true,
        Some((e, fallback)) => {
            fallback || (root.is_none() && root_expression.is_none() && !resolves_to_component(&e.expr, stmts, library))
        }
    };
    if no_root {
        m.issue(IssueCode::NoRoot, &root_name, "");
    }
    ParseResult {
        root,
        root_expression,
        incomplete,
        unresolved: m.unresolved,
        orphaned: if entry.is_some() { m.unreached } else { Vec::new() },
        statement_count: count,
        errors: m.errors,
        state,
        queries,
        mutations,
    }
}

fn contains_component(expr: &Expr, library: &Library) -> bool {
    let mut found = false;
    expr.walk(&mut |e| found |= is_component_call(e, library));
    found
}

fn resolves_to_component<'s>(mut expr: &'s Expr, stmts: &'s [Statement], library: &Library) -> bool {
    let mut seen: Vec<&str> = Vec::new();
    while let Expr::Ref(n) = expr {
        if seen.contains(&n.as_str()) {
            return false;
        }
        seen.push(n);
        match stmts.iter().find(|s| s.id == *n) {
            Some(s) => expr = &s.expr,
            None => return false,
        }
    }
    is_component_call(expr, library)
}

/// A literal argument known at parse time, `None` when it needs evaluation.
fn literal(expr: &Expr) -> Option<Value> {
    Some(match expr {
        Expr::Str(s) => Value::Str(s.clone()),
        Expr::Num(n) => Value::Num(*n),
        Expr::Bool(b) => Value::Bool(*b),
        Expr::Null => Value::Null,
        Expr::Unary { op: UnOp::Neg, operand } => match **operand {
            Expr::Num(n) => Value::Num(-n),
            _ => return None,
        },
        Expr::Arr(items) => Value::Arr(items.iter().map(literal).collect::<Option<_>>()?),
        Expr::Obj(entries) => Value::Obj(
            entries
                .iter()
                .map(|(k, v)| literal(v).map(|v| (k.clone(), v)))
                .collect::<Option<_>>()?,
        ),
        _ => return None,
    })
}

fn literal_expr(value: &Value) -> Expr {
    match value {
        Value::Null => Expr::Null,
        Value::Bool(b) => Expr::Bool(*b),
        Value::Num(n) => Expr::Num(*n),
        Value::Str(s) => Expr::Str(s.clone()),
        Value::Arr(items) => Expr::Arr(items.iter().map(literal_expr).collect()),
        Value::Obj(entries) => Expr::Obj(entries.iter().map(|(k, v)| (k.clone(), literal_expr(v))).collect()),
        other => panic!("schema defaults are data, got {other:?}"),
    }
}

enum Target<'s> {
    Unresolved,
    Runtime(RefKind),
    Found(&'s Expr),
}

struct Materializer<'a> {
    library: &'a Library,
    stmts: &'a [Statement],
    /// Statements being resolved: meeting one again is a cycle.
    visited: Vec<String>,
    unresolved: Vec<String>,
    errors: Vec<Issue>,
    partial: bool,
    current: Option<String>,
    unreached: Vec<String>,
    memo_value: HashMap<String, Value>,
    memo_expr: HashMap<String, Expr>,
}

impl<'a> Materializer<'a> {
    fn issue(&mut self, code: IssueCode, component: &str, path: &str) {
        self.errors.push(Issue {
            source: Source::Parser,
            code,
            statement_id: self.current.clone(),
            component: component.to_string(),
            path: path.to_string(),
        });
    }

    fn is_runtime(&self, name: &str) -> bool {
        builtin_kind(name).is_some() || is_reserved(name) || self.library.call(name).is_some()
    }

    fn target(&mut self, name: &str) -> Target<'a> {
        let stmts = self.stmts;
        let found = stmts.iter().find(|s| s.id == name);
        match found {
            Some(s) if !self.visited.iter().any(|v| v == name) => {
                self.unreached.retain(|u| u != name);
                match reserved_call(&s.expr) {
                    Some(kind) => Target::Runtime(kind),
                    None => Target::Found(&s.expr),
                }
            }
            _ => {
                self.unresolved.push(name.to_string());
                Target::Unresolved
            }
        }
    }

    /// Runs `f` inside statement `name`, memoizing the result unless it met unresolved names
    /// (those depend on the path that reached the statement).
    fn within<T: Clone>(&mut self, name: &str, memo: fn(&mut Self) -> &mut HashMap<String, T>, f: impl FnOnce(&mut Self) -> T) -> T {
        if let Some(hit) = memo(self).get(name) {
            return hit.clone();
        }
        self.visited.push(name.to_string());
        let outer = self.current.replace(name.to_string());
        let before = self.unresolved.len();
        let out = f(self);
        if self.unresolved.len() == before {
            memo(self).insert(name.to_string(), out.clone());
        }
        self.current = outer;
        self.visited.pop();
        out
    }

    fn resolve_value(&mut self, name: &str) -> Value {
        match self.target(name) {
            Target::Unresolved => Value::Null,
            Target::Runtime(kind) => Value::Deferred(Box::new(Expr::RuntimeRef {
                name: name.to_string(),
                kind,
            })),
            Target::Found(expr) => self.within(name, |m| &mut m.memo_value, |m| match m.value(expr) {
                Value::Element(mut el) => {
                    el.statement_id = Some(name.to_string());
                    Value::Element(el)
                }
                other => other,
            }),
        }
    }

    fn resolve_expr(&mut self, name: &str) -> Expr {
        match self.target(name) {
            Target::Unresolved => Expr::Placeholder(name.to_string()),
            Target::Runtime(kind) => Expr::RuntimeRef {
                name: name.to_string(),
                kind,
            },
            Target::Found(expr) => self.within(name, |m| &mut m.memo_expr, |m| m.expr(expr, &[])),
        }
    }

    /// An argument value: literals and components are built now, the rest is deferred.
    fn value(&mut self, expr: &Expr) -> Value {
        match expr {
            Expr::Ref(n) => self.resolve_value(n),
            Expr::Placeholder(_) | Expr::Null => Value::Null,
            Expr::Str(s) => Value::Str(s.clone()),
            Expr::Num(n) => Value::Num(*n),
            Expr::Bool(b) => Value::Bool(*b),
            Expr::Arr(items) => {
                let mut out = Vec::new();
                for item in items {
                    if matches!(item, Expr::Placeholder(_)) {
                        continue;
                    }
                    let v = self.value(item);
                    // A dropped component or unresolved reference leaves no hole in a list.
                    if v.is_null() && matches!(item, Expr::Call { .. } | Expr::Ref(_)) {
                        continue;
                    }
                    out.push(v);
                }
                Value::Arr(out)
            }
            Expr::Obj(entries) => Value::Obj(entries.iter().map(|(k, v)| (k.clone(), self.value(v))).collect()),
            Expr::Call { name, syntax, args } => {
                if *syntax == CallSyntax::At && !self.is_runtime(name) {
                    self.issue(IssueCode::UnknownFunction, name, "");
                    return Value::Null;
                }
                if is_reserved(name) {
                    self.issue(IssueCode::InlineReserved, name, "");
                    return Value::Null;
                }
                if self.is_runtime(name) {
                    return Value::Deferred(Box::new(self.expr(expr, &[])));
                }
                self.component(name, args)
            }
            _ => Value::Deferred(Box::new(self.expr(expr, &[]))),
        }
    }

    fn check(&mut self, owner: &str, value: &Value, param: &Param) -> Checked {
        let mut checker = Checker {
            library: self.library,
            partial: self.partial,
            violations: Vec::new(),
        };
        let out = checker
            .check(value, &param.schema, "")
            .or_default(param.required, param.default.as_ref());
        for v in checker.violations {
            let code = match v.code {
                ViolationCode::TypeMismatch => IssueCode::TypeMismatch,
                ViolationCode::MissingRequired => IssueCode::MissingRequired,
                ViolationCode::NullRequired => IssueCode::NullRequired,
            };
            self.issue(code, owner, &format!("/{}{}", param.name, v.path));
        }
        out
    }

    fn component(&mut self, name: &str, args: &[Expr]) -> Value {
        let Some(sig) = self.library.component(name) else {
            self.issue(IssueCode::UnknownComponent, name, "");
            return Value::Null;
        };
        let mut props: Vec<(String, Value)> = Vec::new();
        let mut dropped = false;
        for (param, arg) in sig.params.iter().zip(args) {
            let v = self.value(arg);
            match self.check(name, &v, param) {
                Checked::Valid(next) => props.push((param.name.clone(), next)),
                Checked::Absent => {}
                Checked::Invalid => {
                    dropped = true;
                    props.push((param.name.clone(), v));
                }
            }
        }
        if args.len() > sig.params.len() {
            self.issue(IssueCode::ExcessArgs, name, "");
        }
        for param in sig.params.iter().filter(|p| p.required) {
            let slot = props.iter_mut().find(|(k, _)| *k == param.name);
            if slot.as_ref().is_some_and(|(_, v)| !v.is_null()) {
                continue;
            }
            match (slot, &param.default) {
                (Some(slot), Some(d)) => slot.1 = d.clone(),
                (None, Some(d)) => props.push((param.name.clone(), d.clone())),
                (slot, None) => {
                    let code = if slot.is_some() { IssueCode::NullRequired } else { IssueCode::MissingRequired };
                    self.issue(code, name, &format!("/{}", param.name));
                    dropped = true;
                }
            }
        }
        if dropped {
            return Value::Null;
        }
        Value::Element(Box::new(Element {
            type_name: name.to_string(),
            props,
            statement_id: None,
        }))
    }

    /// An expression with statement references inlined; `scoped` names are `@Each` variables.
    fn expr(&mut self, expr: &Expr, scoped: &[String]) -> Expr {
        let sub = |m: &mut Self, e: &Expr| Box::new(m.expr(e, scoped));
        match expr {
            Expr::Ref(n) if scoped.contains(n) => expr.clone(),
            Expr::Ref(n) => self.resolve_expr(n),
            Expr::Str(_) | Expr::Num(_) | Expr::Bool(_) | Expr::Null => expr.clone(),
            Expr::State(_) | Expr::RuntimeRef { .. } | Expr::Placeholder(_) => expr.clone(),
            Expr::Arr(items) => Expr::Arr(items.iter().map(|e| self.expr(e, scoped)).collect()),
            Expr::Obj(entries) => Expr::Obj(entries.iter().map(|(k, v)| (k.clone(), self.expr(v, scoped))).collect()),
            Expr::Call { name, syntax, args } => self.call(name, *syntax, args, scoped),
            Expr::Bin { op, left, right } => Expr::Bin {
                op: *op,
                left: sub(self, left),
                right: sub(self, right),
            },
            Expr::Unary { op, operand } => Expr::Unary {
                op: *op,
                operand: sub(self, operand),
            },
            Expr::Ternary { cond, then, otherwise } => Expr::Ternary {
                cond: sub(self, cond),
                then: sub(self, then),
                otherwise: sub(self, otherwise),
            },
            Expr::Member { obj, field } => Expr::Member {
                obj: sub(self, obj),
                field: field.clone(),
            },
            Expr::Index { obj, index } => Expr::Index {
                obj: sub(self, obj),
                index: sub(self, index),
            },
            Expr::Assign { target, value } => Expr::Assign {
                target: target.clone(),
                value: sub(self, value),
            },
        }
    }

    fn call(&mut self, name: &str, syntax: CallSyntax, args: &[Expr], scoped: &[String]) -> Expr {
        let rebuilt = |args: Vec<Expr>| Expr::Call {
            name: name.to_string(),
            syntax,
            args,
        };
        if syntax == CallSyntax::At && !self.is_runtime(name) {
            self.issue(IssueCode::UnknownFunction, name, "");
            return Expr::Null;
        }
        let each_var = match (name, args.get(1)) {
            ("Each", Some(Expr::Ref(v) | Expr::Str(v))) if args.len() >= 3 => Some(v),
            _ => None,
        };
        if let Some(var) = each_var {
            let mut inner = scoped.to_vec();
            inner.push(var.clone());
            let args = args
                .iter()
                .enumerate()
                .map(|(i, a)| if i == 1 { a.clone() } else { self.expr(a, &inner) })
                .collect();
            return rebuilt(args);
        }
        let args: Vec<Expr> = args.iter().map(|a| self.expr(a, scoped)).collect();
        if builtin_kind(name).is_some() || is_reserved(name) {
            return rebuilt(args);
        }
        if let Some((kind, sig)) = self.library.call(name) {
            return match (self.map_call_args(name, args, sig, kind), kind) {
                (Some(args), _) => rebuilt(args),
                (None, CallKind::Action) => Expr::Call {
                    name: "Action".to_string(),
                    syntax: CallSyntax::At,
                    args: vec![Expr::Arr(Vec::new())],
                },
                (None, CallKind::Function) => Expr::Null,
            };
        }
        if self.library.component(name).is_none() {
            self.issue(IssueCode::UnknownComponent, name, "");
        }
        rebuilt(args)
    }

    /// Validates the literal arguments of a library function or action. `None` means the
    /// call cannot run: a function yields null and an action does nothing.
    fn map_call_args(&mut self, name: &str, mut args: Vec<Expr>, sig: &Signature, kind: CallKind) -> Option<Vec<Expr>> {
        if args.len() > sig.params.len() {
            self.issue(IssueCode::ExcessArgs, name, "");
        }
        let before = self.errors.len();
        let mut invalid = false;
        for (i, param) in sig.params.iter().enumerate() {
            let given = args.get(i);
            let Some(lit) = given.map_or(Some(Value::Null), literal) else {
                continue;
            };
            if lit.is_null() {
                if !param.required || param.default.is_some() {
                    continue;
                }
                let code = if given.is_some() { IssueCode::NullRequired } else { IssueCode::MissingRequired };
                self.issue(code, name, &format!("/{}", param.name));
                invalid = true;
                continue;
            }
            match self.check(name, &lit, param) {
                Checked::Valid(next) if next != lit => args[i] = literal_expr(&next),
                Checked::Valid(_) => {}
                Checked::Absent => args[i] = Expr::Null,
                Checked::Invalid => invalid = true,
            }
        }
        if kind == CallKind::Action && self.errors.len() > before {
            invalid = true;
        }
        (!invalid).then_some(args)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streaming_matches_batch_at_every_prefix() {
        let library = Library::from_json(&serde_json::json!({
            "root": "Stack",
            "components": {
                "Stack": {"signature": "Stack(children: any[])", "description": ""},
                "Text": {"signature": "Text(text: string)", "description": ""}
            },
            "schema": {"$defs": {
                "Stack": {"properties": {"children": {}}, "required": ["children"]},
                "Text": {"properties": {"text": {"type": "string"}}, "required": ["text"]}
            }}
        }))
        .expect("library");
        let program = "```openui\n$n = 1\nroot = Stack([a, b, c])\n// note\na = Text(\"x\\n\" + $n)\nb = Text(\"(\")\nprose here\nb = Text(\"y\")\nc = Text(@Count([1, 2]) == 2 ? \"two\" : \"no\")\n```";
        let mut stream = StreamParser::new(&library);
        let mut prefix = String::new();
        for ch in program.chars() {
            prefix.push(ch);
            let streamed = stream.push(&ch.to_string(), false);
            let mut batch = parse(&prefix, &library);
            batch.incomplete = true;
            assert_eq!(streamed, batch, "after {prefix:?}");
        }
    }
}
