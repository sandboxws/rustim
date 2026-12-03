// Generics in square brackets, and no turbofish: `parse[i32]()`.
use std::collections::BTreeMap;
use std::fmt::Display;

trait Shape {
    fn area(&self) -> f64;

    fn name(&self) -> &'static str;
}

struct Circle(f64);
struct Rect(f64, f64);

impl Shape for Circle {
    fn area(&self) -> f64 {
        std::f64::consts::PI * self.0 * self.0
    }

    fn name(&self) -> &'static str {
        "circle"
    }
}

impl Shape for Rect {
    fn area(&self) -> f64 {
        self.0 * self.1
    }

    fn name(&self) -> &'static str {
        "rect"
    }
}

/// Groups items by a key. Generic in the item, the key and the function.
fn group_by<T, K>(items: Vec<T>, key: impl Fn(&T) -> K) -> BTreeMap<K, Vec<T>>
where
    K: Ord,
{
    let mut groups = BTreeMap::new();
    for item in items {
        groups.entry(key(&item)).or_insert_with(Vec::new).push(item);
    }
    groups
}

fn largest<T: PartialOrd + Copy>(xs: &[T]) -> Option<T> {
    xs.iter().copied().reduce(|a, b| if b > a { b } else { a })
}

fn show<T: Display>(label: &str, x: T) {
    println!("{label:>8}: {x}");
}

fn main() {
    let numbers = "4 8 15 16 23 42".split(' ').map(|it| it.parse::<i32>());
    let numbers = numbers.collect::<Result<Vec<_>, _>>().unwrap_or_default();
    show("largest", largest(&numbers).unwrap_or(0));

    let circle = Box::new(Circle(1.0));
    let shapes: Vec<Box<dyn Shape>> = vec![circle, Box::new(Rect(2.0, 3.0))];
    show(
        "area",
        shapes.iter().map(|it| it.area()).sum::<f64>().round(),
    );

    let groups = group_by(shapes, |it| it.name());
    show("groups", format!("{:?}", groups.keys().collect::<Vec<_>>()));
    show("by tens", format!("{:?}", group_by(numbers, |n| n / 10)));
}
