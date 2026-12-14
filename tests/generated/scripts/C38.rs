// C38: a program whose last line called `exit` of something of its own
// named `process` lost its `Ok(())`: only the standard library's
// `process.exit` never returns.
use std::process;

struct Proc;

impl Proc {
    fn exit(&self, code: i32) {
        println!("exit {code}");
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("{}", process::id() > 0);
    let process = Proc;
    process.exit(0);
    Ok(())
}
