//! Runs the OpenUI Lang 1.0 spec fixtures (`OPENUI_FIXTURES`, default: the sibling
//! `openui/spec/fixtures/1.0` checkout) the way the reference harness does, prints a per-case
//! table, and fails only when a case listed in `EXPECTED_PASS` stops passing.

use openui_lang::eval::{Env, HostFn};
use openui_lang::library::Library;
use openui_lang::merge::merge_statements;
use openui_lang::serialize::json_to_openui;
use openui_lang::validate::{parse_structured_rules, validate};
use openui_lang::parser::{parse, Issue, ParseResult, StreamParser};
use openui_lang::value::{ActionStep, Element, Value};
use serde_json::{json, Map, Value as Json};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

/// Cases that must pass; grow this as the implementation catches up.
const EXPECTED_PASS: &[&str] = &[
    "actions/001-several-actions",
    "actions/002-one-action",
    "actions/003-event-context-any-value",
    "actions/004-event-form-state-per-action",
    "actions/006-query-rerun-on-state",
    "actions/007-mutation-run",
    "actions/008-tool-not-found-stops-plan",
    "actions/009-custom-action",
    "actions/010-one-action-by-reference",
    "actions/011-action-list-is-data",
    "editing/001-replace-and-add",
    "editing/002-delete-and-gc",
    "editing/003-state-delete",
    "editing/005-fenced-patch",
    "editing/006-no-root-statement-no-gc",
    "entry/001-root-statement",
    "entry/002-first-calls-root-component",
    "entry/003-root-component-later",
    "entry/004-root-not-a-component",
    "entry/005-first-is-state-declaration",
    "entry/006-ternary-root-multiline",
    "entry/007-no-root-component-call",
    "errors/001-unknown-component-dropped",
    "errors/002-unknown-function-null",
    "errors/003-no-root-unresolved-root",
    "errors/005-shape-missing-required-metric",
    "errors/006-null-required-dropped",
    "errors/007-type-mismatch-enum",
    "errors/008-type-mismatch-bare-list",
    "errors/009-excess-args-dropped",
    "errors/010-inline-reserved-array",
    "errors/012-validate-array-elements",
    "errors/013-validate-component-slot-data",
    "errors/014-function-literal-args",
    "evaluation/001-kind-classify",
    "evaluation/003-ref-cycle",
    "evaluation/004-duplicate-later-wins",
    "evaluation/005-op-coerce-values",
    "evaluation/006-member-pluck-and-null",
    "evaluation/008-builtin-sort-locale",
    "evaluation/010-function-registered",
    "evaluation/011-function-null-required-arg",
    "evaluation/012-kind-query-dollar-name",
    "grammar/003-fence-multiple-joined",
    "grammar/004-comment-strip",
    "grammar/005-lex-escapes",
    "grammar/006-lex-minus-and-skip",
    "grammar/008-expr-precedence-and-keys",
    "grammar/009-member-digits-field",
    "grammar/010-roundtrip-tree",
    "state/001-store-auto-declare",
    "state/002-binding-two-way",
    "state/003-form-scope",
    "state/004-form-page-level",
    "state/005-validation-rules",
    "streaming/001-worked-example",
    "streaming/003-multiline-ternary-across-chunks",
    "streaming/005-fence-arrives-late",
    "streaming/006-truncated-string-escape",
];

fn fixtures_root() -> PathBuf {
    match std::env::var_os("OPENUI_FIXTURES") {
        Some(p) => PathBuf::from(p),
        None => Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../openui/spec/fixtures/1.0"),
    }
}

fn upper(args: &Value) -> Value {
    let text = match args.get("text") {
        None | Some(Value::Null) => String::new(),
        Some(v) => v.to_js_string(),
    };
    Value::Str(text.to_uppercase())
}

const FUNCTIONS: &[(&str, HostFn)] = &[("Upper", upper)];

struct Harness {
    library: Library,
    /// Declared parameter order of each library action, for summarizing custom steps.
    action_params: Vec<(String, Vec<String>)>,
}

