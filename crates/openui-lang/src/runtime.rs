//! Headless runtime: the state store, query re-runs, mutations and action plans that sit
//! between a parsed program and a host UI (language.md §5, §6).

use crate::eval::{lookup, mutation_status, upsert, Env, HostFn};
use crate::library::Library;
use crate::parser::{ParseResult, ToolStatement};
use crate::value::{ActionStep, Element, RefKind, Value};
use std::borrow::Cow;

/// Runs `Query`/`Mutation` tools; `None` means the host has no such tool.
pub trait ToolProvider {
    fn call(&mut self, tool: &str, args: &Value) -> Option<Value>;
}

/// What a triggered action asks the host to do.
#[derive(Debug, Clone, PartialEq)]
pub struct ActionEvent {
    /// `continue_conversation`, `open_url` or a library action name.
    pub kind: String,
    pub params: Value,
    pub message: String,
    pub form_state: Value,
    pub form_name: Option<String>,
}

pub struct Runtime<'a> {
    library: &'a Library,
    functions: &'a [(&'a str, HostFn)],
    result: ParseResult,
    store: Vec<(String, Value)>,
    refs: Vec<(String, Value)>,
    /// Arguments each query last ran with; `None` until it runs or after `Run` invalidates it.
    fetched: Vec<Option<Value>>,
}

/// More rounds than any finite chain of queries feeding each other's arguments needs.
const SETTLE_ROUNDS: usize = 32;

