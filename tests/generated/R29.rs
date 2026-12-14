// R29: a trailing closure inside the parentheses of `matches`, or of a
// macro call, in the head of an `if`, a `while` or a `match`, was refused
// as if it stood in the head itself. Spec 7: inside parentheses there it
// is fine.
macro_rules! twice {
    ($x:expr) => {
        $x * 2
    };
}

fn apply(n: i32, f: impl Fn(i32) -> i32) -> i32 {
    f(n)
}

fn holds(n: i32, f: impl Fn(i32) -> bool) -> bool {
    f(n)
}

fn small(n: i32) -> bool {
    if matches!(apply(n, |x| x * 2), 0..=10) {
        return true;
    }
    false
}

fn evens(xs: &[i32]) -> usize {
    let mut k = 0;
    while matches!(xs.get(k), Some(&v) if holds(v, |x| x % 2 == 0)) {
        k += 1;
    }
    k
}

fn doubled(n: i32) -> i32 {
    match twice!(apply(n, |x| x + 1)) {
        0 => -1,
        m => m,
    }
}
