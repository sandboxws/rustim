// C35: the inner attributes at the top of a module went with the test
// after them into `rim_tests`, after its `use`, where Rust takes none.
//! The crate.
#![allow(dead_code)]

fn f() {
    ();
}

mod m1 {
    #![allow(unused)]
    //! The module.

    #[cfg(test)]
    mod rim_tests {
        #[allow(unused_imports)]
        use super::*;

        #[test]
        fn second() {
            assert!(true);
        }
    }
}

#[cfg(test)]
mod rim_tests {
    #[allow(unused_imports)]
    use super::*;

    /// Fails.
    #[should_panic]
    #[test]
    fn first() {
        assert!(false);
    }
}
