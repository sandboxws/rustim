// C24: a struct literal at the head of `if`, `while`, `match` or `for` is
// wrapped, and was not where it was in a closure's body, a `return` or
// `break` value, or behind a `not`. Rust reads the value of `return` or
// `break` as it would anywhere, so in a head those go in parentheses whole.
#[derive(PartialEq)]
struct Point {
    x: i32,
    y: i32,
}

impl Point {
    fn valid(&self) -> bool {
        self.x > 0
    }
}

fn f(p: Point) -> i32 {
    if || (Point { x: 1, y: 2 }) == p { 1 } else { 0 }
}

fn g(p: Point) {
    while || (Point { x: 1, y: 2 }) == p {
        break;
    }
    match || (Point { x: 1, y: 2 }) {
        f => {
            f();
        }
    }
    for f in || (Point { x: 1, y: 2 }) {
        f();
    }
}

fn h(p: Point) -> i32 {
    if (return Point { x: 1, y: 2 }) { 1 } else { 0 }
}

fn k(p: Point) -> i32 {
    loop {
        if (break Point { x: 1, y: 2 } == p) { 1 } else { 0 }
    }
}

fn m(p: Point) -> i32 {
    if !(Point { x: 1, y: 2 }).valid() { 1 } else { 0 }
}

fn n(p: bool) -> i32 {
    if (return p) { 1 } else { 0 }
}
