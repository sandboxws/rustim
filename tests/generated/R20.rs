// R20: a pipe was refused where a match guard, the value of a `let` in a
// condition, or a clause of a comprehension stands, and in a `let` it took
// the `let` for its value: `if let Some(n) = o |> id` was
// `id(let Some(n) = o)`. Each takes a pipe. In a `let` it ends before `and`
// and `or`, as the value does.
fn id(o: Option<i32>) -> Option<i32> {
    o
}

fn even(n: &i32) -> bool {
    n % 2 == 0
}

fn twice(v: Vec<i32>) -> Vec<i32> {
    v.iter().map(|x| x * 2).collect()
}

fn classify(o: Option<i32>) -> i32 {
    match o {
        Some(n) if even(&n) => n,
        _ => 0,
    }
}

fn first(o: Option<i32>) -> i32 {
    if let Some(n) = id(o)
        && n > 0
    {
        n
    } else {
        0
    }
}

fn total(mut v: Vec<i32>) -> i32 {
    let mut sum = 0;
    while let Some(n) = Vec::pop(&mut v) {
        sum += n;
    }
    sum
}

fn evens(v: Vec<i32>) -> Vec<i32> {
    IntoIterator::into_iter(twice(v))
        .filter_map(|x| if even(&x) { Some(x) } else { None })
        .collect()
}
