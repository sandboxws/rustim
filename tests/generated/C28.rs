fn f<'a>()
where
    *const i32: Send,
    &'static i32: 'a,
{
    let n = "7".parse::<i32>();
    let s = [1, 2].iter().sum::<i32>();
}
