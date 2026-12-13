// C23: a number in the braces of an `f"..."` string, which has no
// arguments for it to name, is code. In a builtin's string it is the place
// of an argument.
fn f(n: i32) -> String {
    println!("{0} {1:>3}", n, 2);
    format!("{} and {:>3}", 0, 1)
}
