// F4: rim fmt joined `3..` to the `=` after it, and `3..=` is another range.
fn starts_at_three(n: i32) -> bool {
    if let 3.. = n { true } else { false }
}

fn kind(n: i32) -> &'static str {
    match n {
        ..=-1 => "negative",
        0 => "zero",
        10.. | 5 => "big or five",
        _ => "small",
    }
}
