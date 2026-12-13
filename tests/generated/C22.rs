// C22: Rust refuses a `}` just before the `else` of `let ... else`, and a
// `&&` or `||` in its value; those values were written without the
// parentheses Rust needs.
enum Shape {
    Rect { w: f64, h: f64 },
    Empty,
}

fn area(a: bool, b: bool) -> f64 {
    let Shape::Rect { w, h } = (Shape::Rect { w: 1.0, h: 2.0 }) else {
        return 0.0;
    };
    let true = (a && b) else {
        return 0.0;
    };
    let false = (a || !b) else {
        return 1.0;
    };
    let Some(n) = Some(1) else {
        return 2.0;
    };
    w * h * n as f64
}
