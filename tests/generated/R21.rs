// R21: the `if` clause of a comprehension was read as an operation, not
// as the condition that `if` takes everywhere else. A range there was
// refused, or ended the clauses: in `vec(1 for _ in xs if 1..)` the
// range took the comprehension for its start. It is a condition: here, a
// range before a pipe.
fn within(r: std::ops::Range<i32>, x: i32) -> bool {
    r.contains(&x)
}

fn inside(xs: Vec<i32>, lo: i32, hi: i32) -> Vec<i32> {
    {
        let mut out = Vec::new();
        for x in xs {
            if within(lo..hi, x) {
                out.push(x);
            }
        }
        out
    }
}

fn count(xs: &[i32], lo: i32, hi: i32) -> usize {
    IntoIterator::into_iter(xs)
        .filter_map(|x| if within(lo..hi, *x) { Some(x) } else { None })
        .count()
}
