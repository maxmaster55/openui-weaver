//! OpenUI Lang 1.0: streaming parser, evaluator and editor.

pub mod ast;
pub(crate) mod builtins;
pub mod eval;
pub(crate) mod expr;
pub(crate) mod lexer;
pub mod library;
pub mod merge;
pub mod parser;
pub(crate) mod preprocess;
pub mod runtime;
pub mod serialize;
pub(crate) mod statements;
pub mod validate;
pub mod value;
