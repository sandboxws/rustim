// R13: the code in the braces of a format string is ordinary code. Its
// literals are read whole, and a format string among them has braces of
// its own.
struct P {
    x: String,
}

fn f(n: i32) -> String {
    println!("{}", '"'..="a \" b");
    println!("{}", format!("{}", '"'));
    println!("{}", format!("{}", "a \" b"));
    println!("{:?} {}", r#"a "b" {c}"#, format!("{} {}", '"', n));
    println!("{}", P { x: format!("{}", "q \" i") }.x);
    format!("{}", format!("{}", format!("}}")))
}
