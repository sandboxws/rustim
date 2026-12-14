// R32: a block comment may follow `rust`, the `!` of a macro whose body is
// an indented block, or the name in `macro_rules!`, as a line comment may:
// the block was not taken as raw Rust there.
macro_rules! square {
($x:expr) => { $x * $x };
}

/* the rules */
fn four() -> i32 {
    let two = 2; /* in Rust */

    // twice
    square!(2)
}

fn checked(n: i32) -> i32 {
    log::debug! {
    "n = {}", n
    };
    /* noisy */
    n
}