impl Harness {
    fn summarize_step(&self, env: &Env, step: &ActionStep) -> Json {
        let (action, args): (&str, Vec<Json>) = match step {
            ActionStep::ToAssistant { message, context } => {
                let mut args = vec![json!(message)];
                if let Some(c) = context {
                    args.push(self.summarize(env, c));
                }
                ("ToAssistant", args)
            }
            ActionStep::OpenUrl { url } => ("OpenUrl", vec![json!(url)]),
            ActionStep::Set { target, value } => ("Set", vec![json!(target), self.summarize(env, &env.eval(value))]),
            ActionStep::Reset { targets } => ("Reset", targets.iter().map(|t| json!(t)).collect()),
            ActionStep::Run { statement_id, .. } => ("Run", vec![json!(statement_id)]),
            ActionStep::Custom { name, params } => {
                let keys: Vec<&str> = match self.action_params.iter().find(|(n, _)| n == name) {
                    Some((_, keys)) => keys.iter().map(String::as_str).collect(),
                    None => params.iter().map(|(k, _)| k.as_str()).collect(),
                };
                let args = keys
                    .iter()
                    .map(|k| params.iter().find(|(p, _)| p == k).map_or(Json::Null, |(_, v)| self.summarize(env, v)))
                    .collect();
                (name.as_str(), args)
            }
        };
        json!({ "action": action, "args": args })
    }

    fn summarize_element(&self, env: &Env, el: &Element) -> Json {
        let mut props = Map::new();
        for (k, v) in &el.props {
            let s = self.summarize(env, v);
            if !s.is_null() {
                props.insert(k.clone(), s);
            }
        }
        json!({ "type": el.type_name, "props": props })
    }

    fn summarize(&self, env: &Env, v: &Value) -> Json {
        match v {
            Value::Element(el) => self.summarize_element(env, el),
            Value::Plan(plan) => json!({ "actions": plan.steps.iter().map(|s| self.summarize_step(env, s)).collect::<Vec<_>>() }),
            Value::Binding(b) => json!({ "$binding": b.target }),
            Value::Arr(items) => Json::Array(items.iter().map(|i| self.summarize(env, i)).collect()),
            Value::Obj(entries) => Json::Object(entries.iter().map(|(k, v)| (k.clone(), self.summarize(env, v))).collect()),
            Value::Deferred(e) => panic!("unevaluated expression in output: {e:?}"),
            other => other.to_json(),
        }
    }

    fn actual(&self, result: &ParseResult) -> Map<String, Json> {
        let env = Env::initial(result, &self.library, FUNCTIONS);
        let (tree, runtime) = env.eval_root(result);
        let issues: Vec<&Issue> = result.errors.iter().chain(&runtime).collect();
        let error_objects: Vec<Json> = issues
            .iter()
            .map(|i| {
                let mut o = json!({ "source": i.source.as_str(), "code": i.code.as_str(), "statementId": i.statement_id, "component": i.component });
                if !i.path.is_empty() {
                    o["path"] = json!(i.path);
                }
                o
            })
            .collect();
        let errors = issues.iter().map(|i| json!({ "code": i.code.as_str(), "statementId": i.statement_id })).collect();
        let state = result.state.iter().map(|(k, v)| (k.clone(), v.to_json())).collect();
        let mut out = Map::new();
        out.insert("root".into(), tree.map_or(Json::Null, |t| self.summarize_element(&env, &t)));
        out.insert("errors".into(), Json::Array(errors));
        out.insert("errorObjects".into(), Json::Array(error_objects));
        out.insert("unresolved".into(), json!(result.unresolved));
        out.insert("orphans".into(), json!(result.orphaned));
        out.insert("incomplete".into(), json!(result.incomplete));
        out.insert("state".into(), Json::Object(state));
        out
    }

