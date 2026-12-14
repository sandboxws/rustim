// S21: a comment in the code of a format string was left out of the
// Rust, though spec 2 says every comment is carried over. It now follows
// the argument that the code becomes.
fn show(x: i32, items: Vec<i32>) -> String {
    println!("{} and {:>4}", x /* k1 */, items.len() /* k2 */);
    format!("{}", x + 1 /* k3 */)
}
