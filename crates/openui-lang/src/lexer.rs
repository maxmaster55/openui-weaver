//! Tokenizer (language.md §1.1). Newlines are tokens because they end statements.

#[derive(Debug, Clone, PartialEq)]
pub enum Tok {
    Newline,
    LParen,
    RParen,
    LBrack,
    RBrack,
    LBrace,
    RBrace,
    Comma,
    Colon,
    Equals,
    EqEq,
    NotEq,
    Not,
    Greater,
    GreaterEq,
    Less,
    LessEq,
    And,
    Or,
    Dot,
    Question,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Str(String),
    Num(f64),
    True,
    False,
    Null,
    /// `$name`, kept with its `$`.
    StateVar(String),
    /// PascalCase name: a component, `Query`, `Mutation`, `Action`.
    Type(String),
    /// lowercase name: a statement reference or object key.
    Ident(String),
    /// `@Name`, stored without the `@`.
    At(String),
    Eof,
}

impl Tok {
    /// Whether a following `-` is subtraction rather than the sign of a number literal.
    fn ends_value(&self) -> bool {
        matches!(
            self,
            Tok::Num(_)
                | Tok::Str(_)
                | Tok::Ident(_)
                | Tok::Type(_)
                | Tok::RParen
                | Tok::RBrack
                | Tok::True
                | Tok::False
                | Tok::Null
                | Tok::StateVar(_)
                | Tok::At(_)
        )
    }
}

fn is_word_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

#[cfg(test)]
pub(crate) fn tokenize(src: &str) -> Vec<Tok> {
    tokenize_spanned(src).into_iter().map(|(t, _)| t).collect()
}

/// Tokens with the byte offset each starts at.
pub fn tokenize_spanned(src: &str) -> Vec<(Tok, usize)> {
    let b = src.as_bytes();
    let n = b.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let c = b[i];
        let two = |next: u8| i + 1 < n && b[i + 1] == next;
        let (tok, len) = match c {
            b' ' | b'\t' | b'\r' => {
                i += 1;
                continue;
            }
            b'\n' => (Tok::Newline, 1),
            b'(' => (Tok::LParen, 1),
            b')' => (Tok::RParen, 1),
            b'[' => (Tok::LBrack, 1),
            b']' => (Tok::RBrack, 1),
            b'{' => (Tok::LBrace, 1),
            b'}' => (Tok::RBrace, 1),
            b',' => (Tok::Comma, 1),
            b':' => (Tok::Colon, 1),
            b'=' if two(b'=') => (Tok::EqEq, 2),
            b'=' => (Tok::Equals, 1),
            b'!' if two(b'=') => (Tok::NotEq, 2),
            b'!' => (Tok::Not, 1),
            b'>' if two(b'=') => (Tok::GreaterEq, 2),
            b'>' => (Tok::Greater, 1),
            b'<' if two(b'=') => (Tok::LessEq, 2),
            b'<' => (Tok::Less, 1),
            // A single `&` or `|` is read as the doubled operator, as the reference lexer does.
            b'&' if two(b'&') => (Tok::And, 2),
            b'&' => (Tok::And, 1),
            b'|' if two(b'|') => (Tok::Or, 2),
            b'|' => (Tok::Or, 1),
            b'.' => (Tok::Dot, 1),
            b'?' => (Tok::Question, 1),
            b'+' => (Tok::Plus, 1),
            b'*' => (Tok::Star, 1),
            b'#' => {
                i = skip_line(b, i);
                continue;
            }
            b'/' if two(b'/') => {
                i = skip_line(b, i);
                continue;
            }
            b'/' => (Tok::Slash, 1),
            b'%' => (Tok::Percent, 1),
            b'"' => {
                let (s, end) = lex_double(src, i);
                out.push((Tok::Str(s), i));
                i = end;
                continue;
            }
            b'\'' => {
                let (s, end) = lex_single(src, i);
                out.push((Tok::Str(s), i));
                i = end;
                continue;
            }
            b'-' => {
                let after_value = out.last().is_some_and(|(t, _)| t.ends_value());
                if after_value || !(i + 1 < n && b[i + 1].is_ascii_digit()) {
                    (Tok::Minus, 1)
                } else {
                    let end = number_end(b, i + 1);
                    out.push((Tok::Num(parse_number(&src[i..end])), i));
                    i = end;
                    continue;
                }
            }
            b'0'..=b'9' => {
                let end = number_end(b, i);
                out.push((Tok::Num(parse_number(&src[i..end])), i));
                i = end;
                continue;
            }
            b'$' if i + 1 < n && is_word_start(b[i + 1]) => {
                let end = word_end(b, i + 1);
                out.push((Tok::StateVar(src[i..end].to_string()), i));
                i = end;
                continue;
            }
            b'@' if i + 1 < n && is_word_start(b[i + 1]) => {
                let end = word_end(b, i + 1);
                out.push((Tok::At(src[i + 1..end].to_string()), i));
                i = end;
                continue;
            }
            c if is_word_start(c) => {
                let end = word_end(b, i);
                let word = &src[i..end];
                let tok = match word {
                    "true" => Tok::True,
                    "false" => Tok::False,
                    "null" => Tok::Null,
                    _ if c.is_ascii_uppercase() => Tok::Type(word.to_string()),
                    _ => Tok::Ident(word.to_string()),
                };
                out.push((tok, i));
                i = end;
                continue;
            }
            _ => {
                // Anything else (emoji, stray punctuation) carries no meaning in the grammar.
                i += utf8_len(c);
                continue;
            }
        };
        out.push((tok, i));
        i += len;
    }
    out.push((Tok::Eof, n));
    out
}

