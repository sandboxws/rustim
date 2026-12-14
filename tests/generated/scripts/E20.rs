// E20: a test named `main` in a single-file program was `fn main`, which
// hid the program's `main` from the tests: `main()` in it called itself.
fn answer() -> i32 {
    42
}

#[cfg(test)]
mod rim_tests {
    #[allow(unused_imports)]
    use super::*;

    #[test]
    fn main_test() {
        main().unwrap();
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("{}", answer());
    Ok(())
}
