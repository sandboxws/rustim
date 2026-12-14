// R25: a range with `..=` has its end (A.7, as in Rust), but the parser
// let it go without one, as after `..`. In a comprehension, where an `if`
// after a complete expression starts a clause, it stopped before an `if`
// that was the end: `1..=if all then 10 else n` was refused. With no end
// at all, `1..=` was taken, and gave Rust that has no such range.
fn upto(all: bool, n: i32) -> Vec<i32> {
    {
        let iter = IntoIterator::into_iter(1..=if all { 10 } else { n });
        let mut out = Vec::with_capacity(iter.size_hint().0);
        for x in iter {
            out.push(x);
        }
        out
    }
}

fn even_squares(all: bool, n: i32) -> i32 {
    IntoIterator::into_iter(1..=if all { 10 } else { n })
        .filter_map(|x| if x % 2 == 0 { Some(x * x) } else { None })
        .sum()
}
