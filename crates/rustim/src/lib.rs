//! Rustim: an indentation-based syntax for Rust.
//!
//! This crate turns `.rim` source text into Rust source text. It does no type
//! checking of its own: rustc compiles the output, and the [`SourceMap`] lets
//! a driver translate rustc's diagnostics back to `.rim` positions.

pub mod ast;
pub mod emit;
pub mod fmt;
pub mod lexer;
pub mod parser;
pub mod resolve;
pub mod respell;
pub mod sourcemap;
pub mod span;

pub use sourcemap::SourceMap;
pub use span::{Diag, Span, line_col};

/// The result of compiling one `.rim` file.
pub struct Output {
    pub rust: String,
    pub map: SourceMap,
}

/// Compile Rustim source to Rust source.
pub fn compile(src: &str) -> Result<Output, Diag> {
    let (file, comments) = parser::parse_with_comments(src)?;
    let (rust, map) = emit::emit_with_comments(&file, src, comments)?;
    Ok(Output { rust, map })
}
