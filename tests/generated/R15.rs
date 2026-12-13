// R15: `union` starts a union only before a name; before a keyword such as
// `as` or `and` it is a name.
fn widen(union: i32) -> i64 {
    union as i64
}

fn both(union: bool, other: bool) -> bool {
    union && other
}
