// C21: the member after a type name is a value whether `.` or `::` comes
// before it; written with `::`, the variant did not end the path.
use std::cmp::Ordering;

enum Shape {
    Rect { w: f64, h: f64 },
    Empty,
}

impl Shape {
    fn sum(&self) -> f64 {
        0.0
    }
}

fn f() -> f64 {
    let a = Ordering::Less.reverse();
    let b = Ordering::Less.reverse();
    let c = Ordering::Less::reverse(a);
    Shape::Empty.sum() + Shape::Empty.sum()
}
