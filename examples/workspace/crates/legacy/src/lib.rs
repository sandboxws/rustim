//! A member written in plain Rust. It builds next to the Rustim members
//! without any changes.

pub fn round_to(value: f64, places: i32) -> f64 {
    let scale = 10f64.powi(places);
    (value * scale).round() / scale
}

#[cfg(test)]
mod tests {
    #[test]
    fn rounds_half_up() {
        assert_eq!(super::round_to(2.345, 1), 2.3);
    }
}
