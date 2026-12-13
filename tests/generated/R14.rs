// R14: a guard is a condition and may hold any expression; only at its
// top level does `(cond) -> body` end it.
fn f(n: i32, xs: Vec<i32>) -> i32 {
    match n {
        _ if (|| -> bool { n > 1 })() => 1,
        _ if xs.iter().any(|x: &i32| -> bool { *x == n }) => 2,
        _ if matches!(Some(n), Some(m) if [|k: i32| -> i32 { k }][0](m) > 3) => 3,
        _ if (n > 9) => 4,
        _ => 0,
    }
}
