// R19: a range with no end was refused before `|>`, which was taken for
// the start of its end. `|>` binds looser than ranges: `x.. |> f` is
// `f(x..)`.
const lim0: Option<std::ops::RangeFull> = Some(..);

fn first(r: std::ops::RangeFrom<i32>) -> i32 {
    r.start
}

fn f(x: i32) -> i32 {
    first(x..)
}
