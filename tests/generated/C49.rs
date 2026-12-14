// C49: at the start of a statement Rust takes a macro called with braces
// for the whole statement, unless `.` or `?` follows it: `count! { a b } - n`
// was the statement `count! { a b }` and then `-n`, and `json! { 1 } == 1`
// did not parse. It goes in parentheses there.
fn is_one() -> bool {
    (json! { 1 } == 1)
}

fn less(n: i32) -> i32 {
    (count! { a b } - n)
}

fn both(n: i32) -> bool {
    let m = count! {
        a b
    };
    (tokio::select! { a b } && m > n)
}

fn length() -> usize {
    items! { a b }.len()
}
