// Ordinary hand-written Rust, living next to `.rim` files in the same crate.

use crate::geometry::Vec2;

pub fn checksum(text: &str) -> u32 {
    text.bytes().fold(0u32, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u32))
}

/// Calls into a type defined in `geometry.rim`.
pub fn diagonal() -> f64 {
    Vec2::new(1.0, 1.0).length()
}
