// C25: a character literal of more than three characters hid the bracket
// after it from the code that finds where the code in braces ends.
fn f(v: bool) {
    println!("{}", '\n'['\n']);
    panic!("{:+}", (if v { 'é'['a'] } else { 'b' }));
}
