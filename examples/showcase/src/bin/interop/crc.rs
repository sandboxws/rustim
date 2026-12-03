//! Plain Rust, in the same crate as main.rim. It calls `hex`, which is
//! written in Rustim.

use super::hex;

/// The CRC-32 of `bytes`, as eight hex digits.
pub fn crc32_hex(bytes: &[u8]) -> String {
    let mut crc = !0u32;
    for &b in bytes {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
        }
    }
    hex(!crc)
}
