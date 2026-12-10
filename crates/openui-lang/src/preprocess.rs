//! Text cleanup before tokenizing (language.md §1.2): pull the program out of markdown fences
//! and drop `//` and `#` line comments that sit outside strings.

use crate::statements::Lex;
use std::borrow::Cow;

/// Mirrors the reference `STATEMENT_START`: `^\s*\$?[A-Za-z_]\w*\s*=(?!=)`.
pub(crate) fn starts_statement(line: &str) -> bool {
    let s = line.trim_start();
    let s = s.strip_prefix('$').unwrap_or(s);
    let b = s.as_bytes();
    if b.is_empty() || !(b[0].is_ascii_alphabetic() || b[0] == b'_') {
        return false;
    }
    let mut i = 1;
    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
        i += 1;
    }
    let rest = s[i..].trim_start();
    rest.starts_with('=') && !rest.starts_with("==")
}

/// A fence line: optional indent, ```, an optional tag, then the rest of the line.
struct Fence<'a> {
    tag: &'a str,
    rest: &'a str,
}

fn fence_line(line: &str) -> Option<Fence<'_>> {
    let line = line.strip_suffix('\r').unwrap_or(line);
    let body = line.trim_start_matches([' ', '\t']).strip_prefix("```")?;
    let body = body.trim_start_matches([' ', '\t']);
    let tag_len = body
        .bytes()
        .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'.' | b'+' | b'-'))
        .count();
    let (tag, rest) = body.split_at(tag_len);
    Some(Fence {
        tag,
        rest: rest.trim_matches([' ', '\t']),
    })
}

/// Code written on a fence opener's line (```` ```openui root = … ````), if any.
fn opener_code(tag: &str, rest: &str) -> Option<String> {
    if starts_statement(rest) {
        return Some(rest.to_string());
    }
    if !tag.is_empty() && rest.starts_with('=') && !rest.starts_with("==") {
        return Some(format!("{tag} {rest}"));
    }
    None
}

/// Where a line scan stands: the string state and the bracket depth.
#[derive(Clone, Copy)]
struct LineScan {
    lex: Lex,
    depth: usize,
}

impl LineScan {
    fn new() -> LineScan {
        LineScan {
            lex: Lex::Code,
            depth: 0,
        }
    }

    fn in_string(&self) -> bool {
        self.lex != Lex::Code
    }

    fn scan(&mut self, line: &str) {
        for &c in line.as_bytes() {
            let was_code = self.lex == Lex::Code;
            self.lex = self.lex.step(c);
            if was_code {
                match c {
                    b'(' | b'[' | b'{' => self.depth += 1,
                    b')' | b']' | b'}' => self.depth = self.depth.saturating_sub(1),
                    _ => {}
                }
            }
        }
    }
}

fn starts_program(block: &str) -> bool {
    let first_code = block.split('\n').find(|line| {
        let t = line.trim_start();
        !(t.is_empty() || t.starts_with("//") || t.starts_with('#'))
    });
    first_code.is_some_and(starts_statement)
}

/// What the fence walker is inside of.
enum FenceState {
    Prose,
    Code(Vec<String>),
    /// An ```` ```openui-js ```` block: helper code the program never contains.
    Script,
}

