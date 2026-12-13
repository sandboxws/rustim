// C33: an attribute before an element of a list or a tuple, or before an
// argument, belongs to all of it, but the compiler wrote a binary operation,
// a cast or a range after it as it was: `#[cfg(unix)] a + b`, which Rust
// reads as an attribute of `a` alone, and does not take there.
fn g1(a: i32, b: i32) -> i32 {
    a
}

fn g2(a: i32, b: i32, ok: bool) {
    let _ = g1(#[cfg(unix)] (a + b), b);
    let _ = [#[allow(unused)] (a as i64), 2];
    let _ = (#[cfg(unix)] (0..a), #[rustfmt::skip] (ok && a < b));
    let _ = g1(#[cfg(unix)] #[allow(unused)] (a * 2), #[cfg(unix)] (b));
    let _ = [#[allow(unused)] ((a == b) == ok)];
}
