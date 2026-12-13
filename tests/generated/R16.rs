// R16: in the head of `if`, `while` and `for`, and inside brackets in any
// head, `Data0 {}` was refused. `{}` after a path is a struct literal in a
// head too; only where it ends the head of a `match` with no arms after it
// is it the block of a match with no arms.
struct Data0 {}

enum Never {}

fn g3(n: Never) {
    for _ in (Data0 {}) {
        1;
    }
    if let _ = [1; Data0 {}] && true {
        2;
    }
    while (Data0 {}) == (Data0 {}) {
        3;
    }
    match (Data0 {}) {
        _ => 4,
    }
    match (Data0 {}) {}
}

fn g4(ok: bool, n: Never) -> i32 {
    let _ = [match n {}, 1];
    if ok { match n {} } else { 0 }
}
