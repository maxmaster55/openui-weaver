//! Editing: merge a patch program into an existing one (`mergeStatements`).

use crate::ast::Expr;
use crate::expr::parse_expression;
use crate::lexer::tokenize_spanned;
use crate::preprocess::strip_fences;
use crate::statements::split;
use std::collections::HashSet;

struct Stmt {
    id: String,
    ast: Expr,
    raw: String,
}

fn parse_statements(input: &str) -> Vec<Stmt> {
    split(&tokenize_spanned(input))
        .into_iter()
        .map(|s| Stmt { ast: parse_expression(&s.tokens), raw: input[s.start..s.end].trim_end().to_string(), id: s.id })
        .collect()
}

fn refs(ast: &Expr) -> Vec<String> {
    let mut out = Vec::new();
    ast.walk(&mut |e| match e {
        Expr::Ref(n) | Expr::RuntimeRef { name: n, .. } => out.push(n.clone()),
        _ => {}
    });
    out
}

/// Applies `patch` to `existing`: patch statements replace same-named ones (new names append),
/// `name = null` deletes, then statements unreachable from `root_id` are dropped. `$state`
/// statements survive the sweep because they are bound at runtime, not referenced by name.
/// Without a `root_id` statement nothing is swept.
pub fn merge_statements(existing: &str, patch: &str, root_id: &str) -> String {
    let base = parse_statements(existing);
    let patch = parse_statements(&strip_fences(patch));
    if base.is_empty() {
        return patch.iter().map(|s| s.raw.as_str()).collect::<Vec<_>>().join("\n");
    }
    if patch.is_empty() {
        return existing.to_string();
    }

    let mut merged: Vec<Stmt> = Vec::new();
    for stmt in base.into_iter().chain(patch) {
        let pos = merged.iter().position(|m| m.id == stmt.id);
        match (pos, &stmt.ast) {
            (Some(i), Expr::Null) => {
                merged.remove(i);
            }
            (None, Expr::Null) => {}
            (Some(i), _) => merged[i] = stmt,
            (None, _) => merged.push(stmt),
        }
    }

    if merged.iter().any(|s| s.id == root_id) {
        let mut reachable: HashSet<String> = HashSet::from([root_id.to_string()]);
        let mut queue = vec![root_id.to_string()];
        while let Some(id) = queue.pop() {
            let Some(stmt) = merged.iter().find(|s| s.id == id) else { continue };
            for r in refs(&stmt.ast) {
                if merged.iter().any(|s| s.id == r) && reachable.insert(r.clone()) {
                    queue.push(r);
                }
            }
        }
        merged.retain(|s| s.id.starts_with('$') || reachable.contains(&s.id));
    }
    merged.iter().map(|s| s.raw.as_str()).collect::<Vec<_>>().join("\n")
}
