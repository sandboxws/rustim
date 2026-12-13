// R17: the value of `@name = value` ran to the end of its line, so an item
// or statement after it on the line was refused, or taken into the
// attribute: `@doc = "z" let b = 2` gave `#[doc = "z" let b = 2]`. The value
// is one expression, and what the attribute belongs to may follow it.
#[must_use = "the {value}"]
fn f1() -> i32 {
    1
}

#[path = "inner.rs"]
mod m1;

#[doc = "A limit."]
const LIMIT: i32 = 2;

struct Data {
    #[doc = "x"]
    a: i32,
}

impl Data {
    #[must_use = "y"]
    fn g() -> i32 {
        1
    }
}

trait Shape {
    #[must_use = "y"]
    fn area() -> i32;
}

impl Shape for i32 {
    #[doc = concat!("a", "b")]
    fn area() -> i32 {
        1
    }
}

fn f2(a: i32) -> i32 {
    #[doc = "z"]
    let b = 2;
    match a + b {
        #[doc = "w"]
        1 => 2,
        _ => 3,
    }
}
