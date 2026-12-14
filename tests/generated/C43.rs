// C43: in the head of `if`, `while`, `for` or `match`, Rust ends a range
// before a block and takes the block for the body, so `vec(... for ...)`,
// whose Rust is a block, broke the head when it began the end of a range:
// `for i in 0..{ ... }.len() {`. It goes in parentheses there.
fn sum_of_indexes(xs: Vec<i32>) -> usize {
    let mut total = 0;
    for i in 0..({
        let mut out = Vec::new();
        for x in xs {
            if x > 0 {
                out.push(x);
            }
        }
        out
    })
    .len()
    {
        total += i;
    }
    total
}

fn last_index(xs: Vec<i32>) -> usize {
    let mut last = 0;
    for i in 1..=({
        let mut out = Vec::new();
        for x in xs {
            if x > 0 {
                out.push(x);
            }
        }
        out
    })
    .len()
    {
        last = i;
    }
    last
}
