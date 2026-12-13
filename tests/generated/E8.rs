// E8: a range pattern may have an end and no start: `..X`, as well as `..=X`.
fn sign(n: i32) -> i32 {
    match n {
        ..0 => -1,
        0 => 0,
        _ => 1,
    }
}

fn small(c: char) -> bool {
    matches!(c, ..'a' | 'x'..)
}
