// R31: the code in the braces of a format string ended at the first `}`
// outside its literals, one in a comment too: `{json! { [x /* } */] }}`
// was refused, "unclosed delimiter". A comment there is read whole now, as
// anywhere else.
fn show(x: i32) -> String {
    format!("{}", json! { [x /* } */] })
}

fn print(x: i32) {
    println!("{:>4} {x}", m! { a /* { */ b });
}
