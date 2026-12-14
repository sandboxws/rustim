// C50: `macro_rules!` at the top of a single-file program went into
// `main`, out of reach of the program's functions, and Rust could not
// compile them. It is an item, as anywhere else, and comes first in the
// Rust with the other items.
macro_rules! square {
    ($x:expr) => { $x * $x };
}

fn nine() -> i32 {
    square!(3)
}

macro_rules! twice (($x:expr) => { $x + $x });

fn four() -> i32 {
    twice!(2)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let n = nine();
    println!("{n} {}", four());
    Ok(())
}
