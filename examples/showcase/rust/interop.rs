// You are never stuck. Any Rust can go in a `rust` block, and `.rs`
// files sit next to `.rim` files in one crate, calling each other.
mod crc; // crc.rs: plain Rust

/// Written in Rustim, and called from crc.rs.
fn hex(n: u32) -> String {
    format!("{n:08x}")
}

fn rotate_xor(bytes: &[u8]) -> u32 {
    let mut sum = 0u32;
    for b in bytes {
        sum = sum.rotate_left(5) ^ u32::from(*b);
    }

    sum
}

fn main() {
    let data = b"rustim";
    println!("rust block: {}", hex(rotate_xor(data)));
    println!("crc.rs:     {}", crc::crc32_hex(data));
}
