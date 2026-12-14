// C39: a program that ended with a pipe into `std.process.exit` had an
// `Ok(())` after it that rustc warned of. A pipe is the call it stands for,
// so the program's last line never ends.
fn code(failed: bool) -> i32 {
    if failed { 1 } else { 0 }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("done");
    std::process::exit(code(false));
}
