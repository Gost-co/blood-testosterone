//! Blood language compiler and toolchain, rewritten in Rust.
//!
//! Pipeline: `lexer` -> `parser` -> `check` (types, ownership, effects,
//! incremental `cache`) -> `codegen` (C backend) -> native binary via `cc`.

pub mod ast;
pub mod cache;
pub mod check;
pub mod cli;
pub mod codegen;
pub mod diagnostics;
pub mod driver;
pub mod lexer;
pub mod parser;
pub mod runtime;
