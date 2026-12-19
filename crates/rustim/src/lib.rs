//! Rustim: an indentation-based syntax for Rust.
//!
//! This crate turns `.rim` source text into Rust source text. It does no type
//! checking of its own: rustc compiles the output, and the [`SourceMap`] lets
//! a driver translate rustc's diagnostics back to `.rim` positions.

pub mod ast;
pub mod codes;
pub mod depth;
pub mod emit;
pub mod fmt;
pub mod lexer;
pub mod lint;
pub mod parser;
pub mod resolve;
pub mod respell;
mod rust_text;
pub mod sourcemap;
mod wrap;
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

/// Compile a single-file program: a file whose top-level statements are the
/// body of `main`. A file without such statements compiles as usual.
pub fn compile_script(src: &str) -> Result<Output, Diag> {
    let (file, comments) = parser::parse_script_with_comments(src)?;
    let (rust, map) = emit::emit_with_comments(&file, src, comments)?;
    Ok(Output { rust, map })
}
