// C36: a program whose last line called a function named like a builtin
// that never ends, which spec 9 makes that function, ended `main` without
// `Ok(())`: `todo(1)` here calls `m.stop`, which returns.
mod m {
    pub fn stop(a: i32) -> i32 {
        a
    }
}

use m::stop as todo;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let unreachable = |a: i32| a + 1;
    println!("{}", unreachable(1));
    todo(1);
    Ok(())
}
