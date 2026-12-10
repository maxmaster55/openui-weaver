//! OpenUI Lang 1.0: streaming parser, evaluator and editor.

pub mod ast;
pub mod builtins;
pub mod eval;
pub mod expr;
pub mod lexer;
pub mod library;
pub mod merge;
pub mod parser;
pub mod preprocess;
pub mod runtime;
pub mod serialize;
pub mod statements;
pub mod validate;
pub mod value;
