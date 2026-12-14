// S19: `vec((x for x in xs))`, a lazy comprehension in parentheses as the
// argument of `vec`, was taken for the eager form `vec(x for x in xs)`: a
// Vec of the elements instead of a Vec of one iterator. A.7 tells the two
// apart: the eager form's argument is a comprehension_body, with no
// parentheses of its own; with them, it is an expression, the iterator.
fn sources(xs: Vec<i32>) -> usize {
    vec![IntoIterator::into_iter(xs).map(|x| x * 2)].len()
}

fn total(xs: Vec<i32>) -> i32 {
    vec![IntoIterator::into_iter(xs).map(|x| x * 2)]
        .into_iter()
        .flatten()
        .sum()
}