    fn check(&self, expected: &Map<String, Json>, result: &ParseResult, statements: Option<Vec<String>>) -> Vec<String> {
        let mut actual = self.actual(result);
        actual.insert("statements".into(), json!(statements));
        let mut diffs = Vec::new();
        for key in ["root", "errors", "unresolved", "orphans", "incomplete", "state", "errorObjects", "statements"] {
            let optional = matches!(key, "state" | "errorObjects" | "statements");
            if optional && !expected.contains_key(key) {
                continue;
            }
            let want = expected.get(key).unwrap_or(&Json::Null);
            let got = &actual[key];
            let ok = match key {
                "errors" => want.as_array().map(Vec::len) == got.as_array().map(Vec::len) && claims(want, got),
                "errorObjects" => claims(want, got),
                "unresolved" | "orphans" => as_set(want) == as_set(got),
                _ => want == got,
            };
            if !ok {
                diffs.push(format!("{key}: expected {want}, got {got}"));
            }
        }
        diffs
    }

    fn run(&self, dir: &Path) -> Vec<String> {
        if dir.join("validation.json").exists() {
            return run_validation(dir);
        }
        let expected = read_json(&dir.join("expected.json")).as_object().cloned().expect("expected.json is an object");
        let chunks = dir.join("chunks.json");
        if chunks.exists() {
            let chunks: Vec<String> = read_json(&chunks).as_array().expect("chunks.json is a list").iter().map(|c| c.as_str().expect("chunk").to_string()).collect();
            let mut parser = StreamParser::new(&self.library);
            for (i, c) in chunks.iter().enumerate() {
                parser.push(c, i + 1 == chunks.len());
            }
            let streamed = self.check(&expected, &parser.result(true), None).into_iter().map(|d| format!("streamed {d}"));
            let batch = self.check(&expected, &parse(&chunks.concat(), &self.library), None).into_iter().map(|d| format!("batch {d}"));
            return streamed.chain(batch).collect();
        }
        let input = fs::read_to_string(dir.join("input.oui")).expect("input.oui");
        let patch = dir.join("patch.oui");
        if patch.exists() {
            let merged = merge_statements(&input, &fs::read_to_string(patch).expect("patch.oui"), "root");
            return self.check(&expected, &parse(&merged, &self.library), Some(statement_ids(&merged)));
        }
        let result = parse(&input, &self.library);
        let mut diffs = self.check(&expected, &result, None);
        if dir.to_string_lossy().contains("-roundtrip-") {
            diffs.extend(self.roundtrip(&expected, &result));
        }
        diffs
    }

    /// Serializes the rendered tree back to source and checks it renders the same again.
    fn roundtrip(&self, expected: &Map<String, Json>, result: &ParseResult) -> Option<String> {
        let env = Env::initial(result, &self.library, FUNCTIONS);
        let tree = env.eval_root(result).0?;
        let text = json_to_openui(&tree, &self.library, &[]);
        let again = self.actual(&parse(&text, &self.library))["root"].clone();
        (Some(&again) != expected.get("root")).then(|| format!("roundtrip: {text:?} renders {again}"))
    }
}

/// Statement names in a merged program, one statement per line as `mergeStatements` emits them.
fn statement_ids(program: &str) -> Vec<String> {
    program
        .lines()
        .filter_map(|l| {
            let (lhs, rhs) = l.split_once('=')?;
            let name = lhs.trim_end();
            let ident = name.strip_prefix('$').unwrap_or(name);
            let valid = !ident.is_empty() && ident.chars().all(|c| c.is_alphanumeric() || c == '_') && name == lhs.trim();
            (valid && !rhs.starts_with('=')).then(|| name.to_string())
        })
        .collect()
}

fn run_validation(dir: &Path) -> Vec<String> {
    let spec = read_json(&dir.join("validation.json"));
    let cases = spec["cases"].as_array().expect("validation.json cases");
    cases
        .iter()
        .enumerate()
        .filter_map(|(i, case)| {
            let rules = parse_structured_rules(&Value::from_json(&case["rules"])).unwrap_or_else(|e| panic!("case {i}: {e}"));
            let error = validate(&Value::from_json(&case["value"]), &rules);
            (error.is_none() != case["valid"].as_bool().expect("valid flag"))
                .then(|| format!("case {i} {} {}: got {error:?}", case["rules"], case["value"]))
        })
        .collect()
}

