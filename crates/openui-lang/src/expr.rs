//! Pratt parser for one statement's expression (language.md §2.11). Tolerant like the reference:
//! a missing closer or comma is accepted, an unexpected token reads as `null`.

use crate::ast::{BinOp, CallSyntax, Expr, UnOp};
use crate::builtins::is_builtin;
use crate::lexer::Tok;

const PREC_TERNARY: u8 = 1;
const PREC_UNARY: u8 = 8;
const PREC_MEMBER: u8 = 9;

pub fn parse_expression(tokens: &[Tok]) -> Expr {
    Pratt { tokens, pos: 0 }.expr(0)
}

struct Pratt<'a> {
    tokens: &'a [Tok],
    pos: usize,
}

fn binop(tok: &Tok) -> Option<BinOp> {
    Some(match tok {
        Tok::Or => BinOp::Or,
        Tok::And => BinOp::And,
        Tok::EqEq => BinOp::Eq,
        Tok::NotEq => BinOp::Ne,
        Tok::Greater => BinOp::Gt,
        Tok::Less => BinOp::Lt,
        Tok::GreaterEq => BinOp::Ge,
        Tok::LessEq => BinOp::Le,
        Tok::Plus => BinOp::Add,
        Tok::Minus => BinOp::Sub,
        Tok::Star => BinOp::Mul,
        Tok::Slash => BinOp::Div,
        Tok::Percent => BinOp::Rem,
        _ => return None,
    })
}

fn infix_prec(tok: &Tok) -> u8 {
    match tok {
        Tok::Question => PREC_TERNARY,
        Tok::Dot | Tok::LBrack => PREC_MEMBER,
        t => binop(t).map_or(0, BinOp::precedence),
    }
}

/// Object keys and member names: identifiers, strings, numbers, `$name` without its `$`.
fn key_text(tok: &Tok) -> String {
    match tok {
        Tok::Ident(s) | Tok::Type(s) | Tok::Str(s) => s.clone(),
        Tok::Num(n) => crate::value::js_number_string(*n),
        Tok::StateVar(s) => s.trim_start_matches('$').to_string(),
        _ => "?".to_string(),
    }
}

impl Pratt<'_> {
    fn cur(&self) -> &Tok {
        self.tokens.get(self.pos).unwrap_or(&Tok::Eof)
    }

    fn advance(&mut self) -> Tok {
        let tok = self.cur().clone();
        self.pos += 1;
        tok
    }

    fn eat(&mut self, tok: &Tok) {
        if self.cur() == tok {
            self.pos += 1;
        }
    }

    fn expr(&mut self, min_prec: u8) -> Expr {
        let mut left = self.prefix();
        while infix_prec(self.cur()) > min_prec {
            left = self.infix(left);
        }
        left
    }

    fn prefix(&mut self) -> Expr {
        match self.advance() {
            Tok::Str(s) => Expr::Str(s),
            Tok::Num(n) => Expr::Num(n),
            Tok::True => Expr::Bool(true),
            Tok::False => Expr::Bool(false),
            Tok::Null => Expr::Null,
            Tok::LBrack => Expr::Arr(self.list(&Tok::RBrack)),
            Tok::LBrace => self.object(),
            Tok::StateVar(name) => {
                if *self.cur() == Tok::Equals {
                    self.pos += 1;
                    let value = self.expr(0);
                    Expr::Assign {
                        target: name,
                        value: Box::new(value),
                    }
                } else {
                    Expr::State(name)
                }
            }
            // Built-ins need their `@`; only `Action` may be written bare.
            Tok::Type(name)
                if *self.cur() == Tok::LParen && (!is_builtin(&name) || name == "Action") =>
            {
                self.call(name, CallSyntax::Plain)
            }
            Tok::Type(name) | Tok::Ident(name) => Expr::Ref(name),
            Tok::At(name) if *self.cur() == Tok::LParen => self.call(name, CallSyntax::At),
            Tok::At(name) => Expr::Ref(name),
            Tok::Not => Expr::Unary {
                op: UnOp::Not,
                operand: Box::new(self.expr(PREC_UNARY)),
            },
            Tok::Minus => Expr::Unary {
                op: UnOp::Neg,
                operand: Box::new(self.expr(PREC_UNARY)),
            },
            Tok::LParen => {
                let inner = self.expr(0);
                self.eat(&Tok::RParen);
                inner
            }
            _ => Expr::Null,
        }
    }

    fn infix(&mut self, left: Expr) -> Expr {
        let tok = self.advance();
        if let Some(op) = binop(&tok) {
            let right = self.expr(op.precedence());
            return Expr::Bin {
                op,
                left: Box::new(left),
                right: Box::new(right),
            };
        }
        match tok {
            Tok::Question => {
                let then = self.expr(0);
                self.eat(&Tok::Colon);
                let otherwise = self.expr(0);
                Expr::Ternary {
                    cond: Box::new(left),
                    then: Box::new(then),
                    otherwise: Box::new(otherwise),
                }
            }
            Tok::Dot => {
                let field = key_text(&self.advance());
                Expr::Member {
                    obj: Box::new(left),
                    field,
                }
            }
            Tok::LBrack => {
                let index = self.expr(0);
                self.eat(&Tok::RBrack);
                Expr::Index {
                    obj: Box::new(left),
                    index: Box::new(index),
                }
            }
            other => unreachable!("infix_prec admitted {other:?} without an infix rule"),
        }
    }

    fn call(&mut self, name: String, syntax: CallSyntax) -> Expr {
        self.eat(&Tok::LParen);
        let args = self.list(&Tok::RParen);
        Expr::Call { name, syntax, args }
    }

    /// Elements up to `close` (or the end), commas optional, then the closer.
    fn list(&mut self, close: &Tok) -> Vec<Expr> {
        let mut items = Vec::new();
        while self.cur() != close && *self.cur() != Tok::Eof {
            items.push(self.expr(0));
            self.eat(&Tok::Comma);
        }
        self.eat(close);
        items
    }

    fn object(&mut self) -> Expr {
        let mut entries = Vec::new();
        while *self.cur() != Tok::RBrace && *self.cur() != Tok::Eof {
            let key = key_text(&self.advance());
            self.eat(&Tok::Colon);
            entries.push((key, self.expr(0)));
            self.eat(&Tok::Comma);
        }
        self.eat(&Tok::RBrace);
        Expr::Obj(entries)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::tokenize;

    fn parse(src: &str) -> Expr {
        let mut toks = tokenize(src);
        toks.pop();
        parse_expression(&toks)
    }

    #[test]
    fn precedence_climbs() {
        let Expr::Bin { op, left, .. } = parse("1 + 2 * 3 - 4") else {
            panic!("not a binop")
        };
        assert_eq!(op, BinOp::Sub);
        assert!(matches!(*left, Expr::Bin { op: BinOp::Add, .. }));
    }

    #[test]
    fn bare_builtin_is_a_reference() {
        assert_eq!(parse("Count"), Expr::Ref("Count".into()));
        assert!(matches!(parse("Action([])"), Expr::Call { .. }));
    }

    #[test]
    fn unclosed_call_is_tolerated() {
        let Expr::Call { args, .. } = parse("Text(\"a\" \"b\"") else {
            panic!("not a call")
        };
        assert_eq!(args.len(), 2);
    }
}
