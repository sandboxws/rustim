//! Rustim's own lints, which `rim clippy` reports before Clippy's and
//! `rim lsp` as a file is edited. A package sets how much one matters in
//! its manifest, as Cargo's `[lints]` does for rustc's:
//!
//! ```toml
//! [package.metadata.rustim.lints]
//! dense_body = "allow"
//! ```
//!
//! A lint warns unless its package says otherwise; `"deny"` makes
//! `rim clippy` fail.

use crate::span::Span;

/// The lint about a long body with no blank line in it.
pub const DENSE_BODY: &str = "dense_body";

/// Every lint, by the name a manifest gives it.
pub const LINTS: &[&str] = &[DENSE_BODY];

/// The most lines a function or test may run with no blank line. PEP 8
/// asks for blank lines "to indicate logical sections", and a body longer
/// than this has more than one.
pub const DENSE_BODY_LINES: usize = 20;

/// What a lint found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    /// The lint's name.
    pub lint: &'static str,
    /// What it is about: `fn name` or `test "what it checks"`.
    pub span: Span,
    pub message: String,
    pub help: &'static str,
}

/// What the lints find in a file. A file that does not lex has none.
pub fn check(src: &str) -> Vec<Warning> {
    crate::fmt::bodies(src)
        .into_iter()
        .filter(|body| !body.blank && body.lines > DENSE_BODY_LINES)
        .map(|body| Warning {
            lint: DENSE_BODY,
            span: body.span,
            message: format!(
                "this {} runs {} lines without a blank line",
                if body.test { "test" } else { "function" },
                body.lines
            ),
            help: "put a blank line between its steps, or move some of them into a function of their own",
        })
        .collect()
}
