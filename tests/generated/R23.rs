// R23: `return`, `break` and a range with no end took the `for` after a
// comprehension's element, or the `for` or `if` after a clause, for the
// start of their value: `vec(return for x in xs)` read `for x in xs` as a
// loop and found no block for it. They end there, as a range with no end
// already did after the first clause.
fn show_positives(xs: Vec<i32>) {
    let ys = {
        let iter2 = IntoIterator::into_iter(xs);
        let mut out = Vec::with_capacity(iter2.size_hint().0);
        for x in iter2 {
            out.push(if x > 0 { x } else { return });
        }
        out
    };
    println!("{ys:?}");
}

fn starts(n: usize) -> Vec<std::ops::RangeFrom<usize>> {
    {
        let iter2 = IntoIterator::into_iter(0..n);
        let mut out = Vec::with_capacity(iter2.size_hint().0);
        for i in iter2 {
            out.push(i..);
        }
        out
    }
}

fn total_before_negative(rows: Vec<Vec<i32>>) -> i32 {
    let mut total = 0;
    'l: for row in rows {
        total += {
            let iter2 = IntoIterator::into_iter(row);
            let mut out = Vec::with_capacity(iter2.size_hint().0);
            for x in iter2 {
                out.push(if x < 0 { break 'l } else { x });
            }
            out
        }
        .iter()
        .sum::<i32>();
    }
    total
}

fn count_evens(xs: Option<Vec<i32>>) {
    let n = IntoIterator::into_iter(if let Some(v) = xs { v } else { return })
        .filter_map(|x| if x % 2 == 0 { Some(x) } else { None })
        .count();
    println!("{n}");
}
