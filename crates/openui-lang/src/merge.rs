//! Editing: merge a patch program into an existing one (`mergeStatements`).

use crate::ast::Expr;
use crate::parser::statements;
use crate::preprocess::strip_fences;
use std::collections::{HashMap, HashSet};

struct Stmt {
    id: String,
    ast: Expr,
    raw: String,
}

fn parse_statements(input: &str) -> Vec<Stmt> {
    statements(input)
        .into_iter()
        .map(|(span, s)| Stmt { raw: input[span].trim_end().to_string(), id: s.id, ast: s.expr })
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

    // Deleted statements leave a `None` so the index stays valid; order is first definition.
    let mut merged: Vec<Option<Stmt>> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for stmt in base.into_iter().chain(patch) {
        let slot = index.get(&stmt.id).copied().filter(|&i| merged[i].is_some());
        match (slot, &stmt.ast) {
            (Some(i), Expr::Null) => merged[i] = None,
            (None, Expr::Null) => {}
            (Some(i), _) => merged[i] = Some(stmt),
            (None, _) => {
                index.insert(stmt.id.clone(), merged.len());
                merged.push(Some(stmt));
            }
        }
    }
    let live = |id: &str| index.get(id).and_then(|&i| merged[i].as_ref());

    let mut keep: Option<HashSet<String>> = None;
    if live(root_id).is_some() {
        let mut reachable: HashSet<String> = HashSet::from([root_id.to_string()]);
        let mut queue = vec![root_id.to_string()];
        while let Some(id) = queue.pop() {
            let Some(stmt) = live(&id) else { continue };
            for r in refs(&stmt.ast) {
                if live(&r).is_some() && reachable.insert(r.clone()) {
                    queue.push(r);
                }
            }
        }
        keep = Some(reachable);
    }
    merged
        .iter()
        .flatten()
        .filter(|s| keep.as_ref().is_none_or(|k| s.id.starts_with('$') || k.contains(&s.id)))
        .map(|s| s.raw.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}
