pub enum Never {}

fn absurd(n: Never) -> Never {
    n
}

pub fn into_ok(r: Result<i32, Never>) -> i32 {
    match r {
        Ok(n) => n,
        Err(e) => match absurd(e) {},
    }
}