impl<'a> Runtime<'a> {
    /// Mounts a program and runs its queries.
    pub fn mount(
        result: ParseResult,
        library: &'a Library,
        functions: &'a [(&'a str, HostFn)],
        tools: &mut dyn ToolProvider,
    ) -> Runtime<'a> {
        let (state, refs) = {
            let env = Env::initial(&result, library, functions);
            (env.state.into_owned(), env.refs.into_owned())
        };
        let mut rt =
            Runtime { library, functions, fetched: vec![None; result.queries.len()], result, store: state, refs };
        rt.settle(tools);
        rt
    }

    fn env(&self) -> Env<'_> {
        Env {
            library: self.library,
            state: Cow::Borrowed(&self.store),
            refs: Cow::Borrowed(&self.refs),
            functions: self.functions,
        }
    }

    pub fn tree(&self) -> Option<Element> {
        self.env().eval_root(&self.result).0
    }

    pub fn get(&self, name: &str) -> Value {
        lookup(&self.store, name)
    }

    /// Writes a store key (a `$binding` target or a page-level field) and re-runs affected queries.
    pub fn set(&mut self, name: &str, value: Value, tools: &mut dyn ToolProvider) {
        upsert(&mut self.store, name, value);
        self.settle(tools);
    }

    /// Writes an unbound input's value as `{value, componentType}`, under its form when it has one.
    pub fn set_field(
        &mut self,
        form: Option<&str>,
        component_type: &str,
        name: &str,
        value: Value,
        tools: &mut dyn ToolProvider,
    ) {
        let wrapped = Value::Obj(vec![
            ("value".to_string(), value),
            ("componentType".to_string(), Value::Str(component_type.to_string())),
        ]);
        match form {
            None => upsert(&mut self.store, name, wrapped),
            Some(form) => {
                let mut fields = match self.get(form) {
                    Value::Obj(fields) => fields,
                    _ => Vec::new(),
                };
                upsert(&mut fields, name, wrapped);
                upsert(&mut self.store, form, Value::Obj(fields));
            }
        }
        self.settle(tools);
    }

    /// Runs a component's action prop: a plan step by step, or (for `null`) a plain
    /// `continue_conversation` carrying `message`. A failed mutation stops the plan.
    pub fn trigger(
        &mut self,
        message: &str,
        form: Option<&str>,
        action: &Value,
        tools: &mut dyn ToolProvider,
    ) -> Vec<ActionEvent> {
        let steps = match action {
            Value::Plan(plan) => plan.steps.clone(),
            Value::Null => {
                return vec![self.event("continue_conversation", Value::Obj(Vec::new()), message, form)];
            }
            other => panic!("action prop is not an action plan: {other:?}"),
        };
        let mut events = Vec::new();
        for step in &steps {
            match step {
                ActionStep::ToAssistant { message, context } => {
                    let params = context.iter().map(|c| ("context".to_string(), c.clone())).collect();
                    events.push(self.event("continue_conversation", Value::Obj(params), message, form));
                }
                ActionStep::OpenUrl { url } => {
                    let params = vec![("url".to_string(), Value::Str(url.clone()))];
                    events.push(self.event("open_url", Value::Obj(params), "", form));
                }
                ActionStep::Custom { name, params } => {
                    events.push(self.event(name, Value::Obj(params.clone()), "", form))
                }
                ActionStep::Set { target, value } => {
                    let v = self.env().eval(value);
                    upsert(&mut self.store, target, v);
                }
                ActionStep::Reset { targets } => {
                    for t in targets {
                        upsert(&mut self.store, t, lookup(&self.result.state, t));
                    }
                }
                ActionStep::Run { statement_id, kind: RefKind::Query } => {
                    let i = self.result.queries.iter().position(|q| q.id == *statement_id);
                    self.fetched[i.unwrap_or_else(|| panic!("Run({statement_id}): no such query"))] = None;
                }
                ActionStep::Run { statement_id, kind: RefKind::Mutation } => {
                    if !self.mutate(statement_id, tools) {
                        break;
                    }
                }
            }
        }
        self.settle(tools);
        events
    }

    fn mutate(&mut self, id: &str, tools: &mut dyn ToolProvider) -> bool {
        let stmt =
            self.result.mutations.iter().find(|m| m.id == id).unwrap_or_else(|| panic!("Run({id}): no such mutation"));
        let args = self.tool_args(stmt);
        let tool = stmt.tool().to_string();
        let (ok, status) = match tools.call(&tool, &args) {
            Some(data) => (true, mutation_status("success", data, Value::Null)),
            None => (false, mutation_status("error", Value::Null, Value::Str(format!("tool not found: {tool}")))),
        };
        upsert(&mut self.refs, id, status);
        ok
    }

    fn tool_args(&self, stmt: &ToolStatement) -> Value {
        stmt.tool_args().map_or(Value::Obj(Vec::new()), |a| self.env().eval(a))
    }

    /// Re-runs every query whose arguments changed since it last ran, until none do.
    fn settle(&mut self, tools: &mut dyn ToolProvider) {
        for _ in 0..SETTLE_ROUNDS {
            let stale: Vec<(usize, Value)> = (0..self.result.queries.len())
                .map(|i| (i, self.tool_args(&self.result.queries[i])))
                .filter(|(i, args)| self.fetched[*i].as_ref() != Some(args))
                .collect();
            if stale.is_empty() {
                return;
            }
            for (i, args) in stale {
                let q = &self.result.queries[i];
                if let Some(data) = tools.call(q.tool(), &args) {
                    upsert(&mut self.refs, &q.id, data);
                }
                self.fetched[i] = Some(args);
            }
        }
        panic!("queries did not settle after {SETTLE_ROUNDS} rounds: their arguments keep changing");
    }

    /// `{form: fields}` for a form, the whole store otherwise.
    fn form_state(&self, form: Option<&str>) -> Value {
        match form.map(|f| (f, self.get(f))) {
            Some((f, fields @ Value::Obj(_))) => Value::Obj(vec![(f.to_string(), fields)]),
            _ => Value::Obj(self.store.clone()),
        }
    }

    fn event(&self, kind: &str, params: Value, message: &str, form: Option<&str>) -> ActionEvent {
        ActionEvent {
            kind: kind.to_string(),
            params,
            message: message.to_string(),
            form_state: self.form_state(form),
            form_name: form.map(str::to_string),
        }
    }
}