fn read_json(path: &Path) -> Json {
    let text = fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn as_set(v: &Json) -> BTreeSet<String> {
    v.as_array().into_iter().flatten().map(Json::to_string).collect()
}

/// Every expected object matches a distinct actual one on the keys it lists (missing = null).
fn claims(want: &Json, got: &Json) -> bool {
    let mut pool: Vec<&Json> = got.as_array().into_iter().flatten().collect();
    let mut wants: Vec<&Json> = want.as_array().into_iter().flatten().collect();
    wants.sort_by_key(|w| std::cmp::Reverse(w.as_object().map_or(0, Map::len)));
    wants.iter().all(|w| {
        let fields = w.as_object().into_iter().flatten();
        let fields: Vec<_> = fields.collect();
        let hit = pool
            .iter()
            .position(|a| fields.iter().all(|(k, v)| a.get(k.as_str()).unwrap_or(&Json::Null) == *v));
        hit.map(|i| pool.remove(i)).is_some()
    })
}

fn dirs(path: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = fs::read_dir(path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .map(|e| e.expect("dir entry").path())
        .filter(|p| p.is_dir())
        .collect();
    out.sort();
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Outcome {
    Pass,
    Fail,
}

#[test]
fn conformance() {
    let root = fixtures_root();
    if !root.exists() {
        assert!(EXPECTED_PASS.is_empty(), "fixtures missing at {} but EXPECTED_PASS is not empty", root.display());
        eprintln!("conformance: fixtures not found at {}, skipping", root.display());
        return;
    }
    let spec: Json = read_json(&root.join("library.json"));
    let library = Library::from_json(&spec).expect("library.json");
    let action_params = spec["schema"]["actions"]
        .as_object()
        .into_iter()
        .flatten()
        .map(|(name, a)| (name.clone(), a["params"]["properties"].as_object().map_or(Vec::new(), |p| p.keys().cloned().collect())))
        .collect();
    let harness = Harness { library, action_params };

    let mut rows: Vec<(String, Outcome, Vec<String>)> = Vec::new();
    for area in dirs(&root) {
        for dir in dirs(&area) {
            let id = format!("{}/{}", area.file_name().unwrap().to_string_lossy(), dir.file_name().unwrap().to_string_lossy());
            let caught = std::panic::catch_unwind(|| harness.run(&dir));
            let diffs = caught.unwrap_or_else(|p| {
                let msg = p.downcast_ref::<String>().cloned().or_else(|| p.downcast_ref::<&str>().map(|s| s.to_string()));
                vec![format!("panic: {}", msg.unwrap_or_default())]
            });
            let outcome = if diffs.is_empty() { Outcome::Pass } else { Outcome::Fail };
            rows.push((id, outcome, diffs));
        }
    }

    let mut areas: Vec<(String, [usize; 2])> = Vec::new();
    for (id, outcome, diffs) in &rows {
        let area = id.split('/').next().unwrap().to_string();
        if areas.last().is_none_or(|(a, _)| *a != area) {
            areas.push((area, [0; 2]));
        }
        let counts = &mut areas.last_mut().unwrap().1;
        match outcome {
            Outcome::Pass => counts[0] += 1,
            Outcome::Fail => counts[1] += 1,
        }
        match outcome {
            Outcome::Pass => println!("PASS {id}"),
            Outcome::Fail => {
                println!("FAIL {id}");
                for d in diffs {
                    println!("     {}", d.chars().take(400).collect::<String>());
                }
            }
        }
    }
    let total = rows.len();
    let passed = rows.iter().filter(|r| r.1 == Outcome::Pass).count();
    println!("\narea        pass fail");
    for (area, [p, f]) in &areas {
        println!("{area:<11} {p:>4} {f:>4}");
    }
    println!("conformance: {passed}/{total} pass");

    let regressions: Vec<&str> = EXPECTED_PASS
        .iter()
        .copied()
        .filter(|id| !rows.iter().any(|(r, o, _)| r == id && *o == Outcome::Pass))
        .collect();
    assert!(regressions.is_empty(), "expected-pass cases failing: {regressions:?}");
}
