// C41: `return`, `break` and `continue` in the braces of a format string
// stayed in the string as if they were names, and Rust reads `"{return}"`
// as the variable `r#return`, which is not there. Spec 9 keeps only plain
// names inline: a keyword is code, and goes out to an argument.
fn report(xs: &[i32]) {
    if xs.is_empty() {
        println!("nothing to report{}", return);
    }
    println!("{} items", xs.len());
}

fn countdown(mut n: u32) {
    loop {
        if n == 0 {
            println!("liftoff{}", break);
        }
        print!("{n} ");
        n -= 1;
    }
}

fn labels(xs: Vec<i32>) -> Vec<String> {
    let mut out = Vec::new();
    for x in xs {
        out.push(if x % 2 == 0 {
            format!("#{x}")
        } else {
            format!("{}", continue)
        });
    }
    out
}
