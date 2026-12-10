# openui-lang API

OpenUI Lang 1.0 in Rust: parse (batch or streaming), evaluate, edit, serialize, validate,
and run interactions headlessly. Conformance: `cargo test -p openui-lang --test conformance`
(fixtures from `OPENUI_FIXTURES`, default `../openui/spec/fixtures/1.0`).

## Modules

| Item | Purpose |
|---|---|
| `library::Library::from_json(&json)` | Component, function and action signatures from a `library.json`. |
| `parser::parse(text, &library) -> ParseResult` | Whole-text parse. `ParseResult` has `root`, `root_expression`, `state`, `queries`, `mutations`, `errors`, `unresolved`, `orphaned`, `incomplete`, `statement_count` (statements parsed, redefinitions included). |
| `parser::StreamParser` | `new(&library)`, `push(chunk, complete)`, `set(full_text, complete)`, `result(complete)`. Each call re-reads the whole buffer for code fences and comments, but statements behind the last two are lexed, parsed and materialized once; only the open tail is redone per chunk. A redefinition of a settled statement drops the materialized cache. |
| `eval::Env` | `Env::initial(&result, &library, functions)`, then `eval_root(&result)` renders the tree (`value::Element`). `functions` are host implementations of library functions (`HostFn = fn(&Value) -> Value`). |
| `runtime::Runtime` | Headless runtime: `mount(result, &library, functions, &mut tools)`, `tree()`, `get(name)`, `set(name, value, tools)`, `set_field(form, componentType, name, value, tools)`, `trigger(message, form, &action, tools) -> Vec<ActionEvent>` (`message` is the button label sent for a `null` action). Queries re-run when their arguments change; a failed mutation stops the plan. |
| `@Filter(array, field, operator, value)` | `operator` is one of `==`, `!=`, `>`, `<`, `>=`, `<=`, `contains`. A literal unknown operator is a parse issue (`type-mismatch` at `/operator`); a computed one filters everything out. |
| `runtime::ToolProvider` | Host trait: `call(tool, &args) -> Option<Value>` (`None` = no such tool). |
| `merge::merge_statements(base, patch, root_id)` | Applies an edit patch: replace or append by id, `x = null` deletes, unreachable statements are dropped. |
| `serialize::json_to_openui(&root, &library, &state)` | A rendered tree back to source. `serialize_expr` for single expressions. |
| `validate::parse_structured_rules(&rules)` / `validate(&value, &rules)` | Form-field rules (`required`, `email`, `url`, `numeric`, `min`, `max`, `minLength`, `maxLength`, `pattern`). Returns the first error message. Patterns that the `regex` crate cannot reproduce exactly (lookaround, backreferences, `[]`) are rejected. |

## Streaming

```rust
use openui_lang::{eval::Env, library::Library, parser::StreamParser};

let library = Library::from_json(&serde_json::from_str(LIBRARY_JSON)?)?;
let mut parser = StreamParser::new(&library);
for (i, chunk) in chunks.iter().enumerate() {
    let last = i + 1 == chunks.len();
    let result = parser.push(chunk, last);
    // Render every chunk: incomplete input is auto-closed, so the tree grows as text arrives.
    let (tree, issues) = Env::initial(&result, &library, &[]).eval_root(&result);
    draw(tree, issues, result.incomplete);
}
```

## Interactions

```rust
use openui_lang::{parser::parse, runtime::{Runtime, ToolProvider}, value::Value};

let mut rt = Runtime::mount(parse(program, &library), &library, &[], &mut tools);
// A button with `label` and `action` props, inside form `form` (or None):
let events = rt.trigger(&label, form, &action, &mut tools);
// A text input bound to `$query`:
rt.set("$query", Value::Str("late".into()), &mut tools);
let tree = rt.tree(); // re-render after each change
```
