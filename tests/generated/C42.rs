// C42: a `return` without a value at the end of the head of `if`,
// `while`, `for` or `match` took the block after it for its value in
// Rust: `if x >= 0 || return { ... }`. It goes in parentheses there, as a
// `return` with a value already did.
fn print_until_negative(xs: Vec<i32>) {
    for x in xs {
        if x >= 0 || (return) {
            println!("{x}");
        }
    }
}

fn positives_or_nothing(xs: Vec<i32>) {
    let ys = {
        let mut out = Vec::new();
        for x in xs {
            if x > 0 || (return) {
                out.push(x);
            }
        }
        out
    };
    println!("{ys:?}");
}

fn count_down(mut n: u32) {
    while n > 0 || (return) {
        n -= 1;
    }
}
