// C34: a test named like a function of Rust's prelude hid that function
// from every test of its module: `test "drop"` was `fn drop()`, and
// `drop(g)` in a test called it. It gets `_test`, as a module's names do.
pub struct Guard;

#[cfg(test)]
mod rim_tests {
    #[allow(unused_imports)]
    use super::*;

    #[test]
    fn drop_test() {
        let g = Guard;
        drop(g);
    }

    #[test]
    fn size_of_test() {
        assert!(size_of::<Guard>() == 0);
    }

    #[test]
    fn align_of_val_test() {
        assert!(align_of_val(&Guard) == 1);
    }
}
