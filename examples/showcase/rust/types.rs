// One body per type: fields, then methods, then trait impls.
// Receivers say what they do to the value.
use std::fmt;

struct Order {
    id: u32,
    items: Vec<(String, u32)>,
}

impl Order {
    fn new(id: u32) -> Order {
        Order { id, items: vec![] }
    }

    // `self` borrows it: `&self`.
    fn total(&self) -> u32 {
        self.items.iter().map(|it2| it2.1).sum()
    }

    // `mut self` borrows it to change it: `&mut self`.
    fn add(&mut self, name: &str, cents: u32) {
        self.items.push((name.to_string(), cents));
    }

    // `own self` takes it: `self`. A shipped order is gone.
    fn ship(self, tracking: &str) -> Shipment {
        Shipment {
            order: self,
            tracking: tracking.to_string(),
        }
    }
}

impl fmt::Display for Order {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let (n, total) = (self.items.len(), dollars(self.total()));
        write!(f, "order #{}: {n} items, {total}", self.id)
    }
}

struct Shipment {
    order: Order,
    tracking: String,
}

impl fmt::Display for Shipment {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}, shipped as {}", self.order, self.tracking)
    }
}

fn dollars(cents: u32) -> String {
    format!("${}.{:02}", cents / 100, cents % 100)
}

fn main() {
    let mut order = Order::new(7);
    order.add("keyboard", 8999);
    order.add("cable", 1250);
    println!("{order}");
    let shipment = order.ship("RIM-0042");
    println!("{shipment}");
    // order.add("mouse", 2500)   error[E0382]: borrow of moved value: `order`
}
