//! Statement boundaries (language.md §1.4): a statement ends at a newline outside brackets,
//! strings and an open ternary. The character-level scanner here is the streaming parser's state
//! machine; [`split`] applies the same rule to tokens.

use crate::lexer::Tok;

/// Where the boundary scanner stands inside the text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lex {
    Code,
    Str { quote: u8 },
    /// Just after a backslash inside a string.
    Escape { quote: u8 },
}

impl Lex {
    /// The next state after byte `c`. Pure, so the stream can resume from any saved state.
    pub fn step(self, c: u8) -> Lex {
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

/// What the scanner reports for one byte of code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Boundary {
    /// Not the end of a statement.
    Inside,
    /// A depth-0 newline: the statement before it is complete.
    End,
}

/// Scanner over cleaned program text: [`Lex`] plus the bracket and open-ternary depths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scanner {
    pub lex: Lex,
    pub depth: usize,
    pub ternary: usize,
}

impl Default for Scanner {
    fn default() -> Self {
        Scanner {
            lex: Lex::Code,
            depth: 0,
            ternary: 0,
        }
    }
}

impl Scanner {
    /// Feeds byte `i` of `text`. Needs the whole text for the ternary look-ahead: a newline
    /// followed by `?` (or `:` while a `?` is open) continues the statement.
    pub fn feed(&mut self, text: &[u8], i: usize) -> Boundary {
        let c = text[i];
        let was_code = self.lex == Lex::Code;
        self.lex = self.lex.step(c);
        if !was_code {
            return Boundary::Inside;
        }
        match c {
            b'(' | b'[' | b'{' => self.depth += 1,
            b')' | b']' | b'}' => self.depth = self.depth.saturating_sub(1),
            b'?' if self.depth == 0 => self.ternary += 1,
            b':' if self.depth == 0 && self.ternary > 0 => self.ternary -= 1,
            b'\n' if self.depth == 0 && self.ternary == 0 => {
                let next = text[i + 1..]
                    .iter()
                    .find(|b| !matches!(b, b' ' | b'\t' | b'\r' | b'\n'));
                return match next {
                    Some(b'?') => Boundary::Inside,
                    Some(b':') if self.ternary > 0 => Boundary::Inside,
                    _ => Boundary::End,
                };
            }
            _ => {}
        }
        Boundary::Inside
    }
}

/// Closes an unfinished string and open brackets so a partial statement parses.
/// Returns the closed text and whether anything had to be closed.
pub fn auto_close(input: &str) -> (String, bool) {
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
pub enum Lhs {
    /// `name = …` or `Name = …`.
    Name,
    /// `$name = …`.
    State,
}

#[derive(Debug, Clone)]
pub struct RawStmt {
    pub id: String,
    pub lhs: Lhs,
    pub tokens: Vec<Tok>,
    /// Source span: from the name to the newline (or end) that closes the statement.
    pub start: usize,
    pub end: usize,
}

/// Splits tokens into `name = expression` statements. Lines that do not start that way are
/// skipped (language.md §1.4: prose between statements is ignored).
pub fn split(tokens: &[(Tok, usize)]) -> Vec<RawStmt> {
    let mut stmts = Vec::new();
    let mut pos = 0;
    let at = |p: usize| tokens.get(p).map_or(&Tok::Eof, |(t, _)| t);
    let offset = |p: usize| tokens.get(p).map_or(usize::MAX, |(_, o)| *o);
    let skip_line = |mut p: usize| {
        while !matches!(at(p), Tok::Newline | Tok::Eof) {
            p += 1;
        }
        p
    };
    loop {
        while *at(pos) == Tok::Newline {
            pos += 1;
        }
        let start = offset(pos);
        let (id, lhs) = match at(pos) {
            Tok::Eof => break,
            Tok::Ident(s) | Tok::Type(s) => (s.clone(), Lhs::Name),
            Tok::StateVar(s) => (s.clone(), Lhs::State),
            _ => {
                pos = skip_line(pos);
                continue;
            }
        };
        pos += 1;
        if *at(pos) != Tok::Equals {
            pos = skip_line(pos);
            continue;
        }
        pos += 1;
        let mut expr = Vec::new();
        let mut depth = 0usize;
        let mut ternary = 0usize;
        loop {
            let tok = at(pos);
            match tok {
                Tok::Eof => break,
                Tok::Newline if depth == 0 && ternary == 0 => {
                    let mut peek = pos + 1;
                    while *at(peek) == Tok::Newline {
                        peek += 1;
                    }
                    let continues = match at(peek) {
                        Tok::Question => true,
                        Tok::Colon => ternary > 0,
                        _ => false,
                    };
                    if !continues {
                        break;
                    }
                    pos += 1;
                    continue;
                }
                Tok::Newline => {
                    pos += 1;
                    continue;
                }
                Tok::LParen | Tok::LBrack | Tok::LBrace => depth += 1,
                Tok::RParen | Tok::RBrack | Tok::RBrace => depth = depth.saturating_sub(1),
                Tok::Question if depth == 0 => ternary += 1,
                Tok::Colon if depth == 0 && ternary > 0 => ternary -= 1,
                _ => {}
            }
            expr.push(tok.clone());
            pos += 1;
        }
        if !expr.is_empty() {
            stmts.push(RawStmt {
                id,
                lhs,
                tokens: expr,
                start,
                end: offset(pos),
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
    fn scanner_keeps_multiline_ternary_together() {
        let text = b"s = $n > 0\n  ? 1\n  : 2\nt = 3";
        let mut sc = Scanner::default();
        let ends: Vec<usize> = (0..text.len())
            .filter(|&i| sc.feed(text, i) == Boundary::End)
            .collect();
        assert_eq!(ends, vec![22]);
    }

    #[test]
    fn auto_close_closes_strings_and_brackets() {
        assert_eq!(auto_close("Stack([Text(\"a"), ("Stack([Text(\"a\")])".into(), true));
        assert_eq!(auto_close("T(\"a\\"), ("T(\"a\\\\\")".into(), true));
        assert_eq!(auto_close("x = 1"), ("x = 1".into(), false));
    }

    #[test]
    fn split_skips_prose_and_keeps_ternary() {
        let stmts = split(&tokenize_spanned("Hello there\na = 1\nb = $x\n  ? 1\n  : 2\n"));
        let ids: Vec<_> = stmts.iter().map(|s| s.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        assert_eq!(stmts[1].tokens.len(), 5);
    }
}
