fn main() -> Result<(), Box<dyn std::error::Error>> {
    // C47: a program whose last line was a `loop` with its only `break` in the
    // braces of a format string ended `main` without `Ok(())`, as if the loop
    // never ended: the parser leaves the code in the braces as text.
    let mut n = 0;
    loop {
        n += 1;
        println!("{n}: {}", if n < 3 { "go" } else { break });
    }
    Ok(())
}
