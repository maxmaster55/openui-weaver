//! Statement boundaries (language.md §1.4): a statement ends at a newline outside brackets,
//! strings and an open ternary.

use crate::lexer::Tok;
use std::ops::Range;

/// Where a byte scanner stands relative to string literals. The crate's one string state machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lex {
    Code,
    Str {
        quote: u8,
    },
    /// Just after a backslash inside a string.
    Escape {
        quote: u8,
    },
}

impl Lex {
    /// The next state after byte `c`. Pure, so the stream can resume from any saved state.
    pub(crate) fn step(self, c: u8) -> Lex {
        match self {
            Lex::Escape { quote } => Lex::Str { quote },
            Lex::Str { quote } if c == b'\\' => Lex::Escape { quote },
            Lex::Str { quote } if c == quote => Lex::Code,
            Lex::Str { .. } => self,
            Lex::Code if c == b'"' || c == b'\'' => Lex::Str { quote: c },
            Lex::Code => Lex::Code,
        }
    }
}

/// Closes an unfinished string and open brackets so a partial statement parses.
/// Returns the closed text and whether anything had to be closed.
pub(crate) fn auto_close(input: &str) -> (String, bool) {
    let mut lex = Lex::Code;
    let mut stack: Vec<u8> = Vec::new();
    for &c in input.as_bytes() {
        let was_code = lex == Lex::Code;
        lex = lex.step(c);
        if !was_code {
            continue;
        }
        match c {
            b'(' | b'[' | b'{' => stack.push(c),
            b')' | b']' | b'}' => {
                let opener = match c {
                    b')' => b'(',
                    b']' => b'[',
                    _ => b'{',
                };
                if stack.last() == Some(&opener) {
                    stack.pop();
                }
            }
            _ => {}
        }
    }
    let mut out = input.to_string();
    match lex {
        Lex::Code if stack.is_empty() => return (out, false),
        Lex::Code => {}
        Lex::Str { quote } => out.push(quote as char),
        Lex::Escape { quote } => {
            out.push('\\');
            out.push(quote as char);
        }
    }
    for &open in stack.iter().rev() {
        out.push(match open {
            b'(' => ')',
            b'[' => ']',
            _ => '}',
        });
    }
    (out, true)
}

/// The name on a statement's left side and its kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lhs {
    /// `name = …` or `Name = …`.
    Name,
    /// `$name = …`.
    State,
}

#[derive(Debug, Clone)]
pub(crate) struct RawStmt {
    pub id: String,
    pub lhs: Lhs,
    /// The expression's tokens, newlines dropped.
    pub tokens: Vec<Tok>,
    /// Source span: from the name to the newline (or end) that closes the statement.
    pub span: Range<usize>,
}

/// Splits tokens into `name = expression` statements. Lines that do not start that way are
/// skipped (language.md §1.4: prose between statements is ignored). Consumes the tokens so each
/// one moves into its statement.
pub(crate) fn split(tokens: Vec<(Tok, usize)>) -> Vec<RawStmt> {
    let end = tokens.last().map_or(0, |(_, o)| *o);
    let mut stmts = Vec::new();
    let mut iter = tokens.into_iter().peekable();
    // Skips the rest of a line that is not a statement.
    fn skip_line(iter: &mut std::iter::Peekable<std::vec::IntoIter<(Tok, usize)>>) {
        while iter.next_if(|(t, _)| *t != Tok::Newline).is_some() {}
    }
    loop {
        while iter.next_if(|(t, _)| *t == Tok::Newline).is_some() {}
        let Some((tok, start)) = iter.next() else {
            break;
        };
        let (id, lhs) = match tok {
            Tok::Ident(s) | Tok::Type(s) => (s, Lhs::Name),
            Tok::StateVar(s) => (s, Lhs::State),
            Tok::Eof => break,
            _ => {
                skip_line(&mut iter);
                continue;
            }
        };
        if iter.next_if(|(t, _)| *t == Tok::Equals).is_none() {
            skip_line(&mut iter);
            continue;
        }
        let mut expr = Vec::new();
        let mut depth = 0usize;
        let mut ternary = 0usize;
        let mut stop = end;
        while let Some((tok, offset)) = iter.next_if(|(t, _)| *t != Tok::Eof) {
            match tok {
                Tok::Newline if depth == 0 && ternary == 0 => {
                    // Blank lines before a continuation belong to the statement; dropping them
                    // either way is safe, since the next statement starts after them too.
                    while iter.next_if(|(t, _)| *t == Tok::Newline).is_some() {}
                    let continues = match iter.peek() {
                        Some((Tok::Question, _)) => true,
                        Some((Tok::Colon, _)) => ternary > 0,
                        _ => false,
                    };
                    if !continues {
                        stop = offset;
                        break;
                    }
                    continue;
                }
                Tok::Newline => continue,
                Tok::LParen | Tok::LBrack | Tok::LBrace => depth += 1,
                Tok::RParen | Tok::RBrack | Tok::RBrace => depth = depth.saturating_sub(1),
                Tok::Question if depth == 0 => ternary += 1,
                Tok::Colon if depth == 0 && ternary > 0 => ternary -= 1,
                _ => {}
            }
            expr.push(tok);
        }
        if !expr.is_empty() {
            stmts.push(RawStmt {
                id,
                lhs,
                tokens: expr,
                span: start..stop,
            });
        }
    }
    stmts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize_spanned;

    #[test]
    fn lex_steps_through_escapes() {
        let mut s = Lex::Code;
        for &c in br#""a\"b""# {
            s = s.step(c);
        }
        assert_eq!(s, Lex::Code);
        assert_eq!(Lex::Str { quote: b'\'' }.step(b'"'), Lex::Str { quote: b'\'' });
    }

    #[test]
    fn auto_close_closes_strings_and_brackets() {
        assert_eq!(auto_close("Stack([Text(\"a"), ("Stack([Text(\"a\")])".into(), true));
        assert_eq!(auto_close("T(\"a\\"), ("T(\"a\\\\\")".into(), true));
        assert_eq!(auto_close("x = 1"), ("x = 1".into(), false));
    }

    #[test]
    fn split_skips_prose_and_keeps_ternary() {
        let stmts = split(tokenize_spanned("Hello there\na = 1\nb = $x\n  ? 1\n  : 2\n"));
        let ids: Vec<_> = stmts.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        assert_eq!(stmts[1].tokens.len(), 5);
    }
}