fn utf8_len(lead: u8) -> usize {
    match lead {
        0xF0..=0xFF => 4,
        0xE0..=0xEF => 3,
        0xC0..=0xDF => 2,
        _ => 1,
    }
}

fn skip_line(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i] != b'\n' {
        i += 1;
    }
    i
}

fn word_end(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && is_word(b[i]) {
        i += 1;
    }
    i
}

fn digits_end(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i].is_ascii_digit() {
        i += 1;
    }
    i
}

/// End of a number literal starting at `i` (a digit): integer, `.digits`, exponent.
fn number_end(b: &[u8], i: usize) -> usize {
    let mut i = digits_end(b, i);
    if i + 1 < b.len() && b[i] == b'.' && b[i + 1].is_ascii_digit() {
        i = digits_end(b, i + 1);
    }
    if i < b.len() && (b[i] == b'e' || b[i] == b'E') {
        i += 1;
        if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
            i += 1;
        }
        i = digits_end(b, i);
    }
    i
}

/// JS `+"1e"` is NaN; a dangling exponent is the only way the slice fails to parse.
fn parse_number(text: &str) -> f64 {
    text.parse().unwrap_or(f64::NAN)
}

/// A `"…"` string decoded with JSON escapes. Returns the value and the index after it.
fn lex_double(src: &str, start: usize) -> (String, usize) {
    let b = src.as_bytes();
    let mut i = start + 1;
    let mut closed = false;
    while i < b.len() {
        match b[i] {
            b'\\' => i += 2,
            b'"' => {
                i += 1;
                closed = true;
                break;
            }
            _ => i += 1,
        }
    }
    let end = i.min(b.len());
    let body_end = if closed { end - 1 } else { end };
    let body = &src[start + 1..body_end];
    // A body the JSON grammar rejects (a half-streamed `\u00`) is shown raw rather than lost.
    let value = decode_json_string(body).unwrap_or_else(|| body.to_string());
    (value, end)
}

fn decode_json_string(body: &str) -> Option<String> {
    let mut out = String::with_capacity(body.len());
    let mut chars = body.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            // JSON forbids raw control characters; the caller then keeps the body undecoded.
            if (c as u32) < 0x20 {
                return None;
            }
            out.push(c);
            continue;
        }
        match chars.next()? {
            '"' => out.push('"'),
            '\\' => out.push('\\'),
            '/' => out.push('/'),
            'b' => out.push('\u{8}'),
            'f' => out.push('\u{c}'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'u' => {
                let hi = hex4(&mut chars)?;
                if (0xD800..0xDC00).contains(&hi) {
                    if chars.next()? != '\\' || chars.next()? != 'u' {
                        return None;
                    }
                    let lo = hex4(&mut chars)?;
                    let code = 0x10000 + ((hi - 0xD800) << 10) + (lo.checked_sub(0xDC00)?);
                    out.push(char::from_u32(code)?);
                } else {
                    out.push(char::from_u32(hi)?);
                }
            }
            _ => return None,
        }
    }
    Some(out)
}

fn hex4(chars: &mut std::str::Chars<'_>) -> Option<u32> {
    let mut v = 0;
    for _ in 0..4 {
        v = v * 16 + chars.next()?.to_digit(16)?;
    }
    Some(v)
}

/// A `'…'` string: `\'`, `\\`, `\n`, `\t` are escapes, any other escaped char stands for itself.
fn lex_single(src: &str, start: usize) -> (String, usize) {
    let mut out = String::new();
    let mut iter = src[start + 1..].char_indices();
    while let Some((off, c)) = iter.next() {
        match c {
            '\\' => match iter.next() {
                Some((_, 'n')) => out.push('\n'),
                Some((_, 't')) => out.push('\t'),
                Some((_, other)) => out.push(other),
                None => break,
            },
            '\'' => return (out, start + 1 + off + 1),
            _ => out.push(c),
        }
    }
    (out, src.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minus_after_value_is_subtraction() {
        let t = tokenize("1 -2");
        assert_eq!(t, vec![Tok::Num(1.0), Tok::Minus, Tok::Num(2.0), Tok::Eof]);
        let t = tokenize("[-5]");
        assert_eq!(t, vec![Tok::LBrack, Tok::Num(-5.0), Tok::RBrack, Tok::Eof]);
    }

    #[test]
    fn string_escapes() {
        let t = tokenize(r#""q\"d\\b\tt\u0041" 'it\'s'"#);
        assert_eq!(t[0], Tok::Str("q\"d\\b\ttA".into()));
        assert_eq!(t[1], Tok::Str("it's".into()));
    }

    #[test]
    fn half_streamed_unicode_escape_stays_raw() {
        assert_eq!(tokenize(r#""a\u00"#)[0], Tok::Str(r"a\u00".into()));
    }

    #[test]
    fn words_are_classified_by_case() {
        let t = tokenize("Card card $c @Count true");
        assert_eq!(
            t,
            vec![
                Tok::Type("Card".into()),
                Tok::Ident("card".into()),
                Tok::StateVar("$c".into()),
                Tok::At("Count".into()),
                Tok::True,
                Tok::Eof
            ]
        );
    }
}
