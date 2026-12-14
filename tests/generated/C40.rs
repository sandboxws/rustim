// C40: `vec(... for ...)` is a block in Rust, and at the start of a
// statement, of a match arm or of the block of a closure with a return
// type, Rust takes a block for all of it: `vec(x * 2 for x in xs) == ys`
// was `{ ... } == ys`, a block and then no expression, and `vec(...)[0]` a
// block and then an array. It goes in parentheses there.
fn doubled_equals(xs: Vec<i32>, ys: Vec<i32>) -> bool {
    ({
        let iter2 = IntoIterator::into_iter(xs);
        let mut out = Vec::with_capacity(iter2.size_hint().0);
        for x in iter2 {
            out.push(x * 2);
        }
        out
    }) == ys
}

fn first_positive(xs: Vec<i32>) -> i32 {
    ({
        let mut out = Vec::new();
        for x in xs {
            if x > 0 {
                out.push(x);
            }
        }
        out
    })[0]
}

fn size(o: Option<Vec<i32>>) -> usize {
    match o {
        Some(v) => {
            ({
                let mut out = Vec::new();
                for x in v {
                    if x > 0 {
                        out.push(x);
                    }
                }
                out
            })
            .len()
                + 1
        }
        None => 0,
    }
}

fn count_positive(xs: Vec<i32>) -> usize {
    let mut n = 0;
    ({
        let mut out = Vec::new();
        for x in xs {
            if x > 0 {
                out.push(x);
            }
        }
        out
    })[..]
        .iter()
        .for_each(|_| n += 1);
    n
}

fn first_doubled(xs: Vec<i32>) -> i32 {
    let first = || -> i32 {
        ({
            let iter2 = IntoIterator::into_iter(xs.clone());
            let mut out = Vec::with_capacity(iter2.size_hint().0);
            for x in iter2 {
                out.push(x * 2);
            }
            out
        })[0]
    };
    first()
}
