fn chains(users: Vec<User>) -> Vec<String> {
    let total = users.len() + users.iter().filter(|u| u.active).count() + 1;
    let names = users
        .iter()
        .filter(|u| u.active && u.age >= 18)
        .map(|u| {
            let first = u.name.split(' ').next().unwrap_or("");
            if first.is_empty() { "anonymous".to_string() } else { first.to_uppercase() }
        })
        .collect::<Vec<_>>();
    let ready = total > 3 && names.len() > 1 || names.is_empty();
    let config = Config {
        name: "x".to_string(),
        retries: total as u32,
        on_error: |e| {
            eprintln!("failed: {e}");
            ready
        },
    };
    let nested = outer(config, inner(|b| { b + 1 }), 3);
    names
}
fn where_wrap<T, U>(t: T, u: U) -> String
where
    T: Display,
    U: Debug,
{
    format!("{t} {u:?}")
}
fn long_call() -> &'static str {
    let r = compute(1, 2);
    let s = if r > 2 { "big" } else { "small" };
    let m = match r {
        1 => "one",
        _ => {
            let x = r * 2;
            if x > 10 { "large" } else { "medium" }
        }
    };
    *counter() += 1;
    -r;
    &m;
    m
}
fn statements_after_blocks(xs: &mut Vec<i32>) {
    if xs.is_empty() {
        xs.push(1);
    }
    *xs.last_mut().unwrap() -= 1;
    for x in xs.iter_mut() {
        *x += 1;
    }
    -1;
    (0..3).for_each(|i| xs.push(i));
}
fn named(rust: i32) -> i32 {
    let doubled = rust * 2;
    rust
}
fn commented() {
    let x = 1;
}
