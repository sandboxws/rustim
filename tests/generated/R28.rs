// R28: after `move`, the element of a comprehension in a call's arguments
// was read as a closure shorthand of its own and refused, though the
// argument starts with `move`. In a shorthand around, that dot is its
// parameter.
struct Order {
    qty: u32,
    price: u32,
}

fn costs(orders: &[Order], days: &[u32]) -> Vec<u32> {
    orders
        .iter()
        .map(|it| {
            it.qty * {
                let iter2 = IntoIterator::into_iter(days.iter());
                let mut out = Vec::with_capacity(iter2.size_hint().0);
                for d in iter2 {
                    out.push(it.price * d);
                }
                out
            }
            .iter()
            .sum::<u32>()
        })
        .collect()
}

fn sum_of(xs: impl Iterator<Item = u32>) -> u32 {
    xs.sum()
}

fn prices(orders: &[Order], days: &[u32]) -> Vec<u32> {
    orders
        .iter()
        .map(|it| it.qty + sum_of(IntoIterator::into_iter(days.iter()).map(move |d| it.price * d)))
        .collect()
}
