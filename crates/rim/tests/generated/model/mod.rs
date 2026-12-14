//! A model of docs/spec.md: programs made at random from a seed, each
//! written as Rustim and as the Rust that the spec says it means.
//!
//! It is written from the spec alone, never from the compiler, so that the
//! two can disagree. It uses only the standard library, so that the tests of
//! other crates can include it with `#[path]`.

pub mod ast;
pub mod generate;
pub mod random;
pub mod rim;
pub mod rust;
pub mod shrink;

/// A program and its two spellings.
pub struct Case {
    pub file: ast::File,
    pub rim: rim::Printed,
    pub rust: String,
}

impl Case {
    pub fn new(file: ast::File) -> Case {
        let rim = rim::file(&file);
        let rust = rust::file(&file, &rim.text);
        Case { file, rim, rust }
    }
}

/// The case of a seed: the same on every machine.
pub fn case(seed: u64) -> Case {
    Case::new(generate::file(seed))
}

/// How many threads a run checks its cases on: `RIM_GENERATED_THREADS`, or
/// half the cores, at most 16, so that the machine stays usable meanwhile.
pub fn workers() -> usize {
    let half = std::thread::available_parallelism().map_or(4, |n| n.get()) / 2;
    std::env::var("RIM_GENERATED_THREADS").ok().and_then(|n| n.parse().ok()).unwrap_or(half.min(16)).max(1)
}
