// R12: a condition is an expression, and a range is one: at the head of
// `if`, `while` and `match`, in a guard, and as the value of `if let`,
// whose ends stop before `and`.
fn f(n: usize, x: usize) -> usize {
    let a = match 1..=n {
        r => r.count(),
    };
    let b = if let r = (0..n) { r.len() } else { 0 };
    let c = if let r = (1..n) && n > 2 { r.len() } else { 0 };
    let d = if let r = (3..) && n > 2 { r.start } else { 0 };
    let mut i = 0;
    while ..10 != i {
        i += 1;
    }
    match x {
        _ if 1..n == (1..x) => a + b + c + d,
        _ => 0,
    }
}
