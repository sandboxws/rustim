// C20: a number or `true` in braces stayed in the string. A name stays,
// even one Rust reserves: Rust reads `{final}` as `r#final`.
fn f(r#final: i32, r#gen: bool, self_: u8) {
    println!("{} {} {} {:?} {final} {gen:?} {self_}", 300i64, 1_000, 0b1010, true);
}
