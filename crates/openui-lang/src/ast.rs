//! Expression tree produced by the parser (language.md §2).

use crate::value::RefKind;
use std::collections::HashSet;

/// Binding strengths shared by the parser and the serializer; binary operators sit between
/// ternary and unary ([`BinOp::precedence`]).
pub(crate) const PREC_TERNARY: u8 = 1;
pub(crate) const PREC_UNARY: u8 = 8;
/// Member access and indexing.
pub(crate) const PREC_MEMBER: u8 = 9;
/// Literals, references and calls: never parenthesized.
pub(crate) const PREC_ATOM: u8 = 10;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    Ne,
    Gt,
    Lt,
    Ge,
    Le,
    And,
    Or,
}

impl BinOp {
    pub fn symbol(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::Rem => "%",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Gt => ">",
            BinOp::Lt => "<",
            BinOp::Ge => ">=",
            BinOp::Le => "<=",
            BinOp::And => "&&",
            BinOp::Or => "||",
        }
    }

    pub fn precedence(self) -> u8 {
        match self {
            BinOp::Or => 2,
            BinOp::And => 3,
            BinOp::Eq | BinOp::Ne => 4,
            BinOp::Gt | BinOp::Lt | BinOp::Ge | BinOp::Le => 5,
            BinOp::Add | BinOp::Sub => 6,
            BinOp::Mul | BinOp::Div | BinOp::Rem => 7,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnOp {
    Not,
    Neg,
}

/// How a call was written: `Name(...)` or `@Name(...)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallSyntax {
    Plain,
    At,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Expr {
    Str(String),
    Num(f64),
    Bool(bool),
    Null,
    Arr(Vec<Expr>),
    Obj(Vec<(String, Expr)>),
    /// A statement name (or an `@Each` loop variable).
    Ref(String),
    /// `$name`.
    State(String),
    Call {
        name: String,
        syntax: CallSyntax,
        args: Vec<Expr>,
    },
    Bin {
        op: BinOp,
        left: Box<Expr>,
        right: Box<Expr>,
    },
    Unary {
        op: UnOp,
        operand: Box<Expr>,
    },
    Ternary {
        cond: Box<Expr>,
        then: Box<Expr>,
        otherwise: Box<Expr>,
    },
    Member {
        obj: Box<Expr>,
        field: String,
    },
    Index {
        obj: Box<Expr>,
        index: Box<Expr>,
    },
    /// `$name = expr`, an inline assignment (bindable props with a transform).
    Assign {
        target: String,
        value: Box<Expr>,
    },
    /// A reference to a `Query(...)` or `Mutation(...)` statement, resolved at runtime.
    RuntimeRef {
        name: String,
        kind: RefKind,
    },
    /// A name that did not resolve (unknown or cyclic); evaluates to null.
    Placeholder(String),
}

impl Expr {
    /// Visits this node and every node below it, parents first.
    pub fn walk<'e>(&'e self, f: &mut dyn FnMut(&'e Expr)) {
        f(self);
        match self {
            Expr::Str(_) | Expr::Num(_) | Expr::Bool(_) | Expr::Null => {}
            Expr::Ref(_) | Expr::State(_) | Expr::RuntimeRef { .. } | Expr::Placeholder(_) => {}
            Expr::Arr(items) => items.iter().for_each(|e| e.walk(f)),
            Expr::Obj(entries) => entries.iter().for_each(|(_, e)| e.walk(f)),
            Expr::Call { args, .. } => args.iter().for_each(|e| e.walk(f)),
            Expr::Bin { left, right, .. } => {
                left.walk(f);
                right.walk(f);
            }
            Expr::Unary { operand, .. } => operand.walk(f),
            Expr::Ternary {
                cond,
                then,
                otherwise,
            } => {
                cond.walk(f);
                then.walk(f);
                otherwise.walk(f);
            }
            Expr::Member { obj, .. } => obj.walk(f),
            Expr::Index { obj, index } => {
                obj.walk(f);
                index.walk(f);
            }
            Expr::Assign { value, .. } => value.walk(f),
        }
    }

    /// The `$names` the expression reads, first occurrence order.
    pub fn state_refs(&self) -> Vec<String> {
        let mut seen: HashSet<&str> = HashSet::new();
        let mut out: Vec<String> = Vec::new();
        self.walk(&mut |e| {
            if let Expr::State(n) = e {
                if seen.insert(n) {
                    out.push(n.clone());
                }
            }
        });
        out
    }
}