pub(crate) fn strip_fences(input: &str) -> Cow<'_, str> {
    if !input.contains("```") {
        return Cow::Borrowed(input);
    }
    let mut blocks: Vec<String> = Vec::new();
    let mut outside: Vec<&str> = Vec::new();
    let mut state = FenceState::Prose;
    let mut scan = LineScan::new();
    for line in input.split('\n') {
        let fence = if scan.in_string() { None } else { fence_line(line) };
        let Some(fence) = fence else {
            match &mut state {
                FenceState::Script => continue,
                FenceState::Code(body) => {
                    body.push(line.to_string());
                    scan.scan(line);
                }
                FenceState::Prose => {
                    outside.push(line);
                    // Prose is only scanned inside a statement, so a stray quote like `5"` is harmless.
                    if scan.in_string() || scan.depth > 0 || starts_statement(line) {
                        scan.scan(line);
                    }
                }
            }
            continue;
        };
        scan.depth = 0;
        match std::mem::replace(&mut state, FenceState::Prose) {
            FenceState::Code(body) => blocks.push(body.join("\n")),
            FenceState::Script => {}
            FenceState::Prose => {
                if fence.rest.contains("```") {
                    continue;
                }
                state = if fence.tag.eq_ignore_ascii_case("openui-js") {
                    FenceState::Script
                } else {
                    FenceState::Code(opener_code(fence.tag, fence.rest).into_iter().collect())
                };
            }
        }
    }
    if let FenceState::Code(body) = state {
        blocks.push(body.join("\n"));
    }
    if blocks.iter().any(|b| starts_program(b)) {
        return Cow::Owned(blocks.join("\n"));
    }
    let unfenced = outside.iter().any(|l| starts_statement(l));
    Cow::Owned(if unfenced || blocks.iter().all(|b| b.trim().is_empty()) {
        outside.join("\n")
    } else {
        blocks.join("\n")
    })
}

/// Drops `//` and `#` comments outside strings. String state carries across lines.
pub(crate) fn strip_comments(input: &str) -> Cow<'_, str> {
    let mut lex = Lex::Code;
    let mut out: Option<String> = None;
    let mut line_start = 0;
    for line in input.split('\n') {
        let b = line.as_bytes();
        let mut cut = None;
        for (i, &c) in b.iter().enumerate() {
            let was_code = lex == Lex::Code;
            lex = lex.step(c);
            if was_code && (c == b'#' || (c == b'/' && b.get(i + 1) == Some(&b'/'))) {
                lex = Lex::Code;
                cut = Some(i);
                break;
            }
        }
        if let Some(at) = cut {
            let text = out.get_or_insert_with(|| input[..line_start].to_string());
            text.push_str(line[..at].trim_end());
        } else if let Some(text) = &mut out {
            text.push_str(line);
        }
        line_start += line.len() + 1;
        if let Some(text) = &mut out {
            if line_start <= input.len() {
                text.push('\n');
            }
        }
    }
    out.map_or(Cow::Borrowed(input), Cow::Owned)
}

pub(crate) fn preprocess(input: &str) -> String {
    strip_comments(&strip_fences(input.trim())).trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statement_start() {
        assert!(starts_statement("  $x = 1"));
        assert!(starts_statement("root=Stack()"));
        assert!(!starts_statement("a == b"));
        assert!(!starts_statement("Here you go:"));
    }

    #[test]
    fn joins_fences_and_keeps_unclosed_one() {
        let src = "First:\n```openui\nroot = Stack([a])\na = Text(\"x\")\n```\nmore\n```openui\nb = Text(\"B\")\n";
        assert_eq!(
            strip_fences(src),
            "root = Stack([a])\na = Text(\"x\")\nb = Text(\"B\")\n"
        );
    }

    #[test]
    fn closing_fence_ends_block_after_quote_in_single_quoted_string() {
        let reply = "Here:\n```openui\nroot = Stack([a])\na = Text('say \"hi')\n```\nThat is your card.\nb = 1";
        assert_eq!(strip_fences(reply), "root = Stack([a])\na = Text('say \"hi')");
        let swapped = "Here:\n```openui\nroot = Stack([a])\na = Text(\"say 'hi\")\n```\nThat is your card.\nb = 1";
        assert_eq!(strip_fences(swapped), "root = Stack([a])\na = Text(\"say 'hi\")");
    }

    #[test]
    fn comments_outside_strings_only() {
        let src = "a = 1 // c\nt = Text(\"a // b\") # d\nu = 'x # y'";
        assert_eq!(strip_comments(src), "a = 1\nt = Text(\"a // b\")\nu = 'x # y'");
    }
}
