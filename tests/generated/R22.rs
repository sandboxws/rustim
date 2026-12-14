// R22: a `let` chain was refused as one of several `if` clauses of a
// comprehension, which make one condition: each clause but a lone `let`
// went into parentheses, where a `let` cannot stand. A chain with a `let`
// in it now joins the condition as it is.
fn positives(os: Vec<Option<i32>>, limit: i32) -> Vec<i32> {
    {
        let mut out = Vec::new();
        for o in os {
            if let Some(n) = o
                && n > 0
                && (n < limit)
            {
                out.push(n);
            }
        }
        out
    }
}

fn count_above(os: &[Option<i32>], floor: i32) -> usize {
    IntoIterator::into_iter(os)
        .filter_map(|o| {
            if (floor > 0)
                && let Some(n) = o
                && *n > floor
            {
                Some(o)
            } else {
                None
            }
        })
        .count()
}
