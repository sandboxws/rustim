// S17: `super` in a test named the module the test is written in, because
// the test sits in `rim_tests` inside it. A path in a test means what it
// means in its module: one that goes past it has one more `super` in Rust.
const LIMIT: i32 = 1;

pub enum Kind {
    A,
    B,
}

mod m1 {
    pub const LIMIT: i32 = 2;

    #[cfg(test)]
    mod rim_tests {
        #[allow(unused_imports)]
        use super::*;

        #[test]
        fn paths() {
            use super::super::Kind as K;
            assert!(super::super::LIMIT == 1);
            assert!(self::LIMIT == 2);
            let k: super::super::Kind = super::super::Kind::B;
            match k {
                super::super::Kind::A => {
                    assert!(false);
                }
                K::B => {
                    ();
                }
            }
        }

        #[test]
        fn a_module_in_a_test() {
            mod inner {
                pub fn mine() -> i32 {
                    super::LIMIT
                }
                pub fn top() -> i32 {
                    super::super::super::LIMIT
                }
            }
            assert!(inner::mine() == 2);
            assert!(inner::top() == 1);
        }
    }
}
