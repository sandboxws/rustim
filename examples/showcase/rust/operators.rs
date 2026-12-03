// An operator is a function named by its symbol. `fn +` is
// `impl Add`, with the trait, its `Output` and `add` written for you.
use std::fmt;

#[derive(Clone, Copy, PartialEq, PartialOrd)]
struct Money {
    cents: i64,
}

impl core::ops::Add<Money> for Money {
    type Output = Money;
    fn add(self, rhs: Money) -> Money {
        Money {
            cents: self.cents + rhs.cents,
        }
    }
}

impl core::ops::Sub<Money> for Money {
    type Output = Money;
    fn sub(self, rhs: Money) -> Money {
        Money {
            cents: self.cents - rhs.cents,
        }
    }
}

impl core::ops::Mul<i64> for Money {
    type Output = Money;
    fn mul(self, n: i64) -> Money {
        Money {
            cents: self.cents * n,
        }
    }
}

impl core::ops::Div<i64> for Money {
    type Output = Money;
    fn div(self, n: i64) -> Money {
        Money {
            cents: self.cents / n,
        }
    }
}

impl core::ops::Neg for Money {
    type Output = Money;
    fn neg(self) -> Money {
        Money { cents: -self.cents }
    }
}

impl core::ops::AddAssign<Money> for Money {
    fn add_assign(&mut self, rhs: Money) {
        self.cents += rhs.cents;
    }
}

impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        let sign = if self.cents < 0 { "-" } else { "" };
        let cents = self.cents.abs();
        write!(f, "{sign}${}.{:02}", cents / 100, cents % 100)
    }
}

fn usd(amount: f64) -> Money {
    Money {
        cents: (amount * 100.0).round() as i64,
    }
}

struct Menu {
    items: Vec<(&'static str, Money)>,
}

impl core::ops::Index<&str> for Menu {
    type Output = Money;
    fn index(&self, name: &str) -> &Money {
        &self
            .items
            .iter()
            .find(|item| item.0 == name)
            .expect("not on the menu")
            .1
    }
}

fn main() {
    let menu = Menu {
        items: vec![("tea", usd(3.5)), ("cake", usd(4.25))],
    };

    let bill = menu["tea"] * 2 + menu["cake"];
    let mut total = bill;
    total += usd(2.25); // the tip

    println!("bill {bill}, with tip {total}, each {}", total / 2);
    println!("refund {}, over $10: {}", -bill, bill > usd(10.0));
    println!("change from $20: {}", usd(20.0) - total);
}
